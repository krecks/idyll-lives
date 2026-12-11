//! Throwaway: the save's trip (village bench save), natively: load, save, and the client's copies.
//! `cargo test --profile tools -p sim-worker --test save_wire_bench -- --ignored --nocapture`

use serde_json::Value;
use std::io::Read;
use std::time::Instant;

fn public(path: &str) -> Vec<u8> {
    std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../web/public")
            .join(path),
    )
    .unwrap()
}

fn content() -> String {
    let text = |p: &str| String::from_utf8(public(&format!("content/{p}"))).unwrap();
    let base = text("base.json");
    let v: Value = serde_json::from_str(&base).unwrap();
    let parts: Vec<String> = v["include"]
        .as_array()
        .unwrap()
        .iter()
        .map(|n| text(n.as_str().unwrap()))
        .collect();
    let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
    sim_core::merge_content(&base, &parts).unwrap()
}

/// Operations a second, for one that took since `t`.
fn per_s(t: Instant) -> f64 {
    1.0 / t.elapsed().as_secs_f64().max(1e-9)
}

#[test]
#[ignore]
fn save_trip() {
    let c = content();
    println!("merged content: {} B", c.len());
    let mut save = String::new();
    flate2::read::GzDecoder::new(&public("bench/village.json.gz")[..])
        .read_to_string(&mut save)
        .unwrap();
    println!("village save: {} B", save.len());
    for _ in 0..3 {
        let t = Instant::now();
        let g = sim_worker::game::Game::from_save(&c, &save)
            .unwrap_or_else(|e| panic!("{}", e.message));
        let load = per_s(t);
        let t = Instant::now();
        let s = g.save();
        let saved = per_s(t);
        let t = Instant::now();
        let copy = s.as_bytes().to_vec();
        let copied = per_s(t);
        let t = Instant::now();
        let back = String::from_utf8(copy).unwrap();
        let utf8 = per_s(t);
        println!(
            "load {load:.1}/s, save() {saved:.1}/s ({} B), copy {copied:.0}/s, utf8 check {utf8:.0}/s",
            back.len()
        );
    }
}
