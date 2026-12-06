//! The TS street tests' worlds (`streetChunks.test.ts`, `support/streetWorld.ts`, `porch.test.ts`), built the same way.

use super::world;
use client_base::protocol_world::WorldStructure;
use client_worldgen::land::{LAND_CELL, blank_land, encode_land};
use serde_json::{Value, json};

pub const LOTS: usize = 12;
pub const LOT_W: f64 = 20.0;

/// A garden bench of the street tests at (x, z).
pub fn thing(id: f64, x: f64, z: f64) -> Value {
    json!({ "id": id, "def": "gardenBench", "x": x, "z": z, "w": 2, "d": 1, "rot": 0 })
}

/// The street tests' three benches.
pub fn objects() -> Vec<Value> {
    vec![
        thing(1.0, 44.0, 2.0),
        thing(2.0, 61.0, 30.0),
        thing(3.0, 141.0, 3.0),
    ]
}

/// Lots along both sides of a road running along x at z = 23 (lots north z 0..20, south z 26..46).
pub fn town_json(objects: &[Value]) -> Value {
    let (mut plots, mut paths, mut facing) = (Vec::new(), Vec::new(), Vec::new());
    for i in 0..LOTS {
        for north in [true, false] {
            let x = i as f64 * LOT_W;
            let z = if north { 0.0 } else { 26.0 };
            let id = plots.len();
            let house = if north {
                json!([x + 3.0, 5, x + 13.0, 14])
            } else {
                json!([x + 4.0, 31, x + 14.0, 40])
            };
            let door = x + 8.0;
            let public = i == 5 && north;
            let mut p = json!({ "id": id, "name": id.to_string(), "x": x, "z": z, "w": LOT_W, "d": 20, "public": public, "entry": [door + 0.5, if north { 18 } else { 28 }] });
            if !public {
                p["house"] = house;
            }
            plots.push(p);
            paths.push(if north {
                json!({ "x": door, "z": 14, "w": 1, "d": 6 })
            } else {
                json!({ "x": door, "z": 26, "w": 1, "d": 5 })
            });
            paths.push(if north {
                json!({ "x": x + 14.6, "z": 9.6, "w": 3, "d": 10.4 })
            } else {
                json!({ "x": x + 15.6, "z": 26, "w": 3, "d": 10.4 })
            });
            facing.push(if north { 2 } else { 0 });
        }
    }
    let (w, d) = (LOTS as f64 * LOT_W, 46.0);
    json!({ "width": w, "depth": d, "objects": objects, "plots": plots, "rooms": vec![0; (w * d) as usize], "meta": { "kind": "town", "name": "Test", "streets": [], "paths": paths, "facing": facing, "seed": 1, "roads": [{ "points": [[-10, 23], [w + 10.0, 23]], "width": 6, "ends": ["out", "out"] }] } })
}

pub fn town(objects: &[Value]) -> WorldStructure {
    world(&town_json(objects))
}

/// Streets of houses along x at each of `roads` (z), lots either side (20 deep).
pub fn streets_json(roads: &[f64]) -> Value {
    let base = town_json(&[]);
    let (mut plots, mut paths, mut facing) = (Vec::new(), Vec::new(), Vec::new());
    for &rz in roads {
        for i in 0..LOTS {
            for north in [true, false] {
                let x = i as f64 * LOT_W;
                let z = if north { rz - 23.0 } else { rz + 3.0 };
                let id = plots.len();
                let house = if north {
                    json!([x + 3.0, z + 5.0, x + 13.0, z + 14.0])
                } else {
                    json!([x + 4.0, z + 5.0, x + 14.0, z + 14.0])
                };
                let door = x + 8.0;
                plots.push(json!({ "id": id, "name": id.to_string(), "x": x, "z": z, "w": LOT_W, "d": 20, "public": false, "entry": [door + 0.5, if north { z + 18.0 } else { z + 2.0 }], "house": house }));
                paths.push(if north {
                    json!({ "x": door, "z": z + 14.0, "w": 1, "d": 6 })
                } else {
                    json!({ "x": door, "z": z, "w": 1, "d": 5 })
                });
                facing.push(if north { 2 } else { 0 });
            }
        }
    }
    let depth = roads.iter().copied().fold(f64::NEG_INFINITY, f64::max) + 23.0;
    let width = base["width"].as_f64().unwrap();
    let mut out = base;
    out["depth"] = json!(depth);
    out["plots"] = json!(plots);
    out["rooms"] = json!(vec![0; (width * depth) as usize]);
    out["meta"]["paths"] = json!(paths);
    out["meta"]["facing"] = json!(facing);
    out["meta"]["roads"] = json!(roads.iter().map(|z| json!({ "points": [[-10, *z], [width + 10.0, *z]], "width": 6, "ends": ["out", "out"] })).collect::<Vec<_>>());
    out
}

pub fn streets(roads: &[f64]) -> WorldStructure {
    world(&streets_json(roads))
}

/// `world` on a land rising 6 % along x and 3 % along z, its town following it (or drawn, `seeded`).
pub fn on_land(world_json: &Value, seeded: &str) -> Value {
    let mut land = blank_land(
        world_json["width"].as_f64().unwrap(),
        world_json["depth"].as_f64().unwrap(),
        seeded,
    );
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            land.h[j * cols + i] =
                client_base::js::round((0.06 * i as f64 + 0.03 * j as f64) * LAND_CELL * 100.0)
                    as i16;
        }
    }
    let mut out = world_json.clone();
    out["meta"]["land"] = serde_json::to_value(encode_land(&land, None)).unwrap();
    out
}

/// `world` without the lot at index `gone`: the lots after it numbered again, their paths and facings with them.
pub fn without(w: &Value, gone: usize) -> Value {
    let mut out = w.clone();
    let plots: Vec<Value> = w["plots"]
        .as_array()
        .unwrap()
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != gone)
        .map(|(_, p)| p.clone())
        .enumerate()
        .map(|(i, mut p)| {
            p["id"] = json!(i);
            p["name"] = json!(i.to_string());
            p
        })
        .collect();
    out["plots"] = json!(plots);
    out["meta"]["paths"] = json!(
        w["meta"]["paths"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(k, _)| k / 2 != gone)
            .map(|(_, p)| p.clone())
            .collect::<Vec<_>>()
    );
    out["meta"]["facing"] = json!(
        w["meta"]["facing"]
            .as_array()
            .unwrap()
            .iter()
            .enumerate()
            .filter(|(i, _)| *i != gone)
            .map(|(_, p)| p.clone())
            .collect::<Vec<_>>()
    );
    out
}

/// The menus' parked cars: one on each driveway, the removed lot's (`gone`) going with it.
pub fn parked(w: &Value, gone: Option<usize>) -> Value {
    let mut out = w.clone();
    let cars: Vec<Value> = w["plots"].as_array().unwrap().iter().enumerate().filter(|(i, p)| Some(*i) != gone && !p["public"].as_bool().unwrap()).map(|(i, p)| json!({ "plot": i, "x": p["x"].as_f64().unwrap() + 16.0, "z": p["z"].as_f64().unwrap() + 10.0, "yaw": 0, "body": i % 3, "paint": i % 4 })).collect();
    out["cars"] = json!(cars);
    out
}

/// `town`'s lots on open land 400 by 200 m, the road on past them to x 390; `country`: a country road off it at x 320.
pub fn with_country(country: bool) -> Value {
    let mut base = town_json(&objects());
    let (w, d) = (400.0, 200.0);
    let main = json!({ "points": [[-10, 23], [390, 23]], "width": 6, "ends": ["out", "out"] });
    let away = json!({ "points": [[320, 26], [320, 110], [330, 190]], "width": 5, "ends": ["join", "out"], "kind": "country" });
    base["width"] = json!(w);
    base["depth"] = json!(d);
    base["rooms"] = json!(vec![0; (w * d) as usize]);
    base["meta"]["roads"] = if country {
        json!([main, away])
    } else {
        json!([main])
    };
    base
}

/// Two houses each side of a street along x, its middle at z = `mid`, `width` m wide (`support/streetWorld.ts`).
pub fn street_town(mid: f64, width: f64, extra: Value) -> WorldStructure {
    let (north, south) = (mid - width / 2.0, mid + width / 2.0);
    let lots = [
        (0.0, 20.0, 0.0, north, 8.0, 2),
        (20.0, 18.0, 0.0, north, 28.0, 2),
        (0.0, 20.0, south, 46.0 - south, 9.0, 0),
        (20.0, 18.0, south, 46.0 - south, 27.0, 0),
    ];
    let plots: Vec<Value> = lots.iter().enumerate().map(|(id, &(x, w, z, d, door, facing))| {
        let house = if facing == 2 { json!([x + 3.0, 5, x + 14.0, 13]) } else { json!([x + 4.0, south + 5.0, x + 15.0, south + 13.0]) };
        json!({ "id": id, "name": id.to_string(), "x": x, "z": z, "w": w, "d": d, "public": false, "entry": [door + 0.5, if facing == 2 { north - 1.0 } else { south + 1.0 }], "house": house })
    }).collect();
    let paths: Vec<Value> = lots
        .iter()
        .map(|&(_, _, _, _, door, facing)| {
            if facing == 2 {
                json!({ "x": door, "z": 13, "w": 1, "d": north - 13.0 })
            } else {
                json!({ "x": door, "z": south, "w": 1, "d": 5 })
            }
        })
        .collect();
    let mut v = json!({ "width": 38, "depth": 46, "objects": [], "plots": plots, "rooms": vec![0; 38 * 46], "meta": { "kind": "town", "name": "Test", "streets": [], "roads": [{ "points": [[0, mid], [38, mid]], "width": width, "ends": ["out", "out"] }], "paths": paths, "facing": lots.iter().map(|l| l.5).collect::<Vec<_>>(), "seed": 1 } });
    for (k, x) in extra.as_object().unwrap() {
        v[k] = x.clone();
    }
    world(&v)
}

/// The street tests' real town (`fixtures/realTown.ts`), as the TS built it (golden.ts).
pub fn real_town_json() -> Value {
    super::golden()["street"]["worlds"]["real"].clone()
}
