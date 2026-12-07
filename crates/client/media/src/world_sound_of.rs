//! The sound of what a resident does: a port of web/src/audio/world.ts:60-140 (W0-095), with `knocks` and `shut_sound_of`.

use std::sync::Mutex;

use client_base::content_index::Content;

use crate::audio_catalog::{loop_def, once_kinds};
use crate::audio_events::use_sounds;

/// Seconds a bath runs before the water's turned off and the bather settles in.
pub const BATH_FILL: f64 = 7.0;

/// What each action sounds like (content animation tags; unknown tags are silent; see also `sound_of`).
pub const ACTION_SOUNDS: [(&str, &str); 15] = [
    ("cook", "sizzle"),
    // The cooking steps (content `recipes`): a knife on a board, a pan, the grill.
    ("chop", "chop"),
    ("stir", "sizzle"),
    ("flip", "sizzle"),
    ("shower", "shower"),
    ("bath", "bathFill"),
    ("wash", "tap"),
    ("watch", "tv"),
    ("music", "music"),
    ("listen", "music"),
    ("dance", "music"),
    // A cooking step in an oven: its fan (a pizza oven's fire, a microwave's hum: by the object's `sounds`).
    ("bake", "ovenFan"),
    // At a computer, a keyboard; plants watered from a can, a hedge or a rose cut back with shears.
    ("type", "typing"),
    ("water", "wateringCan"),
    ("prune", "shears"),
];

/// The sound of the action animation `tag` by `ACTION_SOUNDS`.
fn action_sound(tag: &str) -> Option<&'static str> {
    ACTION_SOUNDS
        .iter()
        .find(|(k, _)| *k == tag)
        .map(|(_, v)| *v)
}

/// Content `sound` that silences a use whose animation would otherwise make one (toast isn't fried).
const SILENT: &str = "none";

/// Plates eaten with a fork (`render/shared/characters/actions.ts` `EATEN_WITH`): then eating sounds of cutlery.
const EATEN_WITH_FORK: [&str; 7] = [
    "mealPlate",
    "leftovers",
    "pieSlice",
    "cakeSlice",
    "freshPlate",
    "bbqPlate",
    "tastingPlate",
];

/// Whether `plate` (content `items`) is eaten with a fork: then eating sounds of cutlery (`audio/world.ts`).
pub fn eaten_with_fork(plate: &str) -> bool {
    EATEN_WITH_FORK.contains(&plate)
}

/// What a resident's action sounds like, by what they use: the use's own `sound` (not a recipe's,
/// whose steps sound by where they're done, nor one helped to at a self-serve: `use_sounds`), else the cooking step's (`recipe`: the snapshot's,
/// index + 1; a bake), else the object's for that animation (`sounds`: an oven's `stir` is silent),
/// else by the animation (`ACTION_SOUNDS`), with washing by what's washed and eating by what's eaten
/// (`plate`, its item id: cutlery if it's eaten with a fork, else nothing: an apple, a sandwich). A sound
/// played once (a fridge door) is played as the action starts. `def` and `interaction` are the
/// snapshot's (-1: none).
pub fn sound_of(
    content: &Content,
    tag: &str,
    def: i32,
    interaction: i32,
    recipe: i32,
    plate: &str,
) -> Option<&'static str> {
    if let Some(own) = own_sound(content, tag, def, interaction, recipe) {
        return sound_kind(&own);
    }
    let object = if def >= 0 {
        content.object_list.get(def as usize)
    } else {
        None
    };
    let use_def = if interaction >= 0 {
        object.and_then(|o| o.interactions.get(interaction as usize))
    } else {
        None
    };
    if tag == "wash" {
        // Clearing away after a meal washes up at the sink without an interaction of its own; at a
        // dishwasher (no washing interaction) it's loaded without a sound.
        let Some(object) = object else {
            return Some("washUp");
        };
        let Some(u) = use_def else {
            return if object
                .interactions
                .iter()
                .any(|i| i.anim.as_deref() == Some("wash"))
            {
                Some("washUp")
            } else {
                None
            };
        };
        if u.id == "washUp" {
            return Some("washUp");
        }
        // Getting ready at a dressing table washes without a tap.
        return if u
            .tags
            .as_ref()
            .is_some_and(|t| t.iter().any(|x| x == "handwash"))
        {
            Some("tap")
        } else {
            None
        };
    }
    if tag == "eat" {
        return if eaten_with_fork(plate) {
            Some("cutlery")
        } else {
            None
        };
    }
    action_sound(tag)
}

/// The content's own sound key for an action (`sound_of`'s first choices, `none` included), if it names one: the
/// use's `sound`, the cooking step's, the object's for that animation.
fn own_sound(
    content: &Content,
    tag: &str,
    def: i32,
    interaction: i32,
    recipe: i32,
) -> Option<String> {
    let object = if def >= 0 {
        content.object_list.get(def as usize)
    } else {
        None
    };
    let use_def = if interaction >= 0 {
        object.and_then(|o| o.interactions.get(interaction as usize))
    } else {
        None
    };
    let step = if recipe > 0 {
        content.recipes.get(recipe as usize - 1).and_then(|r| {
            r.steps
                .iter()
                .find(|s| s.anim.as_deref() == Some(tag) && s.sound.is_some())
        })
    } else {
        None
    };
    let from_use = match use_def {
        Some(u) if u.recipe.as_deref().is_some_and(|r| !r.is_empty()) => None,
        _ => use_sounds(use_def, Some(tag)).sound,
    };
    from_use
        .or_else(|| step.and_then(|s| s.sound.clone()))
        .or_else(|| {
            object
                .and_then(|o| o.sounds.as_ref())
                .and_then(|m| m.get(tag).cloned())
        })
}

/// A knock at the door (the visitor's, `knock`, played again while they wait) unless the content names a sound of its
/// own for it: a doorbell rings.
pub fn knocks(content: &Content, tag: &str, def: i32, interaction: i32) -> bool {
    tag == "knock" && own_sound(content, tag, def, interaction, 0).is_none()
}

/// What curtains drawn or opened sound like: the object's `sounds.shut`, else `curtain` (blinds' slats; `none`, an
/// awning, is silent).
pub fn shut_sound_of(content: &Content, def: i32) -> Option<&'static str> {
    let key = usize::try_from(def)
        .ok()
        .and_then(|d| content.object_list.get(d))
        .and_then(|o| o.sounds.as_ref())
        .and_then(|m| m.get("shut").cloned());
    once_or_silent(key.as_deref().unwrap_or("curtain"))
}

/// A content sound key played once (`none`: silence); unknown keys are silent (and said once).
fn once_or_silent(key: &str) -> Option<&'static str> {
    if key == SILENT {
        return None;
    }
    once_kind(key).or_else(|| unknown_sound(key))
}

/// The sound played once as the use ends, done as animation `tag` (content `endSound`: a toilet's flush; a self-serve's own: `use_sounds`), if any.
pub fn end_sound_of(
    content: &Content,
    tag: &str,
    def: i32,
    interaction: i32,
) -> Option<&'static str> {
    let key = if def >= 0 && interaction >= 0 {
        content
            .object_list
            .get(def as usize)
            .and_then(|o| o.interactions.get(interaction as usize))
            .and_then(|u| use_sounds(Some(u), Some(tag)).end_sound)
    } else {
        None
    }?;
    once_or_silent(&key)
}

/// A content sound key as a world sound (`none`: silence); unknown keys are silent (and said once).
pub fn sound_kind(key: &str) -> Option<&'static str> {
    if key == SILENT {
        return None;
    }
    if let Some(k) = loop_def_key(key).or_else(|| once_kind(key)) {
        return Some(k);
    }
    unknown_sound(key)
}

fn loop_def_key(key: &str) -> Option<&'static str> {
    crate::audio_catalog::LOOPS
        .iter()
        .map(|(k, _)| *k)
        .find(|k| *k == key && loop_def(k).is_some())
}

pub fn once_kind(key: &str) -> Option<&'static str> {
    once_kinds().into_iter().find(|k| *k == key)
}

static UNKNOWN: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Says a name once (the console rule); the sound is silent.
fn unknown_sound(key: &str) -> Option<&'static str> {
    let mut seen = UNKNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if !seen.iter().any(|k| k == key) {
        eprintln!("content: no world sound \"{key}\"");
        seen.push(key.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::content_types_a::{InteractionDef, ObjectDef};
    use client_base::testing::merged_content;

    fn use_(id: &str, anim: &str, sound: Option<&str>) -> InteractionDef {
        InteractionDef {
            id: id.into(),
            anim: Some(anim.into()),
            sound: sound.map(String::from),
            ..Default::default()
        }
    }
    fn object(id: &str, uses: Vec<InteractionDef>) -> ObjectDef {
        ObjectDef {
            id: id.into(),
            interactions: uses,
            ..Default::default()
        }
    }

    /// Content with just the objects `sound_of` reads.
    fn content() -> Content {
        let mut c = Content::new(merged_content()).unwrap();
        let mut hushed = object("hushedTable", vec![use_("dine", "eat", None)]);
        hushed.sounds = Some(
            [("eat".to_string(), "none".to_string())]
                .into_iter()
                .collect(),
        );
        c.object_list = vec![
            object("diningChair", vec![use_("sit", "sit", None)]),
            object("quietTable", vec![use_("dine", "eat", Some("none"))]),
            hushed,
            object("computerDesk", vec![use_("code", "type", None)]),
            object("plant", vec![use_("water", "water", None)]),
            object("hedge", vec![use_("trim", "prune", None)]),
        ];
        c.recipes = vec![];
        c
    }
    fn def(c: &Content, id: &str) -> i32 {
        c.object_list.iter().position(|o| o.id == id).unwrap() as i32
    }

    #[test]
    fn a_plate_eaten_with_a_fork_sounds_of_cutlery_at_a_seat_or_with_no_use() {
        let c = content();
        let chair = def(&c, "diningChair");
        assert_eq!(
            sound_of(&c, "eat", chair, 0, 0, "mealPlate"),
            Some("cutlery")
        );
        assert_eq!(
            sound_of(&c, "eat", chair, -1, 0, "cakeSlice"),
            Some("cutlery")
        );
        assert_eq!(sound_of(&c, "eat", -1, -1, 0, "leftovers"), Some("cutlery"));
    }

    #[test]
    fn what_is_eaten_another_way_or_nothing_on_a_plate_is_silent() {
        let c = content();
        let chair = def(&c, "diningChair");
        for plate in [
            "sandwich",
            "iceCream",
            "iceCreamCone",
            "noodles",
            "apple",
            "",
        ] {
            assert_eq!(sound_of(&c, "eat", chair, 0, 0, plate), None);
        }
        assert_eq!(sound_of(&c, "eat", chair, 0, 0, ""), None);
    }

    #[test]
    fn a_uses_or_an_objects_none_wins_over_a_fork() {
        let c = content();
        assert_eq!(
            sound_of(&c, "eat", def(&c, "quietTable"), 0, 0, "mealPlate"),
            None
        );
        assert_eq!(
            sound_of(&c, "eat", def(&c, "hushedTable"), 0, 0, "mealPlate"),
            None
        );
    }

    #[test]
    fn a_plate_on_another_animation_is_ignored() {
        let c = content();
        let chair = def(&c, "diningChair");
        assert_eq!(sound_of(&c, "sit", chair, 0, 0, "mealPlate"), None);
        assert_eq!(sound_of(&c, "watch", chair, 0, 0, "mealPlate"), Some("tv"));
    }

    #[test]
    fn typing_watering_and_pruning_by_their_animations() {
        let c = content();
        assert_eq!(
            sound_of(&c, "type", def(&c, "computerDesk"), 0, 0, ""),
            Some("typing")
        );
        assert_eq!(
            sound_of(&c, "water", def(&c, "plant"), 0, 0, ""),
            Some("wateringCan")
        );
        assert_eq!(
            sound_of(&c, "prune", def(&c, "hedge"), 0, 0, ""),
            Some("shears")
        );
    }

    /// The shipped content: a doorbell rung chimes instead of knocking, the rowing machine rows, blinds and shutters
    /// clatter shut, an awning is silent and curtains sound as curtains.
    #[test]
    fn the_new_things_sound_by_their_content() {
        let c = Content::new(merged_content()).unwrap();
        let def = |id: &str| def(&c, id);
        assert!(!knocks(&c, "knock", def("doorbell"), 0));
        assert_eq!(
            sound_of(&c, "knock", def("doorbell"), 0, 0, ""),
            Some("doorbell")
        );
        assert!(knocks(&c, "knock", -1, -1));
        assert_eq!(
            sound_of(&c, "exercise", def("rowingMachine"), 0, 0, ""),
            Some("rower")
        );
        assert_eq!(
            sound_of(&c, "fetch", def("chestFreezer"), 0, 0, ""),
            Some("lidThud")
        );
        assert_eq!(shut_sound_of(&c, def("blinds")), Some("slats"));
        assert_eq!(shut_sound_of(&c, def("shutters")), Some("slats"));
        assert_eq!(shut_sound_of(&c, def("awning")), None);
        assert_eq!(shut_sound_of(&c, def("curtains")), Some("curtain"));
        assert_eq!(shut_sound_of(&c, -1), Some("curtain"));
    }
}
