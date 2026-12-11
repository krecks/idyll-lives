//! `webbench profile`: the real game, not the bench scene. Opens `/?lot=1&state=<name>&profile&debug` (a dev server:
//! `?state=` opens nothing in a built site), presses `--speed`, records every animation-frame gap for `--secs` (the
//! hitches under the game's own 50 ms record too), then reads `window.__perfReport()`.
//!
//!   --state family-check  --speed 3 (0 paused … 4 super speed)  --secs 60  --warmup 5  --preset medium
//!   --hud 1  --headless  --port 5222 | --url <u>  --out <dir> (default bench-results/profile-<time>/)

use crate::browser::{self, Args, Res, eval, sleep, write};
use serde_json::{Value, json};
use std::collections::BTreeMap;

pub async fn main(args: Args) -> Res<()> {
    let state = args.flag("state", "family-check");
    let speed = args.flag("speed", "3");
    if !["0", "1", "2", "3", "4"].contains(&speed.as_str()) {
        return Err(format!("--speed {speed}: the game's speeds are 0 to 4"));
    }
    let secs = args.num("secs", 60.0);
    let preset = args.flag("preset", "medium");
    let out = browser::out_dir(&args, "profile-");
    let server = browser::server(args.opt("url"), args.num("port", 5222.0) as u16, None).await?;
    let opt = browser::asset_server();
    let chrome = browser::launch(browser::Launch {
        headless: args.has("headless"),
        throughput: false,
        profile: None,
        size: (1920, 1080),
    })
    .await?;
    let page = chrome.page(None).await?;
    browser::init(&page, &browser::settings_script("")).await?;
    let log = browser::page_log(&page, false).await?;
    let hud = if args.flag("hud", "1") == "0" {
        "&hud=0"
    } else {
        ""
    };
    let query = format!(
        "lot=1&{}&state={state}&profile&debug&quality={preset}{hud}",
        browser::opt_query(&opt)
    );
    println!("opening {}/?{query} …", server.url);
    browser::goto(&page, &format!("{}/?{query}", server.url)).await?;
    browser::wait(&page, "(async () => typeof window.__osw?.session === 'function' && (await window.__gameStats()).session?.revealed === true)()", 180_000, 250).await.map_err(|_| "the game did not come up")?;
    println!("game up; warm-up");
    sleep((args.num("warmup", 5.0) * 1000.0) as u64).await;
    browser::key(&page, &speed).await?;
    // (The report's times count from page load: what came before this is the load and the warm-up.)
    let t0 = eval(&page, "performance.now()")
        .await?
        .as_f64()
        .unwrap_or(0.0);
    // (The sim worker's second, from `__threads`, sampled alongside: its steps split into ticks and what went to the
    // client, and the client's reading of it.)
    let run = eval(&page, &format!("new Promise((resolve) => {{ const list = [], sims = []; let last = 0; const t0 = performance.now(); window.__threads(); const every = setInterval(async () => {{ const s = (await window.__threads())?.sim; if (s) sims.push(s); }}, 1000); const raf = (t) => {{ if (last) list.push({{ at: t - t0, gap: t - last }}); last = t; if (performance.now() - t0 >= {}) {{ clearInterval(every); resolve({{ gaps: list, sims }}); }} else requestAnimationFrame(raf); }}; requestAnimationFrame(raf); }})", secs * 1000.0)).await?;
    let (gaps, sims) = (run["gaps"].clone(), run["sims"].clone());
    let report = eval(&page, "window.__perfReport()").await?;
    let head =
        json!({ "query": query, "state": state, "speed": speed, "preset": preset, "secs": secs });
    write(
        &out.join("frames.json"),
        browser::pretty(&json!({ "run": head, "gaps": gaps })),
    );
    write(
        &out.join("threads.json"),
        browser::pretty(&json!({ "run": head, "sim": sims })),
    );
    write(
        &out.join("perf.json"),
        browser::pretty(&json!({ "run": head, "stamp": browser::stamp(), "report": report })),
    );

    let gaps: Vec<(f64, f64)> = gaps
        .as_array()
        .into_iter()
        .flatten()
        .map(|g| {
            (
                g["at"].as_f64().unwrap_or(0.0),
                g["gap"].as_f64().unwrap_or(0.0),
            )
        })
        .collect();
    let mut sorted: Vec<f64> = gaps.iter().map(|g| g.1).collect();
    sorted.sort_by(f64::total_cmp);
    let at = |q: f64| {
        sorted
            .get(((q * sorted.len() as f64) as usize).min(sorted.len().saturating_sub(1)))
            .copied()
            .unwrap_or(0.0)
    };
    let over = |ms: f64| gaps.iter().filter(|g| g.1 >= ms).count();
    let since = |key: &str, t: &str| {
        report[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|d| d[t].as_f64().unwrap_or(0.0) >= t0)
            .cloned()
            .collect::<Vec<Value>>()
    };
    let (drops, tasks) = (since("droppedFrames", "at"), since("longTasks", "start"));
    let f = |v: &Value, k: &str| v[k].as_f64().unwrap_or(0.0);
    let phase = |v: &Value| v["phase"].as_str().unwrap_or("").to_string();
    let by_phase = |list: &[Value]| {
        let mut n: BTreeMap<String, usize> = BTreeMap::new();
        for d in list {
            *n.entry(
                Some(phase(d))
                    .filter(|p| !p.is_empty())
                    .unwrap_or("(none)".into()),
            )
            .or_default() += 1;
        }
        let mut v: Vec<_> = n.into_iter().collect();
        v.sort_by_key(|x| std::cmp::Reverse(x.1));
        v.into_iter()
            .map(|(p, n)| format!("- {p}: {n}"))
            .collect::<Vec<_>>()
    };
    let mut worst = gaps.clone();
    worst.sort_by(|a, b| b.1.total_cmp(&a.1));
    let task_ms: Vec<f64> = tasks.iter().map(|t| f(t, "ms")).collect();
    let mut md = vec![
        format!("# Profile: {state}, speed {speed}, {preset}, {secs} s"),
        String::new(),
        format!(
            "{} frames · {:.1} fps · fps at gap p50 {:.1} / p95 {:.1} / p99 {:.1} / worst {:.1}",
            gaps.len(),
            gaps.len() as f64 / secs,
            hz(at(0.5)),
            hz(at(0.95)),
            hz(at(0.99)),
            hz(at(1.0))
        ),
        String::new(),
        format!(
            "Frames under: 50 fps {} · 30 fps {} · 20 fps {} · 10 fps {}",
            over(20.0),
            over(33.0),
            over(50.0),
            over(100.0)
        ),
        String::new(),
        format!(
            "Long tasks (main thread): {}, the longest as {:.0} tasks/s",
            tasks.len(),
            hz(task_ms.iter().copied().fold(0.0, f64::max))
        ),
        String::new(),
        sim_line(sims.as_array().map_or(&[][..], Vec::as_slice)),
        String::new(),
        "## Dropped frames by phase (the game's record of frames under 20 fps)".into(),
    ];
    md.extend(by_phase(&drops));
    md.extend([String::new(), "## Long tasks by phase".into()]);
    md.extend(by_phase(&tasks));
    md.extend([String::new(), "## Worst frames (own recorder)".into()]);
    md.extend(
        worst
            .iter()
            .take(15)
            .map(|g| format!("- {:.1} fps at {:.2} s", hz(g.1), g.0 / 1000.0)),
    );
    md.extend([String::new(), "## Slowest spans".into()]);
    md.extend(
        report["slowest"]
            .as_array()
            .into_iter()
            .flatten()
            .take(20)
            .map(|e| {
                let detail = e["detail"]
                    .as_str()
                    .filter(|d| !d.is_empty())
                    .map(|d| format!(" ({d})"))
                    .unwrap_or_default();
                format!(
                    "- {}: {:.1}/s at {:.2} s{detail}",
                    e["name"].as_str().unwrap_or("?"),
                    hz(f(e, "ms")),
                    f(e, "start") / 1000.0
                )
            }),
    );
    md.extend([String::new(), "## Every dropped frame".into()]);
    md.extend(drops.iter().map(|d| {
        format!(
            "- {:.1} fps at {:.2} s ({})",
            hz(f(d, "gap")),
            f(d, "at") / 1000.0,
            phase(d)
        )
    }));
    md.extend([String::new(), "## Every long task".into()]);
    md.extend(tasks.iter().map(|t| {
        format!(
            "- {:.1} tasks/s at {:.2} s ({})",
            hz(f(t, "ms")),
            f(t, "start") / 1000.0,
            phase(t)
        )
    }));
    md.push(String::new());
    write(&out.join("report.md"), md.join("\n"));
    println!(
        "{}\n\nwritten to {}",
        md.iter().take(40).cloned().collect::<Vec<_>>().join("\n"),
        out.display()
    );
    if let Some(e) = browser::errors_since(&log, 0) {
        eprintln!("  page: {e}");
    }
    chrome.close().await;
    Ok(())
}

/// A time in ms as the rate it allows (a second over it).
fn hz(ms: f64) -> f64 {
    1000.0 / ms
}

/// The sim worker's seconds summed up: its steps against the target, a step's ticks and what went to the client after
/// them (the lot meshes of that), the JSON it said and the client's reading of it. Means over the seconds, worsts of
/// them.
fn sim_line(sims: &[Value]) -> String {
    if sims.is_empty() {
        return "Sim: no `__threads` samples".into();
    }
    let mean = |k: &str| {
        sims.iter()
            .map(|s| s[k].as_f64().unwrap_or(0.0))
            .sum::<f64>()
            / sims.len() as f64
    };
    let most = |k: &str| {
        sims.iter()
            .map(|s| s[k].as_f64().unwrap_or(0.0))
            .fold(0.0, f64::max)
    };
    let over = sims
        .iter()
        .filter(|s| s["stepMaxMs"].as_f64().unwrap_or(0.0) > 1000.0 / 60.0)
        .count();
    format!(
        "Sim ({} s): steps {:.1}/s of {:.0}, ticks {:.0}/s · steps run at {:.0}/s (slowest {:.0}/s; seconds with one under 60/s: {over}) · ticks at {:.0}/s · to the client {:.0}/s (slowest {:.0}/s), meshes {:.0}/s (slowest {:.0}/s) · JSON {:.0} KB/s, slowest message read by the client at {:.0}/s",
        sims.len(),
        mean("stepsPerSecond"),
        mean("targetPerSecond"),
        mean("ticksPerSecond"),
        hz(mean("stepMs")),
        hz(most("stepMaxMs")),
        hz(mean("tickMs")),
        hz(mean("wireMs")),
        hz(most("wireMaxMs")),
        hz(mean("meshMs")),
        hz(most("meshMaxMs")),
        mean("wireBytes") / 1024.0,
        hz(most("clientDecodeMaxMs")),
    )
}
