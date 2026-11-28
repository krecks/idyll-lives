//! Model entries: overrides, paint, placement variation: a port of web/src/render/shared/modelEntry.ts (W0-071).
//!
//! Model entries as the manifests write them, read the same way whichever engine draws them: the
//! fields beyond the base schema (`ModelExtras`: `fit`, `materials`, `parts`, `motions`), when a
//! model's clips play (`Motions`), the parts the player paints (`painted`), the box drawn without a
//! file (`StandIn`), a player's resizing (`Resize`), and a placed plant's natural variation.

use crate::math::{compose, quat_axis_angle};
use client_base::assets_types::{ModelEntry, PartBone, PartTint, PrimitivePart, Vec3, paint_slots};
use client_base::content_index::Content;
use client_base::content_types_a::{Layer, ObjectDef};
use client_base::js::{self, Record};
use client_base::protocol_build::PartColors;
use serde::{Deserialize, Serialize};

// TODO(port): `ModelEntry` in client_base::assets_types (W0-016) has none of the `ModelExtras` fields
// (the TS reads them through a cast), so `ModelEntryX` below carries both, flattened, as one entry.

/// `NonNullable<PrimitivePart['tint']>`.
pub type TintSlot = PartTint;
/// `NonNullable<PrimitivePart['bone']>`.
pub type BoneName = PartBone;

/// `StandIn.layer`: an object's layer, or `item`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StandInLayer {
    /// `item`: food, a dish, something in a hand: a small block (`ITEM_STAND_IN`).
    Item,
    Layer(Layer),
}

/// What shapes a stand-in box: the thing's content layer and, on a top, its radius.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StandIn {
    /// `item`: food, a dish, something in a hand: a small block (`ITEM_STAND_IN`).
    pub layer: Option<StandInLayer>,
    /// Things on a top: the radius (m) of the disc they take (`Content.radius`).
    pub radius: f64,
}

/// The stand-in of an item on a top or in a hand: a block about 10 cm across.
pub const ITEM_STAND_IN: StandIn = StandIn {
    layer: Some(StandInLayer::Item),
    radius: 0.05,
};

/// The box a kind of thing is drawn as without its model's file (`BuildOptions.standIn`).
pub fn stand_in_of(content: &Content, def: Option<&ObjectDef>) -> StandIn {
    StandIn {
        layer: def.and_then(|d| d.layer).map(StandInLayer::Layer),
        radius: content.radius(def),
    }
}

/// A player's resizing: its own size (metres across and deep, before turning) and how much taller.
#[derive(Debug, Clone, PartialEq)]
pub struct Resize {
    pub size: [f64; 2],
    /// Centimetres taller (negative: shorter).
    pub tall: f64,
    /// Things hanging from the ceiling grow downwards.
    pub ceiling: Option<bool>,
}

/// Shapes beyond the base schema.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ExtraShapes {
    /// `lathe`: profile [radius, y] points in unit space (radius 0..0.5, y -0.5..0.5), revolved
    /// around the vertical axis and scaled by `size`. Walk the outer surface upwards and any inner
    /// surface downwards (the surface faces the right-hand side of the walk); bends sharper than
    /// 40 degrees get a hard edge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub profile: Option<Vec<[f64; 2]>>,
}

/// `ModelExtras.align`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Align {
    Centre,
    Back,
}

/// Mirror glass faces of `MaterialOverride.mirror`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MirrorSide {
    Front,
    Back,
}

/// Optional model entry fields beyond the base schema (read defensively; see `models.ts`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModelExtras {
    /// Exact size [width x, height y, depth z] in metres after `rotationY`; replaces `scale`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fit: Option<Vec3>,
    /// With `fit`: `back` puts the back (-Z) of the model on the footprint's back edge instead of centring it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<Align>,
    /// Restyles materials by glTF material name; `*` applies to every material not listed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub materials: Option<Record<MaterialOverride>>,
    /// Extra primitive parts drawn with the model (in the final, fitted space).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parts: Option<Vec<PrimitivePart>>,
    /// When the file's clips play (`objectMotion.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motions: Option<MotionsEntry>,
}

/// A manifest model entry with its `ModelExtras` (the TS's `ModelEntry & ModelExtras`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ModelEntryX {
    #[serde(flatten)]
    pub entry: ModelEntry,
    #[serde(flatten)]
    pub extras: ModelExtras,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MaterialOverride {
    /// Replace with a game finish (`material.finish.*`) coloured by `color` (default: the file's colour).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finish: Option<String>,
    /// sRGB hex: the finish colour, or (without `finish`) a multiplier on the file's base colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// With `finish`, a plain finish's own roughness and metalness (0..1) in place of the finish's; without, the file material's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roughness: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metallic: Option<f64>,
    /// Drop the meshes that use this material.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide: Option<bool>,
    /// Mirror glass, reflecting the room live (`mirrors.ts`) from its face towards the front (+z) or
    /// the back: a flat piece (the face is across its thinnest side) of the still body, square or
    /// round as it is drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror: Option<MirrorSide>,
    /// Glows in this colour (sRGB hex): a lamp's shade at night, as the lamps come on and out with its
    /// room's lights (`TemplateGlow`); a screen while a resident uses it, with `screen`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub glow: Option<String>,
    /// A screen: lit only while a resident uses the object (a TV, a monitor), not with the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub screen: Option<bool>,
}

/// A use's clip in a manifest's `motions.uses`: its name, or the name and its own `hold` (and `delay`, `every`, `slot`, `out`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum UseEntry {
    Name(String),
    Clip(UseClip),
}

/// A use's entry or a list of them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum UseEntries {
    One(UseEntry),
    Many(Vec<UseEntry>),
}

/// A model entry's `motions` as the manifest writes it: when its clips play (see `Motions`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct MotionsEntry {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    uses: Option<Record<UseEntries>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hold: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    loops: Option<Record<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    idle: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    night: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    growth: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ride: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    running: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    burn: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    clock: Option<ClockClips>,
}

/// When a model's clips play: while residents use the object, and while it's open.
#[derive(Debug, Clone, PartialEq)]
pub struct Motions {
    /// The clips a use plays, by the interaction's id or, failing that, its animation tag (`fetch`,
    /// `drink`), each with the seconds after the use starts that it plays back (a door that closes
    /// again; absent: when the use ends). The manifest gives a clip's name (with the model's `hold`),
    /// `{clip, hold}`, or a list of them (a shower's door shutting after 1 s while its water runs on).
    pub uses: Record<Vec<UseClip>>,
    /// The clip a use plays round and round while it lasts (a rocking chair, a washer's drum), by
    /// interaction id or animation tag: from rest to rest, finishing its round when the use ends.
    pub loops: Record<String>,
    /// The clip held open while the object is open (a wall bed folded down; the sim's `open`, set by `leaves`).
    pub open: Option<String>,
    /// The clip that goes round all the time, near the camera (a ceiling fan, a fountain's water; `ambientRange`).
    pub idle: Option<String>,
    /// The clip held open from dusk to dawn, while the lamps are lit (a coop's hatch shut), whoever is asleep; curtains' (content `overWindow`) while the sim has them drawn shut (sim-core `curtains.rs`).
    pub night: Option<String>,
    /// A crop's clip, held where its growth stage is (`GROWTH_TIMES`): ripe at rest, then picked,
    /// growing and just planted along it, so each stage plays on to the next.
    pub growth: Option<String>,
    /// The clip whose (first) part carries the residents sitting or lying on the object: a rocking chair's seat, a swing.
    pub ride: Option<String>,
    /// The clip that goes round while the object runs on its own, nobody at it (a washer's drum; content `runs`, the sim's `running`).
    pub running: Option<String>,
    /// The clip that goes round while a fire burns (content `light.fire`, at night while its lamp is on):
    /// the flames' lean and sway, from rest to rest (a fireplace's `burn`).
    pub burn: Option<String>,
    /// A clock's hands, set from the game's time (`ClockClips`).
    pub clock: Option<ClockClips>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UseClip {
    pub clip: String,
    /// Seconds after it starts that it plays back (absent: when the use ends).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hold: Option<f64>,
    /// Seconds after the use starts that it starts (a net swishing after the shot).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delay: Option<f64>,
    /// Plays again every so many seconds while the use lasts, from rest to rest each time (a net swishing after each shot).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub every: Option<f64>,
    /// Only for the resident in this slot (content `slots`, from 0: the one nearest its place, `slotOf`, as sim-core's `slot_position` has them; a bunk's 1 is the upper one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<f64>,
    /// Opens again for so many seconds when the use ends (a phone box's door letting the caller out).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub out: Option<f64>,
    /// Plays along with the use instead (the snapshot's `progress`): 1 from rest to its end over the use's minutes, -1
    /// from its end back to rest; the washing hung out piece by piece and taken in, a crop picked as the hands go (the
    /// sim's state changes when the use ends: content `gradual`, a crop's `picks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<i8>,
}

/// A clock's hands (`motions.clock`): each clip turns its hand once round from rest, the `hour` one
/// in twelve hours and the `minute` one in an hour, and the game holds each where the game's time
/// has it. `at`: the time the hands show at rest, in minutes past twelve (default 0: twelve o'clock).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ClockClips {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hour: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub minute: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

/// JavaScript truthiness of an optional string.
fn truthy(s: &Option<String>) -> bool {
    s.as_deref().is_some_and(|s| !s.is_empty())
}

/// Of a placed object's `colors`, those on parts its model lets the player paint; None for none.
pub fn paint_colors(entry: Option<&ModelEntry>, colors: Option<&PartColors>) -> Option<PartColors> {
    let colors = colors?;
    let shown: PartColors = paint_slots(entry)
        .into_iter()
        .filter_map(|slot| {
            // `colors[material] ?` is falsy for an empty string too.
            colors
                .get(&slot.material)
                .filter(|c| !c.is_empty())
                .map(|c| (slot.material, c.clone()))
        })
        .collect();
    if shown.is_empty() { None } else { Some(shown) }
}

/// `entry` with each part its `paint` names in its colour from `colors` (`#rrggbb` by material, a
/// placed object's colours), each keeping its finish (mapped by name or `*`); a material without a
/// finish has its file colour multiplied by it. The entry itself when nothing is painted.
pub fn painted(entry: Option<&ModelEntryX>, colors: Option<&PartColors>) -> Option<ModelEntryX> {
    let shown = paint_colors(entry.map(|e| &e.entry), colors);
    let (entry, shown) = match (entry, shown) {
        (Some(entry), Some(shown)) => (entry, shown),
        (entry, _) => return entry.cloned(),
    };
    let mut materials = entry.extras.materials.clone().unwrap_or_default();
    for (name, color) in shown.entries() {
        let base = materials
            .get(name)
            .cloned()
            .or_else(|| named_finish(name, None))
            .or_else(|| materials.get("*").cloned());
        let mut over = base.unwrap_or_default();
        over.color = Some(color.clone());
        materials.set(name, over);
    }
    let mut out = entry.clone();
    out.extras.materials = Some(materials);
    Some(out)
}

/// A model entry's `motions`, if it has any.
pub fn motions_of(entry: Option<&ModelEntryX>) -> Option<Motions> {
    let m = entry?.extras.motions.as_ref()?;
    let uses: Record<Vec<UseClip>> = m
        .uses
        .iter()
        .flat_map(|u| u.entries())
        .map(|(use_, value)| {
            let list = match value {
                UseEntries::One(u) => std::slice::from_ref(u),
                UseEntries::Many(list) => list.as_slice(),
            };
            let clips = list
                .iter()
                .map(|u| match u {
                    UseEntry::Name(clip) => UseClip {
                        clip: clip.clone(),
                        hold: m.hold,
                        ..UseClip::default()
                    },
                    UseEntry::Clip(u) => UseClip {
                        hold: u.hold.or(m.hold),
                        ..u.clone()
                    },
                })
                .collect();
            (use_.to_string(), clips)
        })
        .collect();
    let loops = m.loops.clone().unwrap_or_default();
    let clock = m
        .clock
        .as_ref()
        .filter(|c| truthy(&c.hour) || truthy(&c.minute))
        .cloned();
    if !uses.is_empty()
        || !loops.is_empty()
        || truthy(&m.open)
        || truthy(&m.idle)
        || truthy(&m.night)
        || truthy(&m.growth)
        || truthy(&m.running)
        || truthy(&m.burn)
        || clock.is_some()
    {
        Some(Motions {
            uses,
            loops,
            open: m.open.clone(),
            idle: m.idle.clone(),
            night: m.night.clone(),
            growth: m.growth.clone(),
            ride: m.ride.clone(),
            running: m.running.clone(),
            burn: m.burn.clone(),
            clock,
        })
    } else {
        None
    }
}

/// A material named for its finish, `stone@matte` (`tunic@fabric#body`): drawn with
/// `material.finish.matte` (unless the entry maps it), if `lib` has it (without one: whatever it names).
pub fn named_finish(name: &str, lib: Option<&dyn Fn(&str) -> bool>) -> Option<MaterialOverride> {
    // /.@([a-z]+)$/ on the name without its tint: a character, `@`, then lowercase letters to the end.
    let stripped = strip_tint(name);
    let chars: Vec<char> = stripped.chars().collect();
    let at = (1..chars.len()).find(|&i| {
        chars[i] == '@'
            && !matches!(chars[i - 1], '\n' | '\r' | '\u{2028}' | '\u{2029}')
            && i + 1 < chars.len()
            && chars[i + 1..].iter().all(|c| c.is_ascii_lowercase())
    })?;
    let finish = format!(
        "material.finish.{}",
        chars[at + 1..].iter().collect::<String>()
    );
    if lib.is_none_or(|has| has(&finish)) {
        Some(MaterialOverride {
            finish: Some(finish),
            ..MaterialOverride::default()
        })
    } else {
        None
    }
}

/// `TINT_IN_NAME` = `/#(body|skin|hair)(?=@|\||$)/`: a tint slot in a material's name: `tunic#body` is
/// tinted as a primitive part with `tint: 'body'` is. Gives the byte range of the first match and its slot.
fn find_tint(name: &str) -> Option<(usize, usize, TintSlot)> {
    for (i, _) in name.match_indices('#') {
        let rest = &name[i + 1..];
        for (word, slot) in [
            ("body", PartTint::Body),
            ("skin", PartTint::Skin),
            ("hair", PartTint::Hair),
        ] {
            if let Some(after) = rest.strip_prefix(word)
                && (after.is_empty() || after.starts_with('@') || after.starts_with('|'))
            {
                return Some((i, i + 1 + word.len(), slot));
            }
        }
    }
    None
}

/// `name.replace(TINT_IN_NAME, '')`.
fn strip_tint(name: &str) -> String {
    match find_tint(name) {
        Some((from, to, _)) => format!("{}{}", &name[..from], &name[to..]),
        None => name.to_string(),
    }
}

/// The tint slot a file's material carries in its name (`TINT_IN_NAME`), or None.
pub fn tint_in_name(name: Option<&str>) -> Option<TintSlot> {
    name.filter(|n| !n.is_empty())
        .and_then(find_tint)
        .map(|(_, _, slot)| slot)
}

/// A model entry's own placement of its file's model space: its `scale`, `rotationY` and `offset`;
/// with `fit`, only its turn (the fit is found from the geometry built, `fitInto`). The matrix
/// layout of `shared/math.ts` (`compose`).
pub fn entry_space(entry: &ModelEntryX, out: &mut [f64]) {
    let fit = entry.extras.fit.is_some();
    let s = if fit {
        1.0
    } else {
        entry.entry.scale.unwrap_or(1.0)
    };
    let [ox, oy, oz] = entry.entry.offset.unwrap_or([0.0, 0.0, 0.0]);
    let turn = quat_axis_angle(
        0.0,
        1.0,
        0.0,
        (entry.entry.rotation_y.unwrap_or(0.0) * std::f64::consts::PI) / 180.0,
    );
    if fit {
        compose(s, s, s, &turn, 0.0, 0.0, 0.0, out)
    } else {
        compose(s, s, s, &turn, ox, oy, oz, out)
    }
}

/// The natural variation of a placed plant (manifest `vary`): its own turn (radians) and size,
/// fixed by the tile it stands on so it looks the same after a reload. None when `vary` is 0.
pub fn placement_variation(vary: f64, x: f64, z: f64) -> Variation {
    if vary == 0.0 || vary.is_nan() {
        return Variation {
            turn: 0.0,
            size: 1.0,
        };
    }
    Variation {
        turn: hash3(x, z, 101.0) * std::f64::consts::PI * 2.0,
        size: 1.0 + (hash3(x, z, 102.0) * 2.0 - 1.0) * vary,
    }
}

/// `{ turn, size }` of `placement_variation`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Variation {
    pub turn: f64,
    pub size: f64,
}

/// A hash of three integers in [0, 1).
pub fn hash3(x: f64, y: f64, z: f64) -> f64 {
    let sum = js::imul(js::to_int32(x), 374761393 as i32)
        .wrapping_add(js::imul(js::to_int32(y), 668265263))
        .wrapping_add(js::imul(js::to_int32(z), 1440662683));
    let mut h = sum;
    h = js::imul(h ^ ((h as u32) >> 13) as i32, 1274126177);
    (((h ^ ((h as u32) >> 16) as i32) as u32) as f64) / 4294967296.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(json: &str) -> ModelEntryX {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn tint_in_name_reads_slots() {
        assert_eq!(tint_in_name(Some("tunic#body")), Some(PartTint::Body));
        assert_eq!(
            tint_in_name(Some("tunic#skin@fabric")),
            Some(PartTint::Skin)
        );
        assert_eq!(tint_in_name(Some("a#hair|b")), Some(PartTint::Hair));
        assert_eq!(tint_in_name(Some("tunic#bodyx")), None);
        assert_eq!(tint_in_name(Some("")), None);
        assert_eq!(tint_in_name(None), None);
    }

    #[test]
    fn named_finish_parses() {
        let f = |n: &str| named_finish(n, None).and_then(|m| m.finish);
        assert_eq!(f("stone@matte").as_deref(), Some("material.finish.matte"));
        assert_eq!(
            f("tunic@fabric#body").as_deref(),
            Some("material.finish.fabric")
        );
        assert_eq!(f("stone"), None);
        assert_eq!(f("@matte"), None);
        assert_eq!(f("stone@Matte"), None);
        let none = |_: &str| false;
        assert_eq!(named_finish("stone@matte", Some(&none)), None);
    }

    #[test]
    fn painted_and_paint_colors() {
        let e = entry(
            r#"{"url":"a.glb","paint":["body",{"material":"stone","label":"Top"}],"materials":{"*":{"finish":"material.finish.plain"},"stone@matte":{"roughness":0.5}}}"#,
        );
        let mut colors = PartColors::new();
        colors.set("body", "#112233".to_string());
        colors.set("other", "#000000".to_string());
        let shown = paint_colors(Some(&e.entry), Some(&colors)).unwrap();
        assert_eq!(shown.len(), 1);
        let p = painted(Some(&e), Some(&colors)).unwrap();
        let body = p.extras.materials.as_ref().unwrap().get("body").unwrap();
        assert_eq!(body.color.as_deref(), Some("#112233"));
        assert_eq!(body.finish.as_deref(), Some("material.finish.plain"));
        assert_eq!(painted(Some(&e), None), Some(e.clone()));
        assert_eq!(painted(None, Some(&colors)), None);
    }

    #[test]
    fn motions_read() {
        let e = entry(r#"{"motions":{"hold":2,"uses":{"a":"x","b":[{"clip":"y","hold":1},"z"]}}}"#);
        let m = motions_of(Some(&e)).unwrap();
        assert_eq!(
            m.uses.get("a").unwrap(),
            &vec![UseClip {
                clip: "x".into(),
                hold: Some(2.0),
                ..Default::default()
            }]
        );
        let b = m.uses.get("b").unwrap();
        assert_eq!((b[0].hold, b[1].hold), (Some(1.0), Some(2.0)));
        assert!(motions_of(Some(&entry(r#"{"motions":{"ride":"r"}}"#))).is_none());
        assert!(motions_of(Some(&entry("{}"))).is_none());
    }

    #[test]
    fn variation_and_hash() {
        assert_eq!(
            placement_variation(0.0, 3.0, 4.0),
            Variation {
                turn: 0.0,
                size: 1.0
            }
        );
        assert_eq!(hash3(0.0, 0.0, 0.0), 0.0);
        let v = placement_variation(0.1, 3.0, 4.0);
        assert!((0.9..=1.1).contains(&v.size) && (0.0..std::f64::consts::TAU).contains(&v.turn));
        assert_eq!(hash3(3.0, 4.0, 101.0), hash3(3.0, 4.0, 101.0));
    }

    #[test]
    fn stand_in_item() {
        assert_eq!(ITEM_STAND_IN.layer, Some(StandInLayer::Item));
        assert_eq!(ITEM_STAND_IN.radius, 0.05);
    }

    /// Bun goldens: `hash3`, `placementVariation` and `entrySpace` (into a Float64Array) on the cases below.
    const GOLDEN_HASH: [f64; 6] = [
        0.0,
        0.09576883935369551,
        0.2380948532372713,
        0.32428733562119305,
        0.5519812847487628,
        0.8333702450618148,
    ];
    const GOLDEN_VARY: [[f64; 2]; 4] = [
        [0.6017333643127818, 1.0215408538468183],
        [5.448024814981402, 1.0644873558776453],
        [0.0, 1.0],
        [6.057633373064758, 0.6937962071970105],
    ];
    const GOLDEN_SPACE: [[f64; 16]; 4] = [
        [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
        [
            1.1102230246251565e-16,
            0.0,
            -0.5,
            0.0,
            0.0,
            0.5,
            0.0,
            0.0,
            0.5,
            0.0,
            1.1102230246251565e-16,
            0.0,
            1.0,
            2.0,
            -3.0,
            1.0,
        ],
        [
            0.7933533402912352,
            0.0,
            0.6087614290087207,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            -0.6087614290087207,
            0.0,
            0.7933533402912352,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ],
        [
            -1.0,
            0.0,
            -1.2246467991473532e-16,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            1.2246467991473532e-16,
            0.0,
            -1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
        ],
    ];

    #[test]
    fn hashes_variations_and_spaces_as_the_ts() {
        let pts = [
            [0.0, 0.0, 0.0],
            [3.0, 4.0, 101.0],
            [-7.0, 12.0, 102.0],
            [1023.0, -511.0, 7.0],
            [2.7, -3.9, 101.0],
            [4294967297.0, 2147483648.0, -1.0],
        ];
        for (k, [x, y, z]) in pts.into_iter().enumerate() {
            assert_eq!(hash3(x, y, z), GOLDEN_HASH[k], "hash3 {x} {y} {z}");
        }
        for (k, [v, x, z]) in [
            [0.1, 3.0, 4.0],
            [0.25, -8.0, 15.0],
            [0.0, 5.0, 5.0],
            [0.4, 100.0, 200.0],
        ]
        .into_iter()
        .enumerate()
        {
            let have = placement_variation(v, x, z);
            assert_eq!([have.turn, have.size], GOLDEN_VARY[k]);
        }
        let entries = [
            r#"{"url":"a.glb"}"#,
            r#"{"url":"a.glb","scale":0.5,"rotationY":90,"offset":[1,2,-3]}"#,
            r#"{"url":"a.glb","scale":2,"rotationY":-37.5,"offset":[0.25,0,4],"fit":[1,1,1]}"#,
            r#"{"url":"a.glb","rotationY":180}"#,
        ];
        for (k, e) in entries.into_iter().enumerate() {
            let mut out = [0.0; 16];
            entry_space(&entry(e), &mut out);
            // (Through the platform's trig: to 1e-12, not to the bit.)
            for (i, w) in GOLDEN_SPACE[k].iter().enumerate() {
                assert!(
                    (out[i] - w).abs() < 1e-12,
                    "entry {k} value {i}: {} vs {w}",
                    out[i]
                );
            }
        }
    }
}
