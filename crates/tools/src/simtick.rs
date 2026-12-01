//! `cargo simtick`: the simulation's speed as the game runs it (was `tools/bench/simtick.mjs`): sim-core ticking a
//! town step by step as the worker does (`World::advance` at 10x, speed 3, the snapshot written each step), with no
//! renderer.
//!
//! `cargo simtick <worlds.json> [--world 0] [--hours 24] [--watch 320] [--runs 1]`
//!
//! `worlds.json` is `cargo world-sample`'s. `--watch 320`: the camera's square of that side round the player's home is
//! the full-detail area (`set_watch`); without it, the view is the player's lot (`set_view`). `--runs`: the world loaded
//! again and run again, the best kept. Prints one line a script reads:
//! `simtick: engine rust rate 4100 worst_hour 2100 at 08 step_p99 31.2 ticks 108000 cpu_rate 4300`
//! (ticks a second over the run, the slowest game hour's, a step's 99th percentile in ms, and ticks a second of the
//! process's CPU time).

use std::time::Instant;

use serde_json::Value;
use sim_core::{Command, World, snapshot};

pub const USAGE: &str =
    "usage: cargo simtick <worlds.json> [--world n] [--hours n] [--watch side] [--runs n]";
const TICKS_PER_HOUR: f64 = 60.0 * 75.0;

/// The process's CPU time so far (user and system, s).
fn cpu_seconds() -> f64 {
    // SAFETY: `getrusage` fills the struct it is given; a zeroed one is a valid start.
    let usage = unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &mut u);
        u
    };
    let t = |v: libc::timeval| v.tv_sec as f64 + v.tv_usec as f64 / 1e6;
    t(usage.ru_utime) + t(usage.ru_stime)
}

struct Result {
    rate: f64,
    worst: f64,
    at: usize,
    p99: f64,
    ticks: f64,
    cpu_rate: f64,
}

pub fn main_with(args: &[String]) -> i32 {
    match run(args.to_vec()) {
        Ok(()) => 0,
        Err(why) => {
            eprintln!("{why}\n{USAGE}");
            1
        }
    }
}

fn run(mut args: Vec<String>) -> std::result::Result<(), String> {
    let mut flag = |name: &str| -> Option<String> {
        let i = args.iter().position(|a| a == name)?;
        let v = args.get(i + 1).cloned();
        args.drain(i..(i + 2).min(args.len()));
        v
    };
    let num = |v: Option<String>, d: f64, what: &str| {
        v.map_or(Ok(d), |v| {
            v.parse::<f64>().map_err(|_| format!("simtick: {what} {v}"))
        })
    };
    let world = num(flag("--world"), 0.0, "--world")? as usize;
    let hours = num(flag("--hours"), 24.0, "--hours")? as usize;
    let watch_side = flag("--watch")
        .map(|v| {
            v.parse::<f64>()
                .map_err(|_| format!("simtick: --watch {v}"))
        })
        .transpose()?;
    let runs = num(flag("--runs"), 1.0, "--runs")? as usize;
    let file = args.first().ok_or("simtick: which worlds file?")?;
    let content = client_base::testing::merged_content();
    let worlds: Value =
        serde_json::from_str(&std::fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?)
            .map_err(|e| e.to_string())?;
    let made = &worlds[world];
    let town = &made["town"];
    if town.is_null() {
        return Err(format!("simtick: no world {world} in {file}"));
    }
    let lot = town.to_string();
    // The player's lot, and (`--watch`) the camera's square round it, inside the town.
    let home = town["households"]
        .as_array()
        .and_then(|h| h.iter().find(|h| h["player"] == true))
        .and_then(|h| h["plot"].as_u64());
    let plot = home
        .and_then(|h| town["plots"].get(h as usize))
        .filter(|p| p.is_object())
        .ok_or("simtick: no player household with a home")?;
    let n = |k: &str| plot[k].as_f64().unwrap_or(0.0);
    let view = [
        n("x") as i32,
        n("z") as i32,
        (n("x") + n("w")) as i32,
        (n("z") + n("d")) as i32,
    ];
    let (width, depth) = (
        town["width"].as_f64().unwrap_or(0.0),
        town["depth"].as_f64().unwrap_or(0.0),
    );
    let watch = watch_side.map(|side| {
        let (cx, cz) = (
            (f64::from(view[0] + view[2]) / 2.0).trunc(),
            (f64::from(view[1] + view[3]) / 2.0).trunc(),
        );
        let x0 = (cx - (side / 2.0).trunc())
            .max(0.0)
            .min((width - side).max(0.0));
        let z0 = (cz - (side / 2.0).trunc())
            .max(0.0)
            .min((depth - side).max(0.0));
        [
            x0 as i32,
            z0 as i32,
            width.min(x0 + side) as i32,
            depth.min(z0 + side) as i32,
        ]
    });
    let wanted = hours as f64 * TICKS_PER_HOUR;
    let mut best: Option<Result> = None;
    let mut buf = vec![0f32; snapshot::CAPACITY];
    let mut hidden = vec![];
    for _ in 0..runs {
        let mut game = World::from_json(content, &lot, 7).map_err(|e| e.message)?;
        game.set_view(Some(view));
        if let Some(w) = watch {
            game.set_view(Some(w));
            game.set_watch(Some(w));
        }
        game.apply(Command::from_json(r#"{"type":"setSpeed","speed":3}"#).map_err(|e| e.message)?)
            .map_err(|e| e.message)?;
        // (The first step finds the rooms and the walkable regions from scratch: starting the game.)
        game.advance();
        snapshot::write_with(&game, &mut buf, &mut hidden);
        let start = f64::from(buf[0]);
        let first_hour = (f64::from(buf[2]) / 60.0).floor() as usize;
        let (mut ticks, mut total) = (0.0, 0.0);
        let cpu0 = cpu_seconds();
        let mut steps: Vec<f64> = vec![];
        let mut hourly = vec![0f64; hours];
        while ticks < wanted {
            let t0 = Instant::now();
            game.advance();
            snapshot::write_with(&game, &mut buf, &mut hidden);
            let dt = t0.elapsed().as_secs_f64() * 1000.0;
            // (The snapshot's tick counts round at 2^24.)
            let now = (f64::from(buf[0]) - start + f64::from(1 << 24)) % f64::from(1 << 24);
            let hour = (ticks / TICKS_PER_HOUR).floor() as usize;
            if hour < hours {
                hourly[hour] += dt;
            }
            ticks = now;
            total += dt;
            steps.push(dt);
        }
        let cpu = cpu_seconds() - cpu0;
        steps.sort_by(f64::total_cmp);
        let worst_at = hourly
            .iter()
            .enumerate()
            .fold(0, |a, (i, v)| if *v > hourly[a] { i } else { a });
        let result = Result {
            rate: ticks / total * 1000.0,
            worst: TICKS_PER_HOUR / hourly[worst_at] * 1000.0,
            at: (first_hour + worst_at) % 24,
            p99: steps[(steps.len() - 1).min(steps.len() * 99 / 100)],
            ticks,
            cpu_rate: ticks / cpu,
        };
        if best.as_ref().is_none_or(|b| result.rate > b.rate) {
            best = Some(result);
        }
    }
    let best = best.ok_or("simtick: no runs")?;
    eprintln!(
        "{} {}: {} residents, {}, {hours} game hours under rust",
        made["kind"].as_str().unwrap_or(""),
        made["seed"],
        town["sims"].as_array().map_or(0, Vec::len),
        watch.map_or(format!("view {view:?}"), |w| format!("watch {w:?}"))
    );
    println!(
        "simtick: engine rust rate {:.0} worst_hour {:.0} at {:02} step_p99 {:.2} ticks {} cpu_rate {:.0}",
        best.rate, best.worst, best.at, best.p99, best.ticks, best.cpu_rate
    );
    Ok(())
}
