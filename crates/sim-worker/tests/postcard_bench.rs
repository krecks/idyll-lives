//! Throwaway: the worker's JSON messages on a big world against postcard, per kind.
//! `STATE=path SPEED=1|3 SECS=20 cargo test --release -p sim-worker --test postcard_bench -- --ignored --nocapture`

use client_base::protocol_build::ItemPlacement;
use client_base::protocol_ui::UiUpdate;
use client_base::protocol_worker::FromWorker;
use client_base::protocol_world::WorldUpdate;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sim_worker::game::Game;
use sim_worker::wire;
use std::collections::BTreeMap;
use std::time::Instant;

fn public(path: &str) -> Vec<u8> {
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../web/public")
        .join(path);
    std::fs::read(&file).unwrap()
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

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

/// Operations a second that `n` of them taking `ms` milliseconds in all come to.
fn per_s(n: f64, ms: f64) -> f64 {
    n * 1000.0 / ms.max(1e-9)
}

/// An item as sim-core holds it (`ItemView`'s own types), for postcard with narrow numbers.
#[derive(Serialize, serde::Deserialize, PartialEq, Debug)]
struct ItemNarrow {
    id: u32,
    def: String,
    x: f32,
    z: f32,
    y: f32,
    yaw: f32,
    servings: u8,
    state: client_base::protocol_build::ItemState,
    household: u32,
}

#[derive(Default, Debug)]
struct Row {
    nbytes: f64,
    nenc: f64,
    ndec: f64,
    n: u32,
    build: f64,
    wire: f64,
    newest: f64,
    bytes: f64,
    jdec: f64,
    jdec_max: f64,
    jenc: f64,
    pbytes: f64,
    penc: f64,
    pdec: f64,
    pdec_max: f64,
    perr: Option<String>,
}

/// The payload decoded from the message's JSON, re-encoded as JSON and as postcard, decoded from postcard.
fn compare<T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug>(
    row: &mut Row,
    payload: &str,
) {
    let v: T = serde_json::from_str(payload).unwrap();
    let t = Instant::now();
    let j = serde_json::to_vec(&v).unwrap();
    row.jenc += ms(t);
    std::hint::black_box(j);
    let t = Instant::now();
    let p = match postcard::to_allocvec(&v) {
        Ok(p) => p,
        Err(e) => {
            row.perr.get_or_insert(format!("encode: {e}"));
            return;
        }
    };
    row.penc += ms(t);
    row.pbytes += p.len() as f64;
    let t = Instant::now();
    let back = postcard::from_bytes::<T>(&p);
    let d = ms(t);
    row.pdec += d;
    row.pdec_max = row.pdec_max.max(d);
    match back {
        Ok(b) if b == v => {}
        Ok(_) => {
            row.perr.get_or_insert("decoded differs".into());
        }
        Err(e) => {
            row.perr.get_or_insert(format!("decode: {e}"));
        }
    }
}

fn narrow<T: Serialize + DeserializeOwned>(row: &mut Row, v: &T) {
    let t = Instant::now();
    let p = postcard::to_allocvec(v).unwrap();
    row.nenc += ms(t);
    row.nbytes += p.len() as f64;
    let t = Instant::now();
    std::hint::black_box(postcard::from_bytes::<T>(&p).unwrap());
    row.ndec += ms(t);
}

fn newest_listed(world: &str) -> f64 {
    #[derive(serde::Deserialize)]
    struct Id {
        id: f64,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Listed {
        objects: Option<Vec<Id>>,
        object_splice: Option<(f64, f64, Vec<Id>)>,
    }
    let listed: Option<Listed> = serde_json::from_str(world).ok();
    let ids = listed.and_then(|l| l.objects.or(l.object_splice.map(|s| s.2)));
    ids.into_iter().flatten().fold(-1.0, |m, o| m.max(o.id))
}

fn say(
    rows: &mut BTreeMap<&'static str, Row>,
    kind: &'static str,
    build: f64,
    payload: &str,
    text: String,
    wire_ms: f64,
) {
    let row = rows.entry(kind).or_default();
    row.n += 1;
    row.build += build;
    row.wire += wire_ms;
    row.bytes += text.len() as f64;
    let t = Instant::now();
    let m: FromWorker = serde_json::from_str(&text).unwrap_or_else(|e| panic!("{kind}: {e}"));
    let d = ms(t);
    std::hint::black_box(m);
    row.jdec += d;
    row.jdec_max = row.jdec_max.max(d);
    match kind {
        "world" | "world first" => compare::<WorldUpdate>(row, payload),
        "ui" | "ui first" => compare::<UiUpdate>(row, payload),
        "items" => {
            compare::<Vec<ItemPlacement>>(row, payload);
            let v: Vec<ItemNarrow> = serde_json::from_str(payload).unwrap();
            narrow(row, &v);
        }
        _ => {
            compare::<Vec<f64>>(row, payload);
            let v: Vec<u32> = serde_json::from_str(payload).unwrap();
            narrow(row, &v);
        }
    }
}

fn print(rows: &BTreeMap<&'static str, Row>, secs: f64) {
    println!(
        "| kind | msgs/s | JSON KB/s | build msgs/s | wire() msgs/s | newest msgs/s | JSON enc (typed) msgs/s | JSON dec msgs/s (at worst) | postcard KB/s | pc enc msgs/s | pc dec msgs/s (at worst) | size ratio | postcard |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|---|");
    for (k, r) in rows.iter().filter(|r| r.1.nbytes > 0.0) {
        println!(
            "narrow types {k}: postcard {:.1} KB/s (ratio {:.2}), enc {:.0} msgs/s, dec {:.0} msgs/s",
            r.nbytes / 1024.0 / secs,
            r.nbytes / r.bytes,
            per_s(f64::from(r.n), r.nenc),
            per_s(f64::from(r.n), r.ndec)
        );
    }
    for (k, r) in rows {
        let per = if k.ends_with("first") { 1.0 } else { secs };
        let n = f64::from(r.n);
        println!(
            "| {k} | {:.1} | {:.1} | {:.0} | {:.0} | {:.0} | {:.0} | {:.0} ({:.0}) | {:.1} | {:.0} | {:.0} ({:.0}) | {:.2} | {} |",
            f64::from(r.n) / per,
            r.bytes / 1024.0 / per,
            per_s(n, r.build),
            per_s(n, r.wire),
            per_s(n, r.newest),
            per_s(n, r.jenc),
            per_s(n, r.jdec),
            per_s(1.0, r.jdec_max),
            r.pbytes / 1024.0 / per,
            per_s(n, r.penc),
            per_s(n, r.pdec),
            per_s(1.0, r.pdec_max),
            r.pbytes / r.bytes,
            r.perr.as_deref().unwrap_or("ok"),
        );
    }
}

fn one_text(u: &WorldUpdate) -> String {
    // (Nulls dropped, as the sim writes it.)
    let mut v = serde_json::to_value(u).unwrap();
    v.as_object_mut().unwrap().retain(|_, x| !x.is_null());
    v.to_string()
}

#[test]
#[ignore]
fn postcard_against_json() {
    let state = std::env::var("STATE").expect("STATE");
    let speed: u32 = std::env::var("SPEED").map_or(1, |s| s.parse().unwrap());
    let secs: f64 = std::env::var("SECS").map_or(20.0, |s| s.parse().unwrap());
    let side: i32 = std::env::var("WATCH").map_or(780, |s| s.parse().unwrap());
    let save = std::fs::read_to_string(&state).unwrap();
    let world =
        sim_worker::game::load_save(&content(), &save).unwrap_or_else(|e| panic!("{}", e.message));
    let home = world
        .households
        .iter()
        .find(|h| h.player)
        .and_then(|h| h.plot);
    let p = &world.plots[home.expect("a home") as usize];
    let (cx, cz) = (p.x + p.w / 2, p.z + p.d / 2);
    let (w0, d0) = (world.lot.width as i32, world.storey_depth());
    let x0 = (cx - side / 2).clamp(0, (w0 - side).max(0));
    let z0 = (cz - side / 2).clamp(0, (d0 - side).max(0));
    let rect = [x0, z0, (x0 + side).min(w0), (z0 + side).min(d0)];
    let mut g = Game::with_world(world);
    g.set_view(Some(rect));
    g.set_watch(Some(rect));
    g.command(&format!(r#"{{"type":"setSpeed","speed":{speed}}}"#))
        .unwrap();

    let mut rows = BTreeMap::new();
    // The first world and UI, as a game opens.
    let t = Instant::now();
    let w = g.structure_update(true);
    let b = ms(t);
    let t = Instant::now();
    let text = wire(json!({ "type": "world", "view": 0 }), &[("world", &w)]);
    let wm = ms(t);
    say(&mut rows, "world first", b, &w, text, wm);
    let t = Instant::now();
    let n = newest_listed(&w);
    rows.get_mut("world first").unwrap().newest += ms(t);
    std::hint::black_box(n);
    let t = Instant::now();
    let u = g.ui_update();
    let b = ms(t);
    let t = Instant::now();
    let text = wire(json!({ "type": "ui" }), &[("ui", &u)]);
    let wm = ms(t);
    say(&mut rows, "ui first", b, &u, text, wm);
    // Which parts postcard can't write or read back.
    let full: Value = serde_json::from_str(&w).unwrap();
    for (k, v) in full.as_object().unwrap() {
        let one = json!({ "version": 1, "lotVersion": 1, k.as_str(): v });
        let Ok(u) = serde_json::from_value::<WorldUpdate>(one) else {
            continue;
        };
        let text = one_text(&u);
        let t = Instant::now();
        std::hint::black_box(serde_json::from_str::<WorldUpdate>(&text).unwrap());
        let jd = ms(t);
        let r = postcard::to_allocvec(&u)
            .map_err(|e| e.to_string())
            .and_then(|b| {
                let t = Instant::now();
                let d = postcard::from_bytes::<WorldUpdate>(&b).map_err(|e| e.to_string());
                let pd = ms(t);
                d.map(|d| (d == u, b.len(), format!("{:.0} decodes/s", per_s(1.0, pd))))
            });
        println!(
            "part {k}: JSON {} B dec {:.0}/s, postcard {r:?}",
            v.to_string().len(),
            per_s(1.0, jd)
        );
    }
    // Every object listed as JSON and as postcard (what the world's change check writes each time).
    if let Ok(full) = serde_json::from_str::<WorldUpdate>(&w) {
        let objs = full.objects.unwrap();
        let t = Instant::now();
        let mut total = 0;
        for o in &objs {
            total += serde_json::to_vec(o).unwrap().len();
        }
        let j = ms(t);
        let t = Instant::now();
        let mut ptotal = 0;
        for o in &objs {
            ptotal += postcard::to_allocvec(o).map_or(0, |v| v.len());
        }
        println!(
            "fingerprint pass over {} things (client types): JSON {:.1} passes/s {total} B, postcard {:.1} passes/s {ptotal} B",
            objs.len(),
            per_s(1.0, j),
            per_s(1.0, ms(t))
        );
    }

    let (mut last_structure, mut last_lights, mut last_curtains, mut last_items) =
        (Some(g.structure_version()), None, None, None);
    let (mut world_at, mut items_at, mut ui_at) = (0.0, 0.0, 0.0);
    let steps = (secs * 60.0) as u32;
    let mut tick_ms = 0.0;
    for i in 0..steps {
        let at = f64::from(i) * 1000.0 / 60.0;
        let t = Instant::now();
        g.start_step();
        g.end_step();
        tick_ms += ms(t);
        // As `Sim::publish(false)` (the newest-object shortcut left out).
        let version = g.structure_version();
        let changed = last_structure != Some(version);
        let due = at - world_at >= 100.0;
        let lights = g.lights_version();
        if due && (changed || last_lights != Some(lights)) {
            last_lights = Some(lights);
            world_at = at;
            let t = Instant::now();
            let off = g.lamps_off();
            let b = ms(t);
            let t = Instant::now();
            let text = wire(json!({ "type": "lamps" }), &[("off", &off)]);
            let wm = ms(t);
            say(&mut rows, "lamps", b, &off, text, wm);
        }
        let curtains = g.curtains_version();
        if due && (changed || last_curtains != Some(curtains)) {
            last_curtains = Some(curtains);
            world_at = at;
            let t = Instant::now();
            let shut = g.curtains_shut();
            let b = ms(t);
            let t = Instant::now();
            let text = wire(json!({ "type": "curtains" }), &[("shut", &shut)]);
            let wm = ms(t);
            say(&mut rows, "curtains", b, &shut, text, wm);
        }
        if due && changed {
            let t = Instant::now();
            let w = g.structure_update(false);
            let b = ms(t);
            last_structure = Some(version);
            world_at = at;
            let t = Instant::now();
            let n = newest_listed(&w);
            let nm = ms(t);
            std::hint::black_box(n);
            let t = Instant::now();
            let text = wire(json!({ "type": "world", "view": 0 }), &[("world", &w)]);
            let wm = ms(t);
            say(&mut rows, "world", b, &w, text, wm);
            rows.get_mut("world").unwrap().newest += nm;
        }
        let items = g.items_version();
        if last_items != Some(items) && at - items_at >= 100.0 {
            let t = Instant::now();
            let it = g.items();
            let b = ms(t);
            last_items = Some(items);
            items_at = at;
            let t = Instant::now();
            let text = wire(json!({ "type": "items" }), &[("items", &it)]);
            let wm = ms(t);
            say(&mut rows, "items", b, &it, text, wm);
        }
        if at - ui_at >= 100.0 {
            ui_at = at;
            let t = Instant::now();
            let u = g.ui_update();
            let b = ms(t);
            let t = Instant::now();
            let text = wire(json!({ "type": "ui" }), &[("ui", &u)]);
            let wm = ms(t);
            say(&mut rows, "ui", b, &u, text, wm);
        }
    }
    println!(
        "{state} speed {speed}, {secs} s ({steps} steps), ticks {:.0} steps/s; per second unless 'first' (per message)",
        per_s(f64::from(steps), tick_ms)
    );
    print(&rows, secs);
}
