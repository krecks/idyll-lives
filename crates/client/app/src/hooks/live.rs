//! `__sims`, `__cars`, `__lights` (`web/src/debug/sims.ts`, `game/session.ts:1225`): the residents, cars and signal
//! heads as the newest snapshot shows them. Plain functions of the snapshot, its layout, the content and the views.

use client_base::content_index::Content;
use client_base::protocol_ui::SimView;
use client_base::snapshot_layout::SnapshotLayout;
use serde_json::{Value, json};

const POSES: [&str; 3] = ["stand", "sit", "lie"];

/// `liveSims`: every resident in the snapshot.
pub fn sims(
    snap: &[f32],
    layout: &SnapshotLayout,
    content: &Content,
    views: &[std::sync::Arc<SimView>],
) -> Value {
    let k = &layout.sim;
    let n = rows(
        snap,
        layout.header.sim_count,
        layout.header_len,
        layout.sim_stride,
    );
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        let o = (layout.header_len + i as f64 * layout.sim_stride) as usize;
        let at = |f: f64| f64::from(snap[o + f as usize]);
        let field = |f: Option<f64>, none: f64| f.map_or(none, at);
        let id = at(k.id);
        let view = views.iter().find(|v| v.id == id);
        let object_id = at(k.object) as i32;
        let def = content
            .object_list
            .get(field(k.object_def, -1.0) as i32 as usize);
        let interaction = field(k.interaction, -1.0) as i32;
        let action = at(k.action) as i32;
        let held = field(k.held, 0.0) as i32;
        let recipe = field(k.recipe, 0.0) as i32;
        let partner = at(k.partner) as i32;
        let ride = field(k.ride, -1.0);
        let on_object = object_id >= 0;
        let parked = (ride <= -2.0 && k.park_x.is_some()).then(|| {
            json!({ "id": -2.0 - ride, "x": field(k.park_x, 0.0), "z": field(k.park_z, 0.0), "yaw": field(k.park_yaw, 0.0) })
        });
        let needs = view.filter(|v| v.detail).map(|v| {
            content
                .needs
                .iter()
                .enumerate()
                .map(|(j, n)| (n.id.clone(), json!(v.needs.get(j).copied().unwrap_or(0.0))))
                .collect::<serde_json::Map<_, _>>()
        });
        out.push(json!({
            "id": id,
            "name": view.map_or("", |v| &v.name),
            "household": view.map_or(-1.0, |v| v.household),
            "plot": view.and_then(|v| v.plot),
            "away": at(k.away) > 0.0,
            "x": at(k.x), "z": at(k.z), "storey": field(k.height, 0.0), "yaw": at(k.yaw),
            "pose": POSES.get(at(k.pose) as i32 as usize).unwrap_or(&"stand"),
            "moving": at(k.moving) > 0.0,
            "object": on_object.then_some(object_id),
            "def": if on_object { def.map(|d| d.id.as_str()) } else { None },
            "interaction": if on_object { def.and_then(|d| d.interactions.get(interaction as usize)).map(|i| i.id.as_str()) } else { None },
            "using": on_object && action >= 0,
            "action": (action >= 0).then(|| layout.actions.get(action as usize)).flatten(),
            "held": (held > 0).then(|| layout.items.as_ref().and_then(|l| l.get(held as usize - 1))).flatten(),
            "recipe": (recipe > 0).then(|| layout.recipes.as_ref().and_then(|l| l.get(recipe as usize - 1))).flatten(),
            "partner": (partner >= 0).then_some(partner),
            "ride": (ride >= 0.0).then_some(ride),
            "parked": parked,
            "needs": needs,
            "doing": view.and_then(|v| v.actions.first()).map(|a| &a.label),
            "queue": view.map_or_else(Vec::new, |v| v.actions.iter().skip(1).map(|a| a.label.clone()).collect()),
        }));
    }
    Value::Array(out)
}

/// The rows a count in the header says, as many as lie inside the snapshot (the TS read past it as NaN).
fn rows(snap: &[f32], count: f64, base: f64, stride: f64) -> usize {
    let said = snap.get(count as usize).map_or(0, |&n| n as usize);
    said.min(
        (snap.len() as f64 - base)
            .max(0.0)
            .div_euclid(stride.max(1.0)) as usize,
    )
}

/// `__cars()`: `[{car, x, z, yaw, shown, kind, doors}]` (kind 1: a work taxi; doors: the open doors' bits).
pub fn cars(snap: &[f32], layout: &SnapshotLayout) -> Value {
    let (Some(f), Some(base), Some(stride), Some(count)) = (
        &layout.car,
        layout.car_base,
        layout.car_stride,
        layout.header.car_count,
    ) else {
        return json!([]);
    };
    (0..rows(snap, count, base, stride))
        .map(|k| {
            let o = (base + k as f64 * stride) as usize;
            let at = |f: f64| f64::from(snap[o + f as usize]);
            let taxi = f.kind.zip(f.kinds.as_ref()).is_some_and(|(kind, kinds)| f64::from(snap[o + kind as usize]) == kinds.taxi);
            let doors = f.doors.map_or(0.0, at);
            json!({ "car": k, "x": at(f.x), "z": at(f.z), "yaw": at(f.yaw), "shown": at(f.shown), "kind": u8::from(taxi), "doors": doors })
        })
        .collect()
}

/// `__lights()`: `[{head, x, z, yaw, shown, state}]`, state `red`, `amber`, `green` or `walk`.
pub fn lights(snap: &[f32], layout: &SnapshotLayout) -> Value {
    let (Some(f), Some(base), Some(stride), Some(count)) = (
        &layout.light,
        layout.light_base,
        layout.light_stride,
        layout.header.light_count,
    ) else {
        return json!([]);
    };
    let s = &f.states;
    (0..rows(snap, count, base, stride))
        .map(|k| {
            let o = (base + k as f64 * stride) as usize;
            let at = |f: f64| f64::from(snap[o + f as usize]);
            let state = [("red", s.red), ("amber", s.amber), ("green", s.green), ("walk", s.walk)]
                .into_iter()
                .find(|(_, v)| *v == at(f.state))
                .map_or("red", |(n, _)| n);
            json!({ "head": k, "x": at(f.x), "z": at(f.z), "yaw": at(f.yaw), "shown": at(f.shown), "state": state })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::snapshot_layout::read_layout;
    use client_base::testing::merged_content;

    /// Equal as JSON is in the page: a number is its f64 (1.0 is 1).
    fn same(a: &Value, b: &Value) -> bool {
        match (a, b) {
            (Value::Number(x), Value::Number(y)) => x.as_f64() == y.as_f64(),
            (Value::Array(x), Value::Array(y)) => {
                x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
            }
            (Value::Object(x), Value::Object(y)) => {
                x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
            }
            _ => a == b,
        }
    }

    /// `goldens/live.ts`: the TS's answers for a hand-made snapshot, with the shipped content.
    #[test]
    fn sims_cars_and_lights_equal_the_tss() {
        let g: Value = serde_json::from_str(include_str!("../../goldens/live.json")).unwrap();
        let layout = read_layout(&g["layout"].to_string()).unwrap();
        let snap: Vec<f32> = g["snap"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        let content = Content::new(merged_content()).unwrap();
        let views: Vec<std::sync::Arc<SimView>> = g["views"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| {
                let mut v = v.clone();
                for (k, d) in [
                    ("traits", json!([])),
                    ("perks", json!([])),
                    ("mood", json!(0)),
                    ("emotion", Value::Null),
                    ("feelings", json!([])),
                    ("skills", json!([])),
                    ("awayUntil", Value::Null),
                    ("visiting", Value::Null),
                    ("job", Value::Null),
                ] {
                    v[k] = d;
                }
                for a in v["actions"].as_array_mut().unwrap() {
                    a["object"] = Value::Null;
                    a["target"] = Value::Null;
                    a["progress"] = json!(0);
                    a["directed"] = json!(false);
                    a["active"] = json!(false);
                }
                std::sync::Arc::new(serde_json::from_value(v).unwrap())
            })
            .collect();
        let got = sims(&snap, &layout, &content, &views);
        assert!(same(&got, &g["sims"]), "{got}");
        assert!(same(&cars(&snap, &layout), &g["cars"]));
        assert!(same(&lights(&snap, &layout), &g["lights"]));
        // (The golden's things are the ones the content has at those places.)
        let defs: Vec<&str> = [2, 4, 3]
            .iter()
            .map(|&i| content.object_list[i].id.as_str())
            .collect();
        assert_eq!(json!(defs), g["defs"]);
    }
}
