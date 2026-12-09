//! The street's tests: the golden and the cases by area.

mod building_dress;
mod fences;
mod fixtures;
mod golden;
mod real_town;
mod signals;
mod street_chunks;
mod street_tests;
mod town_buildings;
mod window_pools;

use crate::geometry::Geo;
use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};
use std::sync::OnceLock;

static GOLDEN: &str = include_str!("golden.json");

pub fn golden() -> &'static Value {
    static G: OnceLock<Value> = OnceLock::new();
    G.get_or_init(|| serde_json::from_str(GOLDEN).unwrap())
}

pub fn de<T: serde::de::DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).expect("a golden value")
}

/// A geometry's stat: counts, and each array's sum weighted by `(i % 7) + 1`.
pub fn stat(g: &Geo) -> Value {
    fn sum<T: Copy + Into<f64>>(a: &[T]) -> f64 {
        a.iter()
            .enumerate()
            .map(|(i, v)| (*v).into() * ((i % 7) + 1) as f64)
            .sum()
    }
    let idx: Vec<f64> = g.idx().iter().map(|v| *v as f64).collect();
    json!({ "v": g.vertex_count(), "t": g.idx().len() / 3, "pos": sum(g.pos()), "nor": sum(g.nor()), "uv": sum(g.uv()), "col": sum(g.col()), "cut": sum(g.cut()), "idx": sum(&idx) })
}

pub fn wsum(a: &[f64]) -> f64 {
    a.iter()
        .enumerate()
        .map(|(i, v)| v * ((i % 7) + 1) as f64)
        .sum()
}

/// Whether `a` (ours) is `b` (the golden's): numbers within a millionth (relative), all else equal.
pub fn same(a: &Value, b: &Value, at: &str, wrong: &mut Vec<String>) {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            if (x - y).abs() > 1e-6 * 1f64.max(y.abs()) {
                wrong.push(format!("{at}: {x} not {y}"));
            }
        }
        (Value::Array(x), Value::Array(y)) => {
            if x.len() != y.len() {
                wrong.push(format!("{at}: {} items, not {}", x.len(), y.len()));
                return;
            }
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                same(p, q, &format!("{at}[{i}]"), wrong);
            }
        }
        (Value::Object(x), Value::Object(y)) => {
            for (k, q) in y {
                match x.get(k) {
                    Some(p) => same(p, q, &format!("{at}.{k}"), wrong),
                    None if q.is_null() => {}
                    None => wrong.push(format!("{at}.{k} missing")),
                }
            }
        }
        _ if a == b => {}
        _ => wrong.push(format!("{at}: {a} not {b}")),
    }
}

pub fn check(ours: Value, theirs: &Value) {
    let mut wrong = Vec::new();
    same(&ours, theirs, "", &mut wrong);
    assert!(
        wrong.is_empty(),
        "{} differences, the first: {:#?}",
        wrong.len(),
        &wrong[..wrong.len().min(12)]
    );
}

/// A world from a fixture's JSON: the fields it leaves out filled in.
pub fn world(v: &Value) -> WorldStructure {
    let mut w = v.clone();
    w.as_object_mut().unwrap().remove("meshes");
    for o in w
        .get_mut("objects")
        .and_then(Value::as_array_mut)
        .into_iter()
        .flatten()
    {
        if o.get("quality").is_none() {
            o["quality"] = json!(0);
        }
        if o.get("sellValue").is_none() {
            o["sellValue"] = Value::Null;
        }
    }
    client_base::testing::world(w)
}
