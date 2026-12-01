//! Hand-made big worlds for the landscape's tests: a port of web/tests/support/landFixtures.ts. A town in a valley with
//! hamlets, roads, woods, meadows, fields, an orchard and a pond; the same with a relief grid; a river with a bridge over
//! it; an island whose sea touches all four edges.

use client_base::protocol_town::Relief;
use client_base::protocol_world::WorldStructure;
use client_worldgen::roads_basics::inside;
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
            let rr = r * (1.0 + 0.12 * libm::sin(a * 3.0));
            [cx + libm::cos(a) * rr, cz + libm::sin(a) * rr]
        })
        .collect()
}

/// A world of `meta` round `plots`, with nothing indoors.
pub fn big_world(meta: Value, plots: Value, side: f64) -> WorldStructure {
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    serde_json::from_value(json!({
        "version": 1, "lotVersion": 1, "mode": "living", "width": side, "depth": side, "objects": [], "sims": [], "households": [],
        "plots": plots, "exits": [], "rooms": vec![0; (side * side) as usize], "walls": [], "openings": [], "meta": meta, "meshes": { "walls": m, "wallsLow": m, "floors": m }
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

/// A big world's look: the countryside's land, with `extra` over it.
fn look(extra: Value, kind: &str) -> Value {
    let mut land = json!({
        "hills": 11, "rise": 44, "rim": 28, "rimFrom": 60, "forest": 0, "treeline": 2, "conifers": 0.5, "birches": 0.5,
        "grass": ["#6F9A3E", "#86A84A", "#A2AE5A", "#638A3E"],
    });
    for (k, v) in extra.as_object().into_iter().flatten() {
        land[k] = v.clone();
    }
    json!({ "kind": kind, "size": "big", "landscape": land })
}

/// A big world as saves before relief have it: zones, no relief.
pub fn plain_world(extra: Value, kind: &str) -> WorldStructure {
    big_world(
        json!({ "seed": 4242, "name": "Fixton", "roads": town_roads(), "zones": town_zones(), "world": look(extra, kind) }),
        town_plots(),
        SIDE,
    )
}

/// `plain_world` with nothing over the countryside's land.
pub fn plain() -> WorldStructure {
    plain_world(json!({}), "country")
}

/// The mountains' look (`mountains` 140 m), as a classic mountain world has it.
pub fn mountains() -> Value {
    json!({ "hills": 12, "rise": 24, "rim": 40, "rimFrom": 50, "forest": 0.1, "treeline": 2, "conifers": 0.9, "mountains": 140 })
}

/// A relief grid as the generator writes one: a valley along z = SIDE / 2 whose sides climb from 0 at 70 m off its floor
/// to `top` m at the world's edge, the valley's low-z side `low` as high.
pub fn valley_relief(top: f64, low: f64) -> Relief {
    let cell = 16.0;
    let cols = (SIDE / cell).ceil();
    let water: Vec<Vec<[f64; 2]>> = vec![blob(60.0, 300.0, 30.0)];
    let mut h = Vec::new();
    for j in 0..cols as usize {
        for i in 0..cols as usize {
            let (x, z) = ((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
            let off = (z - SIDE / 2.0).abs();
            let t = libm::pow(1f64.min(0f64.max((off - 70.0) / (SIDE / 2.0 - 70.0))), 1.4);
            let m = top * t * if z < SIDE / 2.0 { low } else { 1.0 };
            h.push(if water.iter().any(|p| inside(p, x, z)) {
                0.0
            } else {
                client_base::js::round(m * 10.0)
            });
        }
    }
    Relief {
        cell,
        cols,
        rows: cols,
        h,
    }
}

/// The town in a valley: `plain_world` with a relief grid (sides `top` m high), `slope` and the rest given.
pub fn relief_world(top: f64, extra: Value, kind: &str) -> WorldStructure {
    let mut world = plain_world(extra, kind);
    world.meta.as_mut().expect("a meta").relief = Some(valley_relief(top, 0.45));
    world
}

/// An island: the sea all round, the town on it, and a causeway east out over the sea to past the edge.
pub fn island_world() -> WorldStructure {
    let mut world = plain_world(json!({}), "island");
    let n = 64;
    let coast: Vec<[f64; 2]> = (0..n)
        .map(|k| {
            let a = (k as f64 / n as f64) * PI * 2.0;
            let (c, s) = (libm::cos(a), libm::sin(a));
            let r = SIDE
                * 0.44
                * libm::pow(
                    libm::pow(c.abs(), 3.0) + libm::pow(s.abs(), 3.0),
                    -1.0 / 3.0,
                );
            [SIDE / 2.0 + c * r, SIDE / 2.0 + s * r]
        })
        .collect();
    let coast_x = coast.iter().map(|p| p[0]).fold(f64::NEG_INFINITY, f64::max);
    let meta = world.meta.as_mut().expect("a meta");
    let mut zones: Vec<Value> = town_zones()
        .into_iter()
        .filter(|z| z["kind"] != "water")
        .collect();
    zones.push(json!({ "kind": "water", "poly": rect(-40.0, -40.0, SIDE + 40.0, SIDE + 40.0) }));
    zones.push(json!({ "kind": "water", "poly": coast }));
    meta.zones = serde_json::from_value(Value::Array(zones)).expect("zones");
    let from = 330.0;
    let mut roads: Vec<Value> = town_roads()
        .as_array()
        .expect("roads")
        .iter()
        .filter(|r| {
            !r["ends"]
                .as_array()
                .is_some_and(|e| e.contains(&json!("out")))
        })
        .cloned()
        .collect();
    roads.push(json!({ "points": [[330, 256], [SIDE, 256]], "width": 7, "ends": ["join", "out"], "kind": "country", "name": "Fix Causeway", "bridge": [coast_x - 2.0 - from, SIDE - from] }));
    meta.roads = serde_json::from_value(Value::Array(roads)).expect("roads");
    world
}

/// FNV-1a over the bytes of `values` as 32-bit floats (the tests' `digest`).
pub fn digest(values: impl IntoIterator<Item = f32>) -> String {
    let mut h: u32 = 0x811c9dc5;
    for v in values {
        for b in v.to_le_bytes() {
            h = (h ^ u32::from(b)).wrapping_mul(0x01000193);
        }
    }
    format!("{h:x}")
}
