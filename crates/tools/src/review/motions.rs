//! Motions and sounds: which animation a use plays and what it sounds like.

use super::*;

/// {model key: its entry's `motions`} of the manifests (web/public/assets/manifest.json and the packs it lists,
/// depth first, a later entry replacing an earlier one), for the entries that have one.
pub fn motions(paths: &Paths) -> Result<BTreeMap<String, Value>, String> {
    let mut out = BTreeMap::new();
    for (_, m) in checkglb::asset_manifests(paths)? {
        for (key, entry) in m
            .get("entries")
            .and_then(|e| e.entries())
            .unwrap_or_default()
        {
            if entry.get("type").and_then(|t| t.str()) == Some("model") {
                match entry.get("motions").filter(|m| m.entries().is_some()) {
                    Some(motions) => out.insert(key.clone(), motions.to_value()),
                    None => out.remove(key),
                };
            }
        }
    }
    Ok(out)
}

/// The animations the uses of `objects` name that the residents' runtime plays (`client-scene`'s `action`).
pub fn known_actions(objects: &[Object]) -> BTreeSet<String> {
    objects
        .iter()
        .flat_map(|o| &o.uses)
        .filter(|u| action(&u.anim, "", 1.7, "", false, false).is_some())
        .map(|u| u.anim.clone())
        .collect()
}

/// {action tag: loop}: `client-media`'s `ACTION_SOUNDS`.
pub fn action_sounds() -> BTreeMap<String, String> {
    ACTION_SOUNDS
        .iter()
        .map(|(tag, sound)| (tag.to_string(), sound.to_string()))
        .collect()
}

/// The residents' tables a use is weighed against (`client-scene`'s `characters::actions`, `Renderer::of`).
#[derive(Debug, Clone, Default)]
pub struct Renderer {
    /// The animations the uses name that the runtime plays (`known_actions`).
    pub actions: BTreeSet<String>,
    /// {tag: its own `sit`} of those animations, done in no manner.
    pub sits: BTreeMap<String, String>,
    /// {manner: its `sit`, if it has one} of `MANNERS` (content `how` names them).
    pub manners: BTreeMap<String, Option<String>>,
    /// The objects sat astride (`ride`): the hands on its grips, whatever the tag's `sit`.
    pub rides: BTreeSet<String>,
}

impl Renderer {
    /// The client's tables for `objects` (at a grown-up's height: no `sit` changes with it).
    pub fn of(objects: &[Object]) -> Renderer {
        let actions = known_actions(objects);
        Renderer {
            sits: actions
                .iter()
                .filter_map(|tag| Some((tag.clone(), action(tag, "", 1.7, "", true, false)?.sit?)))
                .collect(),
            actions,
            manners: MANNERS
                .iter()
                .map(|m| {
                    (
                        m.to_string(),
                        manner(m, 1.7).and_then(|m| m.sit).map(String::from),
                    )
                })
                .collect(),
            rides: objects
                .iter()
                .filter(|o| ride(&o.id).is_some())
                .map(|o| o.id.clone())
                .collect(),
        }
    }
}

/// What a use sounds like (`client-media`'s `world_sound_of`): its own `sound`, else the object's for its animation
/// (`sounds`), else by the animation (`sounds`: `ACTION_SOUNDS`), with washing by what is washed (written out
/// here, as there). A recipe's use sounds by its steps at this object (the rest are done elsewhere).
pub fn sound_of(sounds: &BTreeMap<String, String>, o: &Object, u: &Use) -> Option<String> {
    if let Some(steps) = &u.steps_here {
        let heard: BTreeSet<String> = steps
            .iter()
            .filter_map(|(anim, own)| match own {
                Some(own) => (own != "none").then(|| own.clone()),
                None => by_anim(sounds, o, anim, None),
            })
            .collect();
        return (!heard.is_empty()).then(|| heard.into_iter().collect::<Vec<_>>().join(", "));
    }
    by_anim(sounds, o, &u.anim, Some(u))
}

/// What `anim` sounds like at `o`, in its use `u` (None: a cooking step at it as a station).
fn by_anim(
    sounds: &BTreeMap<String, String>,
    o: &Object,
    anim: &str,
    u: Option<&Use>,
) -> Option<String> {
    if let Some(own) = u
        .and_then(|u| u.sound.as_ref())
        .or_else(|| o.sounds.get(anim))
    {
        return (own != "none").then(|| own.clone());
    }
    match (anim, u) {
        ("wash", None) => Some("washUp".into()),
        ("wash", Some(u)) if u.id == "washUp" => Some("washUp".into()),
        ("wash", Some(u)) => u.tags.iter().any(|t| t == "handwash").then(|| "tap".into()),
        (anim, _) => sounds.get(anim).cloned(),
    }
}

/// The Sound column's cell for a use: what it sounds like, what it plays as it ends, and what the object
/// sounds like by itself.
pub(super) fn sound_cell(sounds: &BTreeMap<String, String>, o: &Object, u: &Use) -> String {
    let mut cell = sound_of(sounds, o, u).unwrap_or_else(|| "—".into());
    if let Some(end) = &u.end_sound {
        let _ = write!(cell, ", then {end}");
    }
    if let Some(ambient) = &o.ambient {
        let _ = write!(cell, " (+ {ambient} by itself)");
    }
    cell
}
