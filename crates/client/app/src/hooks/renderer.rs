//! `__renderer`'s members (`RendererDebugHooks`, `web/src/render/types.ts`): plain data about what the lot draws,
//! as JSON. The TS hung them on an engine object; here each is a hook of its own (`__renderer.objectClips`...).

use client_scene::model_entry::Motions;
use client_scene::objects::LotObjects;
use serde_json::{Value, json};

/// `objectClips(id)`: `[name, {kind, time, duration}][]` (the TS's Map as entries), null when it has none.
pub fn object_clips(objects: &LotObjects, id: f64) -> Value {
    objects.motion.clips_of(id).map_or(Value::Null, |clips| {
        clips
            .into_iter()
            .map(|(name, c)| {
                json!([name, { "kind": format!("{:?}", c.kind).to_lowercase(), "time": c.time, "duration": c.duration }])
            })
            .collect()
    })
}

/// `objectMotions(id)`: the clips that play without a use (null: its model has none).
pub fn object_motions(objects: &LotObjects, id: f64) -> Value {
    objects
        .motion
        .motions_of(id)
        .and_then(motions)
        .unwrap_or(Value::Null)
}

fn motions(m: &Motions) -> Option<Value> {
    let mut v = serde_json::Map::new();
    for (key, clip) in [
        ("idle", &m.idle),
        ("growth", &m.growth),
        ("night", &m.night),
        ("open", &m.open),
        ("running", &m.running),
    ] {
        if let Some(c) = clip {
            v.insert(key.into(), json!(c));
        }
    }
    if let Some(c) = &m.clock {
        v.insert(
            "clock".into(),
            json!({ "hour": c.hour, "minute": c.minute }),
        );
    }
    (!v.is_empty()).then_some(Value::Object(v))
}

/// `objectBox(id)`: `{height, bottom}` of a placed thing as drawn (null: not placed).
pub fn object_box(objects: &LotObjects, id: f64) -> Value {
    objects.placed.iter().find(|p| p.id == id).map_or(
        Value::Null,
        |p| json!({ "height": p.height, "bottom": p.bottom }),
    )
}

/// `cameraInfo()`: the game camera's lens and limits.
pub fn camera_info() -> Value {
    use client_base::lens::{BETA_LIMITS, LENS, RADIUS_LIMITS};
    json!({ "fov": LENS.fov, "radius": RADIUS_LIMITS, "beta": BETA_LIMITS })
}
