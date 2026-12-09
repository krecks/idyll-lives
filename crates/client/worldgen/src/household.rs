//! Households (code): a port of web/src/game/household.ts. Random residents and households drawn from a stream (the
//! creator's dice, or a lot's own: `people.rs`), looks made from a seed (`look_from_seed`), a look at a life stage,
//! who sleeps where (`residents_of`), what blocks moving in, and a household's spawns and bonds in the town file.
//! The creator's voice dice (`draftVoice`, `randomVoice`: `Math.random` only) wait for the creator's port (G-13).
//!
//! Garments a random outfit draws from (`outfit.ts` `pickOutfit`) live here too: client-scene re-exports them.

use client_base::assets_registry::AssetRegistry;
use client_base::assets_types::{AssetEntry, AssetType};
use client_base::content_index::Content;
use client_base::content_types_b::LifeStageDef;
use client_base::household_types::{
    Appearance, Bond, FACE_CHANNELS, HairStyle, HouseholdDraft, SimDraft, SimSpawn,
};
use client_base::js::{self, Record};
use client_base::noise::mulberry32;

use crate::housegen_types::Residents;
use crate::wealth::job_for;

/// A stream of numbers 0..1 (`() => number`).
pub type Rand<'a> = dyn FnMut() -> f64 + 'a;

// ---- garments (`render/shared/characters/outfit.ts`) ----

pub const TROUSERS: [&str; 8] = [
    "#33415C", "#2B2D33", "#4A5568", "#B9A27E", "#6B5A48", "#3E4A3A", "#E8E2D6", "#5C3B3B",
];
pub const SKIRTS: [&str; 6] = [
    "#2B2D33", "#5C3B3B", "#33415C", "#7A6A8E", "#B9A27E", "#3E4A3A",
];
pub const TOPS_FEMALE: [&str; 8] = [
    "top.tee",
    "top.tee",
    "top.tank",
    "top.blouse",
    "top.blouse",
    "top.long",
    "top.shirt",
    "top.jacket",
];
pub const TOPS_MALE: [&str; 9] = [
    "top.tee",
    "top.tee",
    "top.vneck",
    "top.polo",
    "top.long",
    "top.long",
    "top.shirt",
    "top.jacket",
    "top.suit",
];
pub const BOTTOMS_FEMALE: [&str; 6] = [
    "bottom.trousers",
    "bottom.trousers",
    "bottom.capri",
    "bottom.skirt",
    "bottom.skirt",
    "bottom.shorts",
];
pub const BOTTOMS_MALE: [&str; 5] = [
    "bottom.trousers",
    "bottom.trousers",
    "bottom.trousers",
    "bottom.shorts",
    "bottom.suit",
];
pub const SHOE_PARTS: [&str; 5] = [
    "shoes.sneakers",
    "shoes.sneakers",
    "shoes.trainers",
    "shoes.boots",
    "shoes.dress",
];
/// Shoes that go with formal clothes.
pub const FORMAL: [&str; 3] = ["top.suit", "bottom.suit", "bottom.skirt"];

/// The tops a body of `gender` has, most common first (`GARMENTS.TOPS`, a male's for any other).
pub fn garment_tops(gender: &str) -> &'static [&'static str] {
    if gender == "female" {
        &TOPS_FEMALE
    } else {
        &TOPS_MALE
    }
}
/// The bottoms a body of `gender` has (`GARMENTS.BOTTOMS`).
pub fn garment_bottoms(gender: &str) -> &'static [&'static str] {
    if gender == "female" {
        &BOTTOMS_FEMALE
    } else {
        &BOTTOMS_MALE
    }
}
/// The shoes (`GARMENTS.SHOES`).
pub fn garment_shoes() -> &'static [&'static str] {
    &SHOE_PARTS
}

fn pick_at<T: Copy>(list: &[T], r: f64) -> T {
    list[((r * list.len() as f64).floor() as usize) % list.len()]
}

/// The garments of a random outfit for a new Sim (the creator colour stays the top's colour).
#[derive(Clone, Debug, PartialEq)]
pub struct PickedOutfit {
    pub top: String,
    pub bottom: String,
    pub shoes: String,
    pub bottom_color: String,
}

/// A random outfit for a new Sim (`pickOutfit`).
pub fn pick_outfit(gender: &str, rand: &mut Rand) -> PickedOutfit {
    let bottom = pick_at(garment_bottoms(gender), rand());
    let top = pick_at(garment_tops(gender), rand());
    let shoes = pick_shoes(top, bottom, rand());
    let bottom_color = pick_at(
        if bottom == "bottom.skirt" {
            &SKIRTS[..]
        } else {
            &TROUSERS[..]
        },
        rand(),
    );
    PickedOutfit {
        top: top.to_string(),
        bottom: bottom.to_string(),
        shoes: shoes.to_string(),
        bottom_color: bottom_color.to_string(),
    }
}

/// Shoes for a top and a bottom (`pickShoes`).
pub fn pick_shoes(top: &str, bottom: &str, r: f64) -> &'static str {
    if FORMAL.contains(&top) || FORMAL.contains(&bottom) {
        if r < 0.6 {
            "shoes.dress"
        } else {
            "shoes.boots"
        }
    } else {
        pick_at(&SHOE_PARTS, r)
    }
}

// ---- looks ----

/// The palettes a look is drawn from (`palette(assets, key)`: a missing one is `#CCCCCC` alone).
#[derive(Clone, Debug, PartialEq)]
pub struct Palettes {
    pub skin: Vec<String>,
    pub hair: Vec<String>,
    pub eyes: Vec<String>,
    pub outfit: Vec<String>,
}

impl Palettes {
    /// The palettes of `assets` (`palette.skin`, `palette.hair`, `palette.eyes`, `palette.outfit`).
    pub fn of(assets: &AssetRegistry) -> Palettes {
        let one = |key: &str| match assets.get(key, AssetType::Palette) {
            Some(AssetEntry::Palette(p)) => p.colors.clone(),
            _ => vec!["#CCCCCC".to_string()],
        };
        Palettes {
            skin: one("palette.skin"),
            hair: one("palette.hair"),
            eyes: one("palette.eyes"),
            outfit: one("palette.outfit"),
        }
    }
}

/// The spread of `random_face` (its sum of three is +-1.5, 0.5 standard deviations wide).
const FACE_SPREAD: f64 = 0.72;
/// How far a child's face is from the blend of its parents' (`look_from_seed`), of `FACE_SPREAD`.
const FACE_OWN: f64 = 0.5;
/// The seed stream of faces: their own, so looks made from a seed before faces existed stay as they were.
const FACE_SEED: i32 = 0x2f6b3a95;

fn face_value(v: f64) -> f64 {
    js::round(v.clamp(-1.0, 1.0) * 100.0) / 100.0
}

/// A face drawn from `rand`: each channel about the shared face's (`randomFace`).
pub fn random_face(rand: &mut Rand) -> Record<f64> {
    let mut face = Record::new();
    for c in FACE_CHANNELS {
        face.set(
            c.name(),
            face_value((rand() + rand() + rand() - 1.5) * FACE_SPREAD),
        );
    }
    face
}

/// A seed from a text (FNV-1a over its UTF-16 code units' first, as `[...text]` and `charCodeAt(0)` read it).
fn text_seed(text: &str) -> u32 {
    text.chars().fold(0x811c9dc5u32, |h, c| {
        let mut unit = [0u16; 2];
        (h ^ u32::from(c.encode_utf16(&mut unit)[0])).wrapping_mul(0x01000193)
    })
}

/// `hex` mixed `amount` of the way towards silver.
pub fn greyed(hex: &str, amount: f64) -> String {
    let n = js::parse_int(&hex.replace('#', ""), 16);
    if !n.is_finite() || amount <= 0.0 {
        return hex.to_string();
    }
    let n = n as i64;
    let mix = |c: i64| js::round(c as f64 + (0xc4 as f64 - c as f64) * amount.min(1.0)) as i64;
    let (r, g, b) = (mix((n >> 16) & 255), mix((n >> 8) & 255), mix(n & 255));
    format!(
        "#{:0>6}",
        js::to_radix(((r << 16) | (g << 8) | b) as u64, 16)
    )
}

/// Whether a hair colour is silver or grey (light and without colour).
pub fn is_grey_hair(hex: &str) -> bool {
    let n = js::parse_int(&hex.replace('#', ""), 16);
    if !n.is_finite() {
        return false;
    }
    let n = n as i64;
    let (r, g, b) = ((n >> 16) & 255, (n >> 8) & 255, n & 255);
    r.max(g).max(b) - r.min(g).min(b) < 24 && (r + g + b) as f64 / 3.0 > 120.0
}

fn weighted<T: Clone>(options: &[(T, f64)], rand: &mut Rand) -> T {
    let mut roll = rand() * options.iter().fold(0.0, |s, (_, w)| s + w);
    for (value, w) in options {
        roll -= w;
        if roll < 0.0 {
            return value.clone();
        }
    }
    options[options.len() - 1].0.clone()
}

fn pick<'a, T>(list: &'a [T], rand: &mut Rand) -> &'a T {
    &list[(rand() * list.len() as f64).floor() as usize]
}

/// A shuffled copy (Fisher-Yates), its order drawn from `rand`.
fn shuffled<T: Clone>(list: &[T], rand: &mut Rand) -> Vec<T> {
    let mut out = list.to_vec();
    for i in (1..out.len()).rev() {
        let j = (rand() * (i + 1) as f64).floor() as usize;
        out.swap(i, j);
    }
    out
}

/// `n.toString(36)` of a number 0 <= n < 1 as V8 and JavaScriptCore write it (`DoubleToRadixCString`): digits until
/// the double's precision runs out, the last rounded half to even.
fn fraction_radix36(value: f64) -> String {
    const RADIX: f64 = 36.0;
    let mut integer = value.floor();
    let mut fraction = value - integer;
    let next = |v: f64| f64::from_bits(v.to_bits() + 1);
    let mut delta = (0.5 * (next(value) - value)).max(next(0.0));
    let mut digits: Vec<u32> = Vec::new();
    if fraction >= delta {
        loop {
            fraction *= RADIX;
            delta *= RADIX;
            let digit = fraction as u32;
            digits.push(digit);
            fraction -= f64::from(digit);
            if (fraction > 0.5 || (fraction == 0.5 && digit & 1 == 1)) && fraction + delta > 1.0 {
                // Round up, carrying back over the digits written.
                loop {
                    match digits.pop() {
                        None => {
                            integer += 1.0;
                            break;
                        }
                        Some(d) if d + 1 < 36 => {
                            digits.push(d + 1);
                            break;
                        }
                        Some(_) => {}
                    }
                }
                break;
            }
            if fraction < delta {
                break;
            }
        }
    }
    let mut out = js::to_radix(integer as u64, 36);
    if !digits.is_empty() {
        out.push('.');
        out.extend(digits.iter().map(|&d| char::from_digit(d, 36).unwrap()));
    }
    out
}

/// A member's id, eight letters and digits drawn from `rand` (`rand().toString(36).slice(2, 10).padEnd(8, '0')`).
fn uid(rand: &mut Rand) -> String {
    let text = fraction_radix36(rand());
    let mut id: String = text.chars().skip(2).take(8).collect();
    while id.len() < 8 {
        id.push('0');
    }
    id
}

/// Attraction for a random Sim: varied, with "the other gender" most common.
fn random_attraction(content: &Content, gender: &str, rand: &mut Rand) -> Vec<String> {
    let ids: Vec<String> = content.genders.iter().map(|g| g.id.clone()).collect();
    let others: Vec<String> = ids.iter().filter(|g| *g != gender).cloned().collect();
    weighted(
        &[
            (others, 70.0),
            (ids, 15.0),
            (vec![gender.to_string()], 15.0),
        ],
        rand,
    )
}

fn random_hair(gender: &str, rand: &mut Rand) -> HairStyle {
    use HairStyle::*;
    if gender == "female" {
        weighted(
            &[
                (Long, 24.0),
                (Ponytail, 14.0),
                (Bob, 16.0),
                (Braid, 8.0),
                (Bun, 10.0),
                (Afro, 6.0),
                (SideSwept, 6.0),
                (Tousled, 5.0),
                (Layered, 5.0),
            ],
            rand,
        )
    } else {
        weighted(
            &[
                (Short, 20.0),
                (Crop, 20.0),
                (Layered, 14.0),
                (Tousled, 12.0),
                (SideSwept, 10.0),
                (Afro, 6.0),
                (Long, 4.0),
                (None, 14.0),
            ],
            rand,
        )
    }
}

/// A first name that suits `gender`, avoiding `taken` names while there are others.
pub fn random_first_name(
    content: &Content,
    gender: &str,
    taken: &[String],
    rand: &mut Rand,
) -> String {
    let names = content.first_names(gender);
    let free: Vec<&String> = names.iter().filter(|n| !taken.contains(n)).collect();
    if free.is_empty() {
        pick(names, rand).clone()
    } else {
        pick(&free, rand).to_string()
    }
}

/// After a gender change: a first name picked for the old gender (not one typed in) becomes one for the new gender,
/// and garments the new body doesn't have become their closest match (`regender`; its first name from `rand`).
pub fn regender(
    content: &Content,
    sim: &mut SimDraft,
    from: &str,
    taken: &[String],
    rand: &mut Rand,
) {
    let to = sim.gender.clone();
    let fits = content.first_names(&to);
    if content.first_names(from).contains(&sim.name) && !fits.contains(&sim.name) {
        sim.name = random_first_name(content, &to, taken, rand);
    }
    let look = &mut sim.appearance;
    let (tops, bottoms) = (garment_tops(&to), garment_bottoms(&to));
    let similar = |g: &str| match g {
        "top.tank" => "top.vneck",
        "top.blouse" => "top.polo",
        "top.vneck" => "top.tank",
        "top.polo" => "top.blouse",
        "top.suit" => "top.jacket",
        "bottom.skirt" | "bottom.capri" | "bottom.suit" => "bottom.trousers",
        _ => "",
    };
    let swap = |g: &mut Option<String>, list: &[&str]| {
        if let Some(cur) = g.as_deref()
            && !list.contains(&cur)
        {
            let s = similar(cur);
            *g = Some(if list.contains(&s) { s } else { list[0] }.to_string());
        }
    };
    swap(&mut look.top, tops);
    swap(&mut look.bottom, bottoms);
    if look.beard == Some(true) && to != "male" {
        look.beard = Some(false);
    }
    // A chosen voice of the other sex goes back to the resident's own.
    if let Some(voice) = look.voice.as_mut()
        && let Some(p) = client_base::voices::chosen_preset(Some(voice))
        && (to == "male" || to == "female")
        && client_base::voices::preset_by_name(Some(p)).is_some_and(|p| p.sex != to)
    {
        voice.preset = None;
    }
}

/// Drafts made before garments could be chosen get a random outfit (kept from then on).
pub fn ensure_outfit(sim: &mut SimDraft, rand: &mut Rand) {
    if sim.appearance.top.is_none() {
        let o = pick_outfit(&sim.gender, rand);
        let a = &mut sim.appearance;
        (a.top, a.bottom, a.shoes, a.bottom_color) = (
            Some(o.top),
            Some(o.bottom),
            Some(o.shoes),
            Some(o.bottom_color),
        );
    }
}

/// Drafts made before faces could be shaped get a random one (kept from then on).
pub fn ensure_face(sim: &mut SimDraft, rand: &mut Rand) {
    if sim.appearance.face.is_none() {
        sim.appearance.face = Some(random_face(rand));
    }
}

/// A random resident, every roll from `rand` (the creator's dice, or a lot's own stream for a neighbour).
pub fn random_sim(
    content: &Content,
    palettes: &Palettes,
    taken: &[String],
    rand: &mut Rand,
) -> SimDraft {
    let gender = if content.genders.is_empty() {
        String::new()
    } else {
        pick(&content.genders, rand).id.clone()
    };
    let rules = &content.rules;
    let target = rules.min_traits + (rand() * (rules.max_traits - rules.min_traits + 1.0)).floor();
    let mut traits: Vec<String> = Vec::new();
    for t in shuffled(&content.traits, rand) {
        if traits.len() as f64 >= target {
            break;
        }
        if content.trait_blocker(&traits, &t.id).is_none() {
            traits.push(t.id.clone());
        }
    }
    let mut perks: Vec<String> = Vec::new();
    for p in shuffled(&content.perks, rand) {
        let mut with = perks.clone();
        with.push(p.id.clone());
        if content.perk_cost(&with) <= rules.perk_points && rand() < 0.6 {
            perks.push(p.id.clone());
        }
    }
    let appearance = random_look(palettes, &gender, rand, None, None);
    let uid = uid(rand);
    let name = random_first_name(content, &gender, taken, rand);
    let attracted_to = random_attraction(content, &gender, rand);
    let age = random_age(content, None, rand);
    SimDraft {
        uid,
        name,
        gender,
        attracted_to,
        appearance,
        traits,
        perks,
        age,
        job: None,
    }
}

/// A random look for `gender` (`randomLook`): its build from `build_rand` (else `rand`), its face from `face_rand`
/// (else a stream seeded by the rest of the look).
pub fn random_look(
    palettes: &Palettes,
    gender: &str,
    rand: &mut Rand,
    build_rand: Option<&mut Rand>,
    face_rand: Option<&mut Rand>,
) -> Appearance {
    let body = pick(&palettes.outfit, rand).clone();
    let skin = pick(&palettes.skin, rand).clone();
    let hair = pick(&palettes.hair, rand).clone();
    let hair_style = random_hair(gender, rand);
    let eyes = pick(&palettes.eyes, rand).clone();
    let height = js::round((0.94 + rand() * 0.12) * 100.0) / 100.0;
    let beard = gender == "male" && rand() < 0.2;
    let outfit = pick_outfit(gender, rand);
    let b = match build_rand {
        Some(r) => r(),
        None => rand(),
    };
    let build = js::round((0.92 + b * 0.16) * 100.0) / 100.0;
    let mut appearance = Appearance {
        body,
        skin,
        hair,
        hair_style,
        eyes: Some(eyes),
        height,
        build: Some(build),
        beard: Some(beard),
        top: Some(outfit.top),
        bottom: Some(outfit.bottom),
        shoes: Some(outfit.shoes),
        bottom_color: Some(outfit.bottom_color),
        shoes_color: None,
        model: None,
        hair_base: None,
        stage: None,
        stage_scale: None,
        stage_head: None,
        stage_stoop: None,
        voice: None,
        face: None,
    };
    appearance.face = Some(match face_rand {
        Some(r) => random_face(r),
        None => {
            let seed = text_seed(&format!("{gender}{}", look_text(&appearance))) as i32 ^ FACE_SEED;
            let mut r = mulberry32(f64::from(seed));
            random_face(&mut || r.next())
        }
    });
    appearance
}

/// `JSON.stringify` of a look as `randomLook` has built it before its face: its keys in the order it set them.
fn look_text(a: &Appearance) -> String {
    let s = |v: &str| serde_json::to_string(v).unwrap();
    let o = |v: &Option<String>| s(v.as_deref().unwrap_or_default());
    format!(
        r#"{{"body":{},"skin":{},"hair":{},"hairStyle":{},"eyes":{},"height":{},"beard":{},"top":{},"bottom":{},"shoes":{},"bottomColor":{},"build":{}}}"#,
        s(&a.body),
        s(&a.skin),
        s(&a.hair),
        js::stringify(&a.hair_style),
        o(&a.eyes),
        js::number_to_string(a.height),
        a.beard.unwrap_or(false),
        o(&a.top),
        o(&a.bottom),
        o(&a.shoes),
        o(&a.bottom_color),
        js::number_to_string(a.build.unwrap_or(1.0)),
    )
}

/// The look of a resident the simulation made up (a newcomer, a baby): `seed` expanded, always the same. A child of
/// `parents` takes skin from one and hair colour from the other, and its face is between theirs.
pub fn look_from_seed(
    palettes: &Palettes,
    gender: &str,
    seed: f64,
    parents: &[&Appearance],
) -> Appearance {
    let seed = js::to_int32(seed);
    let mut rand = mulberry32(f64::from(seed));
    let mut face_rand = mulberry32(f64::from(seed ^ FACE_SEED));
    let mut build_rand = mulberry32(f64::from(seed ^ 0x5bd1e995));
    let mut r = || rand.next();
    let mut f = || face_rand.next();
    let mut b = || build_rand.next();
    let mut look = random_look(palettes, gender, &mut r, Some(&mut b), Some(&mut f));
    if !parents.is_empty() {
        let own = look.face.take().unwrap_or_default();
        let mut face = Record::new();
        let (first, last) = (parents[0], parents[parents.len() - 1]);
        for c in FACE_CHANNELS {
            let at = |p: &Appearance| {
                p.face
                    .as_ref()
                    .and_then(|f| f.get(c.name()).copied())
                    .unwrap_or(0.0)
            };
            let (a, b) = (at(first), at(last));
            let own = own.get(c.name()).copied().unwrap_or(0.0);
            face.set(c.name(), face_value(a + (b - a) * f() + own * FACE_OWN));
        }
        look.face = Some(face);
        let k = (r() * parents.len() as f64).floor() as usize;
        let (skin_from, hair_from) = (parents[k], parents[(k + 1) % parents.len()]);
        look.skin = skin_from.skin.clone();
        // The parent's own colour (before age greyed it); a grey one isn't passed on.
        let inherited = hair_from.hair_base.as_ref().unwrap_or(&hair_from.hair);
        if !is_grey_hair(inherited) {
            look.hair = inherited.clone();
        }
    }
    look
}

/// A random age: mostly adults, some young adults, a few elders (or within `stage`).
pub fn random_age(content: &Content, stage: Option<&str>, rand: &mut Rand) -> f64 {
    let stages = content.adult_stages();
    let id = |k: usize| stages.get(k).map(|s| s.id.clone());
    let id = match stage {
        Some(s) => Some(s.to_string()),
        None => (if rand() < 0.35 {
            id(0)
        } else if rand() < 0.8 {
            id(1)
        } else {
            id(2)
        })
        .or_else(|| id(0)),
    };
    let (lo, hi) = id.map_or((25.0, 50.0), |id| content.stage_ages(&id));
    lo + (rand() * (hi - lo + 1.0)).floor()
}

/// A random household of `size` (one to three if not given): often a couple (with a child at home) or two siblings;
/// most grown-ups with a job. `older`: its first grown-up past the young-adult years (for a dear home). Every roll from
/// `rand`; the family name drawn from all of them and moved on past those `avoid_names` has.
pub fn random_household(
    content: &Content,
    palettes: &Palettes,
    size: Option<usize>,
    avoid_names: &[String],
    older: bool,
    rand: &mut Rand,
) -> HouseholdDraft {
    let count = size.unwrap_or_else(|| 1 + (rand() * 3.0).floor() as usize);
    let mut members: Vec<SimDraft> = Vec::new();
    for _ in 0..count {
        let taken: Vec<String> = members.iter().map(|m| m.name.clone()).collect();
        members.push(random_sim(content, palettes, &taken, rand));
    }
    let adults = content.adult_stages();
    if older
        && !members.is_empty()
        && let Some(settled) = adults.get(1)
    {
        let elder = adults.get(2).unwrap_or(settled);
        let stage = if rand() < 0.8 { settled } else { elder };
        members[0].age = random_age(content, Some(&stage.id), rand);
    }
    let mut bonds: Vec<Bond> = Vec::new();
    let adult = adults.first().map_or(18.0, |s| s.from);
    // Children start out of the crib (babies come into a home with a crib).
    let youngest = content
        .life_stages
        .iter()
        .find(|s| !s.baby.unwrap_or(false))
        .map_or(adult, |s| s.from);
    let bond = |a: &SimDraft, b: &SimDraft, preset: &str| Bond {
        a: a.uid.clone(),
        b: b.uid.clone(),
        preset: preset.to_string(),
    };
    if members.len() >= 2 {
        let couple = members[0].attracted_to.contains(&members[1].gender)
            && members[1].attracted_to.contains(&members[0].gender)
            && rand() < 0.6;
        if couple {
            bonds.push(bond(&members[0], &members[1], "partners"));
            // Partners are close in age.
            members[1].age = adult.max(members[0].age + (rand() * 9.0).floor() - 4.0);
            // Often with a child at home: little, a teenager, or grown up.
            let parent = members[0].age.min(members[1].age);
            if members.len() >= 3 && parent - 20.0 >= youngest && rand() < 0.7 {
                members[2].age = youngest.max(parent - 20.0 - (rand() * 25.0).floor());
                bonds.push(bond(&members[2], &members[0], "parent"));
                bonds.push(bond(&members[2], &members[1], "parent"));
            }
        } else if rand() < 0.3 {
            // Or two siblings.
            members[1].age = adult.max(members[0].age + (rand() * 13.0).floor() - 6.0);
            bonds.push(bond(&members[0], &members[1], "siblings"));
        }
    }
    // Most grown-ups work (or have retired from work).
    for m in &mut members {
        if content.is_adult(m.age) && rand() < 0.75 {
            m.job = job_for(content, m.age, rand);
        }
    }
    let last = &content.names.last;
    let mut at = (rand() * last.len() as f64).floor() as usize;
    let mut step = 0;
    while step < last.len() && avoid_names.contains(&last[at]) {
        at = (at + 1) % last.len();
        step += 1;
    }
    HouseholdDraft {
        name: last[at].clone(),
        members,
        bonds,
    }
}

/// Who lives in a household, as a house is furnished for them: couples (partners, both grown-ups), grown-ups on their
/// own, children (with their life stages) and babies.
pub fn residents_of(content: &Content, h: &HouseholdDraft) -> Residents {
    let mut paired: Vec<&str> = Vec::new();
    let mut couples = 0.0;
    for b in &h.bonds {
        if b.preset != "partners"
            || paired.contains(&b.a.as_str())
            || paired.contains(&b.b.as_str())
        {
            continue;
        }
        let both = [&b.a, &b.b].map(|u| h.members.iter().find(|m| &m.uid == u));
        if !both
            .iter()
            .all(|m| m.is_some_and(|m| content.is_adult(m.age)))
        {
            continue;
        }
        paired.extend([b.a.as_str(), b.b.as_str()]);
        couples += 1.0;
    }
    let mut r = Residents {
        couples,
        adults: 0.0,
        children: 0.0,
        babies: 0.0,
        stages: Some(vec![]),
    };
    for m in &h.members {
        if paired.contains(&m.uid.as_str()) {
            continue;
        }
        let stage = content.stage_of(m.age);
        if content.is_adult(m.age) {
            r.adults += 1.0;
        } else if stage.is_some_and(|s| s.baby.unwrap_or(false)) {
            r.babies += 1.0;
        } else {
            r.children += 1.0;
            if let Some(s) = stage {
                r.stages.as_mut().unwrap().push(s.id.clone());
            }
        }
    }
    r
}

/// Residents who need a bed place: all but babies.
pub fn sleepers_of(r: &Residents) -> f64 {
    r.couples * 2.0 + r.adults + r.children
}

/// Bedrooms a household needs (`residents_of`): one per couple and adult, one for every two children.
pub fn bedrooms_needed(r: &Residents) -> f64 {
    r.couples + r.adults + (r.children / 2.0).ceil()
}

/// The bond between two members, either way round.
pub fn bond_between<'a>(h: &'a HouseholdDraft, a: &str, b: &str) -> Option<&'a Bond> {
    h.bonds
        .iter()
        .find(|x| (x.a == a && x.b == b) || (x.a == b && x.b == a))
}

/// Sets the bond between two members; partners are exclusive (`default_preset`: no bond kept for it).
pub fn set_bond(h: &mut HouseholdDraft, a: &str, b: &str, preset: &str, default_preset: &str) {
    h.bonds
        .retain(|x| !((x.a == a && x.b == b) || (x.a == b && x.b == a)));
    if preset == "partners" {
        h.bonds.retain(|x| {
            !(x.preset == "partners" && [&x.a, &x.b].iter().any(|u| *u == a || *u == b))
        });
    }
    if preset != default_preset {
        h.bonds.push(Bond {
            a: a.to_string(),
            b: b.to_string(),
            preset: preset.to_string(),
        });
    }
}

/// Spawns for a household standing at `spawns` (cycled if there are more members).
pub fn household_spawns(h: &HouseholdDraft, household: f64, spawns: &[[f64; 2]]) -> Vec<SimSpawn> {
    h.members
        .iter()
        .enumerate()
        .map(|(i, m)| {
            let [x, z] = spawns[i % spawns.len()];
            SimSpawn {
                name: m.name.trim().to_string(),
                gender: m.gender.clone(),
                attracted_to: m.attracted_to.clone(),
                household,
                appearance: m.appearance.clone(),
                traits: m.traits.clone(),
                perks: m.perks.clone(),
                age: Some(m.age),
                x,
                z,
            }
        })
        .collect()
}

/// A pair of residents of the town file and their bond (`a`, `b`: Sim indices).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SimBond {
    pub a: f64,
    pub b: f64,
    pub preset: String,
}

/// Bonds as Sim-index pairs, given the index of the household's first member.
pub fn household_bonds(h: &HouseholdDraft, first_index: f64) -> Vec<SimBond> {
    let index = |u: &str| {
        first_index
            + h.members
                .iter()
                .position(|m| m.uid == u)
                .map_or(-1.0, |i| i as f64)
    };
    let has = |u: &str| h.members.iter().any(|m| m.uid == u);
    h.bonds
        .iter()
        .filter(|b| has(&b.a) && has(&b.b))
        .map(|b| SimBond {
            a: index(&b.a),
            b: index(&b.b),
            preset: b.preset.clone(),
        })
        .collect()
}

/// A draft's look at `age`: the body and head size and stoop of that life stage.
pub fn look_at_age(
    content: &Content,
    palettes: &Palettes,
    appearance: &Appearance,
    age: f64,
) -> Appearance {
    look_at_stage(appearance, content.stage_of(age), &palettes.hair)
}

/// A look as the game shows it at a life stage: `look_of_stage`, and age greys the hair (from the colour they
/// started with).
pub fn look_at_stage(
    appearance: &Appearance,
    stage: Option<&LifeStageDef>,
    hair_palette: &[String],
) -> Appearance {
    let look = look_of_stage(appearance, stage, hair_palette);
    if look.hair.is_empty() {
        return look;
    }
    let base = look.hair_base.clone().unwrap_or_else(|| look.hair.clone());
    let hair = greyed(&base, stage.and_then(|s| s.grey_hair).unwrap_or(0.0));
    if hair != look.hair || look.hair_base.is_some() {
        Appearance {
            hair,
            hair_base: Some(base),
            ..look
        }
    } else {
        look
    }
}

/// A look with a life stage's body and head size and stoop (none: as grown). Children and teens never show grey
/// hair: a colour of their own instead, picked from their look (always the same).
pub fn look_of_stage(
    appearance: &Appearance,
    stage: Option<&LifeStageDef>,
    hair_palette: &[String],
) -> Appearance {
    let young: Vec<&String> = hair_palette.iter().filter(|c| !is_grey_hair(c)).collect();
    let mut look = appearance.clone();
    if let Some(s) = stage
        && !s
            .adult
            .unwrap_or(!s.baby.unwrap_or(false) && !s.school.unwrap_or(false))
        && !young.is_empty()
        && !look.hair.is_empty()
        && is_grey_hair(look.hair_base.as_ref().unwrap_or(&look.hair))
    {
        let key = format!(
            "{}{}{}",
            look.skin,
            look.body,
            look.top.as_deref().unwrap_or("")
        );
        let mut h: u32 = 0;
        for c in key.encode_utf16() {
            h = h.wrapping_mul(31).wrapping_add(u32::from(c));
        }
        look.hair = young[h as usize % young.len()].clone();
        look.hair_base = None;
    }
    let id = stage.map(|s| s.id.clone());
    let (scale, head, stoop) = (
        stage.and_then(|s| s.scale),
        stage.and_then(|s| s.head),
        stage.and_then(|s| s.stoop),
    );
    if id != look.stage
        || scale != look.stage_scale
        || head != look.stage_head
        || stoop != look.stage_stoop
    {
        (
            look.stage,
            look.stage_scale,
            look.stage_head,
            look.stage_stoop,
        ) = (id, scale, head, stoop);
    }
    look
}

/// What keeps a household from being made (empty: nothing).
pub fn household_problems(content: &Content, h: &HouseholdDraft) -> Vec<String> {
    let mut problems = Vec::new();
    if h.name.trim().is_empty() {
        problems.push("Give your household a name".to_string());
    }
    if h.members.is_empty() {
        problems.push("Add at least one member".into());
    }
    if h.members.len() as f64 > content.rules.max_household {
        problems.push(format!(
            "At most {} members",
            client_base::js::number_to_string(content.rules.max_household)
        ));
    }
    if !h.members.is_empty() && !h.members.iter().any(|m| content.is_adult(m.age)) {
        problems.push("A household needs a grown-up".into());
    }
    for m in &h.members {
        let who = if m.name.trim().is_empty() {
            "Unnamed"
        } else {
            m.name.trim()
        };
        if m.name.trim().is_empty() {
            problems.push("Every member needs a name".into());
        }
        for p in content.validate_character(&m.traits, &m.perks) {
            problems.push(format!("{who}: {p}"));
        }
    }
    // (A member made younger keeps their bonds: partners only between grown-ups, as `residents_of` pairs them.)
    for b in &h.bonds {
        if b.preset != "partners" {
            continue;
        }
        let both = [&b.a, &b.b].map(|u| h.members.iter().find(|m| &m.uid == u));
        if let [Some(x), Some(y)] = both
            && !(content.is_adult(x.age) && content.is_adult(y.age))
        {
            let name = |m: &client_base::household_types::SimDraft| {
                if m.name.trim().is_empty() {
                    "Unnamed".to_string()
                } else {
                    m.name.trim().to_string()
                }
            };
            problems.push(format!(
                "{} and {}: only grown-ups can be partners",
                name(x),
                name(y)
            ));
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    // web/tests/householdBeds.test.ts: a generated house is furnished for who lives there (`housegen.rs` `fit_for`,
    // `residents_of`): a couple gets a bed for two, and a child a bed their life stage may sleep in, so a couple's
    // seventeen-year-old gets no race car bed (a child's) and no toys only a child may use; a little one may.
    use super::*;
    use crate::housegen::generate_house;
    use crate::housegen::tests::{content, templates};
    use crate::housegen_types::{Furnishing, GardenSize};

    /// A couple and their child of `age`.
    fn family(age: f64) -> HouseholdDraft {
        let member = |uid: &str, years: f64| {
            format!(
                r##"{{"uid":"{uid}","name":"{uid}","gender":"female","attractedTo":["male"],"appearance":{{"body":"#fff","skin":"#eee","hair":"#000","hairStyle":"sideSwept","height":1}},"traits":[],"perks":[],"age":{years}}}"##
            )
        };
        let json = format!(
            r#"{{"name":"Nakamura","members":[{},{},{}],"bonds":[{{"a":"jonah","b":"elif","preset":"partners"}},{{"a":"ravi","b":"jonah","preset":"parent"}},{{"a":"ravi","b":"elif","preset":"parent"}}]}}"#,
            member("jonah", 58.0),
            member("elif", 58.0),
            member("ravi", age)
        );
        serde_json::from_str(&json).unwrap()
    }

    /// Every object of the houses made for `who` on medium lots (seeds 1..n) with a bedroom each for the couple and
    /// the child (as a town houses them).
    fn furnished(who: &Residents, n: usize) -> Vec<Vec<String>> {
        let t = templates();
        let (cfg, info) = (t.r#gen.as_ref().unwrap(), t.info.as_ref().unwrap());
        let lot = *t.lot_sizes.as_ref().unwrap().get("medium").unwrap();
        let who = Furnishing::Residents(who.clone());
        (1..=n)
            .filter_map(|k| {
                generate_house(
                    cfg,
                    info,
                    lot,
                    t.plot.width,
                    "medium",
                    k as f64 * 7919.0,
                    content().lamp_tiles,
                    content().window_tiles,
                    Some(&who),
                    Some(GardenSize::Roomy),
                )
            })
            .filter(|h| h.bedrooms >= 2.0)
            .map(|h| {
                h.objects
                    .iter()
                    .chain(h.upper.iter().flat_map(|u| &u.objects))
                    .chain(h.basement.iter().flat_map(|b| &b.objects))
                    .map(|o| o.def.clone())
                    .collect()
            })
            .collect()
    }

    fn may_use(def: &str, stage: &str) -> bool {
        let c = content();
        // (Nothing to do with it, a table: anyone's.)
        c.object(def).is_some_and(|d| {
            d.interactions.is_empty()
                || d.interactions
                    .iter()
                    .any(|it| c.may_use(d, it, Some(stage)))
        })
    }

    fn child_beds() -> Vec<String> {
        templates()
            .r#gen
            .unwrap()
            .residents
            .map(|r| r.beds.child)
            .unwrap_or_default()
    }

    #[test]
    fn a_child_is_counted_at_their_life_stage() {
        let c = content();
        assert_eq!(
            residents_of(c, &family(17.0)),
            Residents {
                couples: 1.0,
                adults: 0.0,
                children: 1.0,
                babies: 0.0,
                stages: Some(vec!["teen".into()])
            }
        );
        assert_eq!(
            residents_of(c, &family(6.0)).stages,
            Some(vec!["child".into()])
        );
        // Eighteen: a grown-up with a bed of their own.
        let r = residents_of(c, &family(18.0));
        assert_eq!((r.couples, r.adults, r.children), (1.0, 1.0, 0.0));
    }

    #[test]
    fn a_teenagers_bed_and_things_are_a_teenagers_and_the_couple_has_a_bed_for_two() {
        let c = content();
        let homes = furnished(&residents_of(c, &family(17.0)), 30);
        let child = child_beds();
        assert!(homes.len() > 10);
        for defs in &homes {
            // A bed for two and one more (a child's bed, else the bedroom's own), each one a teenager may sleep in.
            let beds: Vec<&String> = defs
                .iter()
                .filter(|d| {
                    c.object(d).and_then(|o| o.group.as_deref()) == Some("beds")
                        || child.contains(d)
                })
                .collect();
            assert!(beds.len() >= 2);
            for d in &beds {
                assert!(may_use(d, "teen"), "{d}");
            }
            assert!(!defs.iter().any(|d| d == "kidsBedCar"));
            for d in defs
                .iter()
                .filter(|d| c.object(d).and_then(|o| o.category.as_deref()) == Some("kids"))
            {
                assert!(may_use(d, "teen"), "{d}");
            }
            assert!(
                defs.iter().any(|d| c.object(d).is_some_and(
                    |o| o.slots.unwrap_or(1.0) >= 2.0 && o.group.as_deref() == Some("beds")
                ))
            );
        }
    }

    #[test]
    fn partners_made_a_child_are_a_problem() {
        let c = content();
        let mut grown = family(12.0);
        assert!(
            household_problems(c, &grown)
                .iter()
                .all(|p| !p.contains("partners"))
        );
        grown.members[1].age = 12.0;
        assert!(
            household_problems(c, &grown)
                .contains(&"jonah and elif: only grown-ups can be partners".to_string())
        );
    }

    #[test]
    fn a_little_ones_room_may_have_the_race_car_bed_and_toys() {
        let homes = furnished(&residents_of(content(), &family(6.0)), 60);
        assert!(
            homes
                .iter()
                .any(|defs| defs.iter().any(|d| d == "kidsBedCar"))
        );
        assert!(
            homes
                .iter()
                .any(|defs| defs.iter().any(|d| d == "toyBox" || d == "rockingHorse"))
        );
    }
}

#[cfg(test)]
mod golden {
    // The households, looks and uids the TS draws from the same streams (`goldens/g06.ts`), to the byte.
    use super::*;
    use crate::town::fixtures::{Check, content, goldens, palettes};
    use client_base::noise::mulberry32;

    #[test]
    fn a_numbers_base_36_matches_the_golden() {
        for pair in goldens()["radix"].as_array().unwrap() {
            let v = pair[0].as_f64().unwrap();
            assert_eq!(fraction_radix36(v), pair[1].as_str().unwrap(), "{v}");
        }
        assert_eq!(fraction_radix36(0.0), "0");
        assert_eq!(fraction_radix36(0.5), "0.i");
    }

    #[test]
    fn households_and_looks_match_the_goldens() {
        let (c, p) = (content(), palettes());
        let mut check = Check::new();
        for g in goldens()["households"].as_array().unwrap() {
            let seed = g["seed"].as_f64().unwrap();
            let size = g["size"].as_f64().map(|s| s as usize);
            let avoid: Vec<String> = c.names.last[..g["avoid"].as_f64().unwrap() as usize].to_vec();
            let mut r = mulberry32(seed * 977.0);
            let h = random_household(
                c,
                p,
                size,
                &avoid,
                g["older"].as_bool().unwrap(),
                &mut || r.next(),
            );
            check.text(&format!("household {seed}"), js::stringify(&h), &g["hash"]);
            check.same(
                &format!("household {seed} name"),
                h.name.as_str(),
                g["name"].as_str().unwrap(),
            );
        }
        let mut parents: Vec<Appearance> = Vec::new();
        for g in goldens()["looks"].as_array().unwrap() {
            let seed = g["seed"].as_f64().unwrap();
            let gender = g["gender"].as_str().unwrap();
            let ps: Vec<&Appearance> = if g["parents"].as_f64() == Some(2.0) {
                vec![&parents[parents.len() - 1], &parents[parents.len() - 2]]
            } else {
                vec![]
            };
            let look = look_from_seed(
                p,
                gender,
                seed * 104729.0
                    + if seed as i64 % 4 == 0 {
                        2f64.powi(31)
                    } else {
                        0.0
                    },
                &ps,
            );
            check.text(&format!("look {seed}"), js::stringify(&look), &g["hash"]);
            let stages: Vec<Appearance> = c
                .life_stages
                .iter()
                .map(|s| look_at_stage(&look, Some(s), &p.hair))
                .collect();
            check.canon(&format!("look {seed} stages"), &stages, &g["stages"]);
            parents.push(look);
        }
        check.done("households");
    }

    #[test]
    fn grey_hair_matches_the_golden() {
        for g in goldens()["greyed"].as_array().unwrap() {
            let (hex, amount) = (g[0].as_str().unwrap(), g[1].as_f64().unwrap());
            assert_eq!(
                greyed(hex, amount),
                g[2].as_str().unwrap(),
                "{hex} {amount}"
            );
            assert_eq!(is_grey_hair(hex), g[3].as_bool().unwrap(), "{hex}");
        }
    }
}
