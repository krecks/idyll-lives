//! `web/tests/support/landFixtures.ts`'s `plainWorld` and `bigWorld` (as `client-scene`'s nature tests have them: their
//! fixtures are that crate's test code, so the two this file needs are copied here).

use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};
use std::f64::consts::PI;

/// The fixtures' side (m).
pub const SIDE: f64 = 512.0;

fn plot(id: usize, x: f64, z: f64, w: f64, d: f64) -> Value {
    json!({ "id": id, "name": format!("Plot {id}"), "x": x, "z": z, "w": w, "d": d, "public": false, "entry": null, "house": null })
}

fn rect(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<[f64; 2]> {
    vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
}

fn blob(cx: f64, cz: f64, r: f64) -> Vec<[f64; 2]> {
    let n = 24;
    (0..n)
        .map(|k| {
            let a = (k as f64 / n as f64) * PI * 2.0;
            let rr = r * (1.0 + 0.12 * (a * 3.0).sin());
            [cx + a.cos() * rr, cz + a.sin() * rr]
        })
        .collect()
}

/// A world of `meta` round `plots`, with nothing indoors.
pub fn big_world(meta: Value, plots: Value, side: f64) -> WorldStructure {
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    serde_json::from_value(json!({
        "version": 1, "lotVersion": 1, "mode": "living", "width": side, "depth": side, "objects": [], "sims": [], "households": [],
        "plots": plots, "exits": [], "rooms": vec![0; (side * side) as usize], "walls": [], "openings": [], "meta": meta,
        "meshes": { "walls": m, "wallsLow": m, "floors": m }
    }))
    .expect("a world")
}

fn town_plots() -> Value {
    let mut out = Vec::new();
    let mut id = 0;
    let mut x = 200.0;
    while x < 312.0 {
        out.push(plot(id, x, 222.0, 14.0, 18.0));
        out.push(plot(id + 1, x, 272.0, 14.0, 18.0));
        id += 2;
        x += 16.0;
    }
    let mut x = 100.0;
    while x < 148.0 {
        out.push(plot(id, x, 384.0, 14.0, 14.0));
        id += 1;
        x += 16.0;
    }
    Value::Array(out)
}

fn town_roads() -> Value {
    json!([
        { "points": [[180, 256], [330, 256]], "width": 12, "ends": ["join", "join"], "kind": "street", "area": 0 },
        { "points": [[180, 256], [140, 300], [124, 380]], "width": 7, "ends": ["join", "dead"], "kind": "country" },
        { "points": [[330, 256], [420, 240], [SIDE, 236]], "width": 7, "ends": ["join", "out"], "kind": "country" },
    ])
}

fn town_zones() -> Vec<Value> {
    vec![
        json!({ "kind": "woods", "poly": blob(400.0, 120.0, 80.0) }),
        json!({ "kind": "woods", "poly": rect(0.0, 0.0, 90.0, 200.0) }),
        json!({ "kind": "meadow", "poly": blob(120.0, 120.0, 60.0) }),
        json!({ "kind": "hill", "poly": blob(420.0, 420.0, 90.0) }),
        json!({ "kind": "fields", "poly": rect(300.0, 320.0, 480.0, 380.0) }),
        json!({ "kind": "orchard", "poly": rect(220.0, 320.0, 260.0, 350.0) }),
        json!({ "kind": "water", "poly": blob(60.0, 300.0, 30.0) }),
    ]
}

fn look(kind: &str) -> Value {
    let land = json!({
        "hills": 11, "rise": 44, "rim": 28, "rimFrom": 60, "forest": 0, "treeline": 2, "conifers": 0.5, "birches": 0.5,
        "grass": ["#6F9A3E", "#86A84A", "#A2AE5A", "#638A3E"],
    });
    json!({ "kind": kind, "size": "big", "landscape": land })
}

/// A big world as saves before relief have it: zones, no relief (`plainWorld()`).
pub fn plain() -> WorldStructure {
    big_world(
        json!({ "seed": 4242, "name": "Fixton", "roads": town_roads(), "zones": town_zones(), "world": look("country") }),
        town_plots(),
        SIDE,
    )
}
