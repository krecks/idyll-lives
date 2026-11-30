//! A-07's measure (render-plan/notes/A-07.md): what the sim → client JSON wire costs on the village save, at both
//! ends: the worker's text (the sim's JSON + `wire`) and the client's parse into its wire types (`FromWorker`, as
//! the bridge's `read_message`). Natively: `cargo run -p sim-worker --release --example wire_cost`; in V8 (as in
//! Chrome): built for wasm32-wasip1 and run by `node crates/sim-worker/examples/wire_cost.mjs <file.wasm>`.

use client_base::protocol_worker::FromWorker;
use serde_json::json;
use sim_worker::game::Game;
use sim_worker::wire;
use std::io::Read;
use std::time::Instant;

fn public(path: &str) -> Vec<u8> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/public")
        .join(path);
    std::fs::read(&file).unwrap_or_else(|e| panic!("{}: {e}", file.display()))
}

fn village() -> Game {
    let text = |p: &str| String::from_utf8(public(&format!("content/{p}"))).unwrap();
    let base = text("base.json");
    let v: serde_json::Value = serde_json::from_str(&base).unwrap();
    let parts: Vec<String> = v["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| text(n.as_str().unwrap()))
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    let content = sim_core::merge_content(&base, &parts).unwrap();
    let mut save = String::new();
    flate2::read::GzDecoder::new(&public("bench/village.json.gz")[..])
        .read_to_string(&mut save)
        .unwrap();
    Game::from_save(&content, &save).unwrap_or_else(|e| panic!("{}", e.message))
}

/// Per kind: messages, bytes, worker ms, client ms, the largest message and the slowest parse.
#[derive(Default)]
struct Tally {
    n: usize,
    bytes: usize,
    worker: f64,
    client: f64,
    max_bytes: usize,
    max_client: f64,
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1e3
}

/// One message, written as the worker writes it and read as the bridge reads it.
fn send(make: impl FnOnce() -> String, tally: &mut Tally) {
    let t = Instant::now();
    let text = make().into_bytes();
    let worker = ms(t);
    let t = Instant::now();
    let message: FromWorker = serde_json::from_slice(&text).unwrap();
    std::hint::black_box(&message);
    let client = ms(t);
    tally.n += 1;
    tally.bytes += text.len();
    tally.worker += worker;
    tally.client += client;
    tally.max_bytes = tally.max_bytes.max(text.len());
    tally.max_client = tally.max_client.max(client);
}

fn main() {
    let t = Instant::now();
    let mut g = village();
    println!("village loaded in {:.0} ms", ms(t));
    let (mut first, mut first_ui) = (Tally::default(), Tally::default());
    let t = Instant::now();
    let whole = g.structure_update(true);
    let built = ms(t);
    send(
        || wire(json!({ "type": "world", "view": 0 }), &[("world", &whole)]),
        &mut first,
    );
    first.worker += built;
    // (`WIRE_DUMP=<dir>`: the first world and the largest items message written there, for the TS's counterpart.)
    let dump = std::env::var("WIRE_DUMP").ok();
    if let Some(dir) = &dump {
        std::fs::write(format!("{dir}/world.json"), &whole).unwrap();
    }
    // (Where the first world's bytes are: its parts, and `meta`'s, the largest first.)
    let v: serde_json::Value = serde_json::from_str(&whole).unwrap();
    let mut parts: Vec<(String, usize)> = Vec::new();
    for (k, x) in v.as_object().unwrap() {
        match x.as_object() {
            Some(m) if k == "meta" => parts.extend(
                m.iter()
                    .map(|(j, y)| (format!("meta.{j}"), y.to_string().len())),
            ),
            _ => parts.push((k.clone(), x.to_string().len())),
        }
    }
    parts.sort_by_key(|p| std::cmp::Reverse(p.1));
    let top: Vec<String> = parts
        .iter()
        .take(8)
        .map(|(k, n)| format!("{k} {:.2} MB", *n as f64 / 1e6))
        .collect();
    println!("first world's largest parts: {}", top.join(", "));
    send(
        || wire(json!({ "type": "ui" }), &[("ui", &g.ui_update())]),
        &mut first_ui,
    );
    // (The median of 7 parses of the first world: one parse alone is noisy.)
    let text = wire(json!({ "type": "world", "view": 0 }), &[("world", &whole)]).into_bytes();
    let mut times: Vec<f64> = (0..7)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(serde_json::from_slice::<FromWorker>(&text).unwrap());
            ms(t)
        })
        .collect();
    times.sort_by(f64::total_cmp);
    first.client = times[3];
    println!(
        "first world: {} B, worker {:.2} ms, client parse {:.2} ms (median of 7)\nfirst ui: {} B, worker {:.2} ms, client parse {:.2} ms",
        first.bytes, first.worker, first.client, first_ui.bytes, first_ui.worker, first_ui.client
    );
    let steps = 60 * 120;
    for speed in [1, 3] {
        g.command(&format!(r#"{{"type":"setSpeed","speed":{speed}}}"#))
            .unwrap();
        let mut tallies: [(&str, Tally); 5] =
            ["world", "ui", "items", "lamps", "curtains"].map(|n| (n, Tally::default()));
        let mut seen = [
            g.structure_version(),
            0,
            g.items_version(),
            g.lights_version(),
            g.curtains_version(),
        ];
        for step in 1..=steps {
            g.start_step();
            g.end_step();
            // (The worker's rates: the world, lamps, curtains and items at most every 100 ms, the UI at 10 Hz.)
            if step % 6 != 0 {
                continue;
            }
            let now = [
                g.structure_version(),
                0,
                g.items_version(),
                g.lights_version(),
                g.curtains_version(),
            ];
            if now[0] != seen[0] {
                send(
                    || {
                        wire(
                            json!({ "type": "world", "view": 0 }),
                            &[("world", &g.structure_update(false))],
                        )
                    },
                    &mut tallies[0].1,
                );
            }
            send(
                || wire(json!({ "type": "ui" }), &[("ui", &g.ui_update())]),
                &mut tallies[1].1,
            );
            if now[2] != seen[2] {
                let t = Instant::now();
                let items = g.items();
                tallies[2].1.worker += ms(t);
                if let Some(dir) = &dump
                    && items.len() > tallies[2].1.max_bytes
                {
                    std::fs::write(format!("{dir}/items.json"), &items).unwrap();
                }
                send(
                    || wire(json!({ "type": "items" }), &[("items", &items)]),
                    &mut tallies[2].1,
                );
            }
            if now[3] != seen[3] || now[0] != seen[0] {
                send(
                    || wire(json!({ "type": "lamps" }), &[("off", &g.lamps_off())]),
                    &mut tallies[3].1,
                );
            }
            if now[4] != seen[4] || now[0] != seen[0] {
                send(
                    || {
                        wire(
                            json!({ "type": "curtains" }),
                            &[("shut", &g.curtains_shut())],
                        )
                    },
                    &mut tallies[4].1,
                );
            }
            seen = now;
        }
        let secs = f64::from(steps) / 60.0;
        println!("speed {speed}, {secs} s of play at 60 steps/s:");
        let (mut w, mut c) = (0.0, 0.0);
        for (name, t) in &tallies {
            w += t.worker;
            c += t.client;
            println!(
                "  {name:9} {:5} msgs {:7.0} B/s (max {:6} B)  worker {:6.3} ms/s  client {:6.3} ms/s (max {:5.3} ms)",
                t.n,
                t.bytes as f64 / secs,
                t.max_bytes,
                t.worker / secs,
                t.client / secs,
                t.max_client,
            );
        }
        println!(
            "  all: worker {:.3} ms/s, client {:.3} ms/s",
            w / secs,
            c / secs
        );
    }
}
