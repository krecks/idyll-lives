//! What the bench hooks `__osw.sound()`, `.mix()` and `.soundOf()` answer (`game/session.ts`, `render-plan/hooks.md`):
//! the JSON shapes as the TS gives them.

use crate::commands::{Mixer, Port, S_DUCK, S_LIMIT, S_SPEAKING};
use crate::lifecycle::Lifecycle;
use crate::made::Maker;
use client_base::content_index::Content;
use client_base::settings::Settings;
use client_media::world_sound_of::{end_sound_of, sound_of};
use serde_json::{Value, json};

/// `mixNow()`: how many voices are speaking, the world's level under them (1: not held down), how many dB the limiter
/// is taking off (0: nothing), each bus's level and the music's share of its own. Null before sound can play.
pub fn mix<P: Port, M: Maker>(mixer: &Mixer<P, M>, running: bool, settings: &Settings) -> Value {
    if !running {
        return Value::Null;
    }
    let [effects, voices, world] = Lifecycle::bus_levels(settings);
    json!({
        "speaking": mixer.stat(S_SPEAKING),
        "duck": f64::from(mixer.stat(S_DUCK)) / 1e6,
        "limiting": f64::from(mixer.stat(S_LIMIT)) / 100.0,
        "effects": effects,
        "world": world,
        "voices": voices,
        "music": Lifecycle::music_gain(settings),
    })
}

/// `__osw.soundOf(object, use, anim?, recipe?)`: what a use sounds like, and what it plays as it ends, by object and
/// use id; `anim` and `recipe` (an id) for a cooking step at it.
pub fn sound_of_use(
    content: &Content,
    object: &str,
    use_id: Option<&str>,
    anim: Option<&str>,
    recipe: Option<&str>,
) -> Value {
    let def = content
        .object_list
        .iter()
        .position(|o| o.id == object)
        .map_or(-1, |i| i as i32);
    let uses = (def >= 0).then(|| &content.object_list[def as usize].interactions);
    let it = match (uses, use_id) {
        (Some(uses), Some(id)) => uses
            .iter()
            .position(|i| i.id == id)
            .map_or(-1, |i| i as i32),
        _ => -1,
    };
    let tag = match anim {
        Some(a) => a.to_string(),
        None if it >= 0 => uses
            .and_then(|u| u[it as usize].anim.clone())
            .unwrap_or_default(),
        None => String::new(),
    };
    let cooking = recipe.map_or(0, |id| {
        content
            .recipes
            .iter()
            .position(|r| r.id == id)
            .map_or(0, |i| i as i32 + 1)
    });
    let ambient = (def >= 0)
        .then(|| content.object_list[def as usize].ambient.clone())
        .flatten()
        .filter(|a| !a.is_empty());
    json!({
        "loop": sound_of(content, &tag, def, it, cooking, ""),
        "end": end_sound_of(content, &tag, def, it),
        "ambient": ambient,
    })
}
