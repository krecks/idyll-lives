//! A draft as the goldens' JSON has it, its land as its `landHash` (the form the goldens hash; tests and `test-support`).

use super::NeighbourhoodDraft;
use crate::land::land_hash;
use serde_json::{Map, Value, json};

fn to<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).unwrap()
}

/// A draft as the goldens hash it: its land as its `landHash`, the rest as their JSON.
pub fn draft_value(d: &NeighbourhoodDraft) -> Value {
    let mut m = Map::new();
    m.insert("name".into(), json!(d.name));
    if let Some(s) = &d.size {
        m.insert("size".into(), to(s));
    }
    m.insert("width".into(), json!(d.width));
    m.insert("depth".into(), json!(d.depth));
    m.insert("slots".into(), to(&d.slots));
    m.insert("roads".into(), to(&d.roads));
    m.insert("greens".into(), to(&d.greens));
    m.insert("households".into(), to(&d.households));
    if let Some(s) = &d.shells {
        m.insert("shells".into(), to(s));
    }
    if let Some(r) = d.residents_most {
        m.insert("residentsMost".into(), json!(r));
    }
    if let Some(s) = d.seed {
        m.insert("seed".into(), json!(s));
    }
    if let Some(w) = &d.world {
        m.insert("world".into(), to(w));
    }
    if let Some(dg) = &d.diagnostics {
        m.insert("diagnostics".into(), to(dg));
    }
    if let Some(o) = &d.open {
        let mut v = Map::new();
        v.insert("areas".into(), to(&o.areas));
        v.insert("zones".into(), to(&o.zones));
        v.insert("water".into(), to(&o.water));
        v.insert(
            "pads".into(),
            Value::Object(
                o.pads
                    .iter()
                    .map(|(k, h)| (k.to_string(), json!(h)))
                    .collect(),
            ),
        );
        v.insert("parking".into(), to(&o.parking));
        let mut opt = |k: &str, x: Option<Value>| {
            if let Some(x) = x {
                v.insert(k.into(), x);
            }
        };
        opt("carParks", o.car_parks.as_ref().map(to));
        opt("places", o.places.as_ref().map(to));
        opt("centre", o.centre.as_ref().map(to));
        opt("highStreets", o.high_streets.as_ref().map(to));
        opt("squares", o.squares.as_ref().map(to));
        opt("relief", o.relief.as_ref().map(to));
        opt(
            "heights",
            o.heights.as_ref().map(|h| {
                let cells: Map<String, Value> =
                    h.h.iter()
                        .enumerate()
                        .map(|(i, x)| (i.to_string(), json!(*x as f64)))
                        .collect();
                json!({ "cell": h.cell, "cols": h.cols, "rows": h.rows, "h": Value::Object(cells) })
            }),
        );
        opt("land", o.land.as_ref().map(|l| json!(land_hash(Some(l)))));
        opt("plan", o.plan.as_ref().map(to));
        opt("site", o.site.as_ref().map(to));
        opt("uses", o.uses.as_ref().map(to));
        opt(
            "gentle",
            o.gentle.as_ref().map(|list| {
                Value::Array(
                    list.iter()
                        .map(|g| {
                            json!({ "area": { "x": g.area.x, "z": g.area.z, "w": g.area.w, "d": g.area.d },
                                "box": { "x0": g.bbox.x0, "z0": g.bbox.z0, "x1": g.bbox.x1, "z1": g.bbox.z1 },
                                "a": g.a, "bx": g.bx, "bz": g.bz, "cx": g.cx, "cz": g.cz })
                        })
                        .collect(),
                )
            }),
        );
        m.insert("open".into(), Value::Object(v));
    }
    Value::Object(m)
}
