//! The game's debug hooks that read the world as the simulation's snapshot has it (D-02, `render-plan/hooks.md`):
//! `__sims`, `__cars`, `__lights`, `__content`, `__places`; `__llmBench` (`llm_bench`). Bench builds only, but the
//! perf spans (`spans`), which a `dev` build's play log has too. The session's own hooks (`__osw`,
//! `__world`, `__controls`) are the lot view's (`lot_view/play.rs`); the renderer's are in `renderer.rs`.

#[cfg(feature = "bench")]
pub mod live;
#[cfg(all(target_arch = "wasm32", feature = "bench"))]
pub mod llm_bench;
#[cfg(feature = "bench")]
pub mod renderer;
pub mod spans;

use client_base::content_index::Content;
use client_base::protocol_town::PlotInfo;
use client_base::protocol_town::WorldMeta;
use serde_json::{Value, json};

/// `__content()`: the content as the checks read it (`needs, skills, socials, phoneActions`, the lists whole), or
/// `__content('object', id)`: that object's definition (the TS `__content.object(id)`; null when there is none).
pub fn content(content: &Content, args: &[Value]) -> Value {
    if args.first().and_then(Value::as_str) == Some("object") {
        let def = args
            .get(1)
            .and_then(Value::as_str)
            .and_then(|id| content.object(id));
        return serde_json::to_value(def).unwrap_or(Value::Null);
    }
    json!({
        "needs": content.needs, "skills": content.skills, "socials": content.socials,
        "phoneActions": content.phone_actions, "objectIds": content.object_list.iter().map(|o| &o.id).collect::<Vec<_>>(),
    })
}

/// `__places()`: every named place with a lot of its own. `template` is null: the layout it was stamped from is
/// matched against `houses.json`, which the client does not load (see the notes).
pub fn places(meta: Option<&WorldMeta>, plots: &[PlotInfo]) -> Value {
    let list = meta.and_then(|m| m.places.as_deref()).unwrap_or_default();
    list.iter()
        .filter_map(|p| {
            let plot = plots.get(p.plot as usize)?;
            let mut v = json!({ "name": p.name, "kind": p.kind, "plot": plot.id, "template": Value::Null,
                "w": plot.w, "d": plot.d, "storeys": plot.storeys.unwrap_or(1.0) });
            if let Some(h) = &p.hours {
                v["hours"] = json!(h);
            }
            Some(v)
        })
        .collect()
}

/// `__lookInside(name)`'s plot: the lot of the place called `name`.
pub fn place_plot(meta: Option<&WorldMeta>, name: &str) -> Option<f64> {
    meta?
        .places
        .as_deref()?
        .iter()
        .find(|p| p.name == name)
        .map(|p| p.plot)
}

thread_local! {
    /// `__crash('render')`: every frame fails (`main_loop` panics at the next one).
    pub static FAIL_FRAMES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// `__birds()`: `{stats, inside, birds}`, each bird's species, state and place.
pub fn birds_json(d: &client_scene::birds::BirdDebug) -> Value {
    let s = &d.stats;
    json!({
        "stats": { "flights": s.flights, "hops": s.hops, "lawn": s.lawn, "roof": s.roof, "scaredBy": s.scared_by,
            "scaredCamera": s.scared_camera, "inside": s.inside },
        "inside": d.inside.iter().map(|i| json!({ "species": i.species, "at": i.at, "top": i.top, "path": i.path,
            "hop": i.hop })).collect::<Vec<_>>(),
        "birds": d.birds.iter().map(|b| json!({ "id": b.id, "species": b.species.id(), "state": b.state,
            "x": b.x, "y": b.y, "z": b.z, "home": b.home, "drawn": b.drawn })).collect::<Vec<_>>(),
    })
}
