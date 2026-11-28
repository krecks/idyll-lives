//! The port against the TS itself: houses built by both (`golden.ts`, run in bun on web/src), every part's vertex and
//! triangle counts and weighted sums of its arrays compared; doors, shrubs, trees, rooms, surfaces, lamps, far looks.

use super::*;
use client_base::protocol_world::{PorchInfo, PorchPieceInfo};
use serde::de::DeserializeOwned;

static GOLDEN: &str = include_str!("golden.json");

fn de<T: DeserializeOwned>(v: &Value) -> T {
    serde_json::from_value(v.clone()).expect("a golden value")
}

/// `stat` of golden.ts: counts, and each array's sum weighted by `(i % 7) + 1`.
fn stat(name: &str, g: &Geo) -> Value {
    fn sum<T: Copy + Into<f64>>(a: &[T]) -> f64 {
        a.iter()
            .enumerate()
            .map(|(i, v)| (*v).into() * ((i % 7) + 1) as f64)
            .sum()
    }
    let idx: Vec<f64> = g.idx().iter().map(|v| *v as f64).collect();
    json!({ "name": name, "v": g.vertex_count(), "t": g.idx().len() / 3, "pos": sum(g.pos()), "nor": sum(g.nor()), "uv": sum(g.uv()), "col": sum(g.col()), "cut": sum(g.cut()), "idx": sum(&idx) })
}

/// Whether `a` (ours) is `b` (the TS's): numbers within a millionth (relative), all else equal.
fn same(a: &Value, b: &Value, at: &str, wrong: &mut Vec<String>) {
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
                    None => wrong.push(format!("{at}.{k} missing")),
                }
            }
        }
        _ if a == b => {}
        _ => wrong.push(format!("{at}: {a} not {b}")),
    }
}

fn looks(v: &Value) -> HouseLooks {
    if v.is_null() {
        return HouseLooks::default();
    }
    let list = |k: &str| v.get(k).cloned().unwrap_or(json!([]));
    HouseLooks {
        coverings: de(&list("coverings")),
        floors: de(&list("floors")),
        doors: de(&list("doors")),
        windows: de(&list("windows")),
        roofs: v.get("roofs").map(de),
        roof_colors: v.get("roofColors").map(de),
    }
}

fn plan_value(p: &HousePlan) -> Value {
    let parts: Vec<Value> = p.parts.iter().map(|q| stat(&q.name, &q.geo)).collect();
    let doors: Vec<Value> = p
        .doors
        .iter()
        .map(|d| json!({ "pivot": d.pivot, "close": d.close, "opens": d.opens, "front": d.front, "slide": d.slide, "parts": d.parts.iter().map(|q| stat(&q.name, &q.geo)).collect::<Vec<_>>() }))
        .collect();
    let rooms: Vec<Value> = p
        .rooms
        .iter()
        .map(|(r, t)| json!([r, { "n": t.n, "sx": t.sx, "sz": t.sz }]))
        .collect();
    json!({ "parts": parts, "doors": doors, "shrubs": p.shrubs, "trees": p.trees, "rooms": rooms, "faces": p.surfaces.faces.iter().map(|f| &f.0).collect::<Vec<_>>(), "floors": p.surfaces.floors.len() })
}

#[test]
fn houses_are_built_as_the_ts_builds_them() {
    let golden: Value = serde_json::from_str(GOLDEN).unwrap();
    let mut wrong: Vec<String> = Vec::new();
    for (key, case) in golden.as_object().unwrap() {
        if key.starts_with("sil-") || key.starts_with("far-") {
            continue;
        }
        let w = world(case["world"].clone());
        let v: ViewRect = {
            let v = &case["view"];
            view(
                v["x"].as_f64().unwrap(),
                v["z"].as_f64().unwrap(),
                v["w"].as_f64().unwrap(),
                v["d"].as_f64().unwrap(),
            )
        };
        let o = &case["opts"];
        let never = |_: f64, _: f64| false;
        let holes: Vec<i64> = o.get("holes").map(de).unwrap_or_default();
        let landings: Vec<i64> = o.get("landings").map(de).unwrap_or_default();
        let build = StoreyBuild {
            upper: o["upper"].as_bool().unwrap_or(false),
            preview: o["preview"].as_bool().unwrap_or(false),
            covered: (o["covered"] == json!(false)).then_some(&never as &dyn Fn(f64, f64) -> bool),
            holes: o.get("holes").map(|_| holes.as_slice()),
            landings: o.get("landings").map(|_| landings.as_slice()),
            ..Default::default()
        };
        let mut planner = HousePlanner::new();
        planner.set_looks(looks(&case["looks"]));
        let plan = planner.build(&w, Some(&v), &build).expect("a house");
        same(&plan_value(&plan), &case["result"], key, &mut wrong);
    }
    assert_eq!(
        wrong.iter().take(20).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "{} differences",
        wrong.len()
    );
}

#[test]
fn silhouettes_and_far_houses_are_built_as_the_ts_builds_them() {
    let golden: Value = serde_json::from_str(GOLDEN).unwrap();
    let mut wrong: Vec<String> = Vec::new();
    let walled = |axis: Axis, x: f64, _: f64| axis == Axis::V && x == 3.0;
    for (key, case) in golden.as_object().unwrap() {
        let planner = HousePlanner::new();
        if key.starts_with("sil-") {
            let s = &case["spec"];
            let n = |k: &str| s[k].as_f64().unwrap();
            let garage = &s["garage"];
            let spec = SilhouetteSpec {
                x0: n("x0"),
                z0: n("z0"),
                x1: n("x1"),
                z1: n("z1"),
                lot: [
                    s["lot"]["x"].as_f64().unwrap(),
                    s["lot"]["z"].as_f64().unwrap(),
                ],
                front: de(&s["front"]),
                door: s["door"].as_f64(),
                dressing_only: s["dressingOnly"].as_bool().unwrap_or(false),
                lived: s["lived"].as_bool().unwrap_or(false),
                porches: s.get("porches").map(de::<Vec<PorchInfo>>),
                pieces: s.get("pieces").map(de::<Vec<PorchPieceInfo>>),
                walled: s
                    .get("walled")
                    .map(|_| &walled as &dyn Fn(Axis, f64, f64) -> bool),
                garage: garage.is_object().then(|| GarageSpec {
                    x0: garage["x0"].as_f64().unwrap(),
                    z0: garage["z0"].as_f64().unwrap(),
                    x1: garage["x1"].as_f64().unwrap(),
                    z1: garage["z1"].as_f64().unwrap(),
                    door: None,
                }),
                storeys: s["storeys"].as_f64(),
                cover: s["cover"].as_f64(),
                ..Default::default()
            };
            let openings: Vec<Opening> = de(&case["openings"]);
            let l = &case["layout"];
            let layout = client_base::storeys::StoreyLayout {
                depth: l["depth"].as_f64().unwrap(),
                storey_depth: l["storeyDepth"].as_f64(),
                storeys: l["storeys"].as_f64(),
                basement: None,
            };
            let plan = planner.silhouettes(&[spec], &openings, Some(&layout));
            let lamps: Vec<Value> = plan
                .lamps
                .iter()
                .map(|(v, look)| {
                    let mut a = json!(v);
                    if let Some(l) = look {
                        a.as_array_mut().unwrap().push(json!(l));
                    }
                    a
                })
                .collect();
            let ours = json!({ "parts": plan.parts.iter().map(|q| stat(&q.name, &q.geo)).collect::<Vec<_>>(), "homes": plan.homes.iter().map(|h| stat("panes", &h.1)).collect::<Vec<_>>(), "lamps": lamps });
            same(
                &ours,
                &json!({ "parts": case["parts"], "homes": case["homes"], "lamps": case["lamps"] }),
                key,
                &mut wrong,
            );
        } else if key.starts_with("far-") {
            let p = &case["plot"];
            let g = &p["garage"];
            let plot = FarPlot {
                x: p["x"].as_f64().unwrap(),
                z: p["z"].as_f64().unwrap(),
                house: de(&p["house"]),
                storeys: p["storeys"].as_f64(),
                garage: g.is_object().then(|| GarageSpec {
                    x0: g["x0"].as_f64().unwrap(),
                    z0: g["z0"].as_f64().unwrap(),
                    x1: g["x1"].as_f64().unwrap(),
                    z1: g["z1"].as_f64().unwrap(),
                    door: None,
                }),
                ..Default::default()
            };
            let mut geo = Geo::new();
            planner.far_house(&mut geo, &plot);
            let bare = FarPlot {
                storeys: None,
                garage: None,
                ..plot.clone()
            };
            let look = planner.far_look(&bare);
            let shape = match look.shape {
                client_base::content_types_b::RoofShape::Gable => "gable",
                client_base::content_types_b::RoofShape::Hip => "hip",
                client_base::content_types_b::RoofShape::Flat => "flat",
            };
            let parts: Vec<Value> = look
                .parts
                .iter()
                .map(|q| {
                    let mut v =
                        json!({ "box": q.r#box, "from": q.from, "to": q.to, "rise": q.rise });
                    if let Some(w) = &q.wall {
                        v["wall"] = json!(w);
                    }
                    v
                })
                .collect();
            let ours = json!({ "geo": stat("far", &geo), "look": { "box": look.r#box, "wall": look.wall, "roof": look.roof, "shape": shape, "parts": parts }, "top": planner.roof_top(&bare) });
            same(
                &ours,
                &json!({ "geo": case["geo"], "look": case["look"], "top": case["top"] }),
                key,
                &mut wrong,
            );
        }
    }
    assert_eq!(
        wrong.iter().take(20).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "{} differences",
        wrong.len()
    );
}
