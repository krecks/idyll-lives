//! Turns a Sim's appearance (creator colours, hairstyle, gender) into its outfit: a port of characters/outfit.ts
//! (S-03). Which garments it wears (ids from the body's `garments`; the shell parts `top.*`, `bottom.*`, `shoes.*`
//! of those that have one) and the per-Sim shader parameters (skin colour, top, bottom and shoe colours, the cuts
//! that paint the clothes on the body, hair colour). The top follows the creator's outfit colour; shoes keep their
//! own unless one is chosen. Whatever the creator did not choose is picked deterministically from the Sim's id, so a
//! Sim always wears the same clothes. Pyjamas, a towel and swimwear are painted the same way (`Wear`). Babies wear a
//! romper instead of a skirt (`ROMPER`).

use super::data::{BodyData, GarmentCut};
use crate::char_layout::SHIRT;
use client_base::household_types::{Appearance, HairStyle};
use client_base::noise::hash_int;

const TROUSERS: [&str; 8] = [
    "#33415C", "#2B2D33", "#4A5568", "#B9A27E", "#6B5A48", "#3E4A3A", "#E8E2D6", "#5C3B3B",
];
const SKIRTS: [&str; 6] = [
    "#2B2D33", "#5C3B3B", "#33415C", "#7A6A8E", "#B9A27E", "#3E4A3A",
];
const SLEEP_TOP: [&str; 4] = ["#9DB4D9", "#D9A5B4", "#B9D2B0", "#E6D2A6"];

const TOPS_FEMALE: [&str; 8] = [
    "top.tee",
    "top.tee",
    "top.tank",
    "top.blouse",
    "top.blouse",
    "top.long",
    "top.shirt",
    "top.jacket",
];
const TOPS_MALE: [&str; 9] = [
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
const BOTTOMS_FEMALE: [&str; 6] = [
    "bottom.trousers",
    "bottom.trousers",
    "bottom.capri",
    "bottom.skirt",
    "bottom.skirt",
    "bottom.shorts",
];
const BOTTOMS_MALE: [&str; 5] = [
    "bottom.trousers",
    "bottom.trousers",
    "bottom.trousers",
    "bottom.shorts",
    "bottom.suit",
];
const SHOE_PARTS: [&str; 5] = [
    "shoes.sneakers",
    "shoes.sneakers",
    "shoes.trainers",
    "shoes.boots",
    "shoes.dress",
];

fn tops(gender: &str) -> &'static [&'static str] {
    if gender == "female" {
        &TOPS_FEMALE
    } else {
        &TOPS_MALE
    }
}
fn bottoms(gender: &str) -> &'static [&'static str] {
    if gender == "female" {
        &BOTTOMS_FEMALE
    } else {
        &BOTTOMS_MALE
    }
}

/// Workwear: worn by the lot's staff, never picked for a resident. A server's apron is one garment with two parts: the
/// white shirt painted on the body under it and the apron itself a shell over the front in the top's colour.
pub const WORKWEAR: [&str; 1] = ["top.apron"];
/// What a baby wears for a skirt: shorts in the top's colour, one piece.
const ROMPER: &str = "bottom.shorts";
/// The bottoms with legs, and the shell they are all worn as near the camera. A baby's stay painted.
const LEGGED: [&str; 4] = [
    "bottom.trousers",
    "bottom.suit",
    "bottom.shorts",
    "bottom.capri",
];
const LEGS_SHELL: &str = "bottom.trousers";
/// The tops worn as they are painted (not the jacket, the suit or the apron, shells of their own over a painted
/// shirt), and the shell they are all worn as near the camera.
const REGULAR: [&str; 7] = [
    "top.tee",
    "top.vneck",
    "top.polo",
    "top.long",
    "top.shirt",
    "top.tank",
    "top.blouse",
];
const TOPS_SHELL: &str = "top.long";
/// Shoes that go with formal clothes.
const FORMAL: [&str; 3] = ["top.suit", "bottom.suit", "bottom.skirt"];

/// How loose a garment is (0..1, the character shader's `EASE`).
fn ease_of(part: &str) -> f64 {
    match part {
        "top.tee" | "top.vneck" | "top.polo" | "top.long" | "top.shirt" | "top.blouse" => 1.0,
        "top.tank" => 0.35,
        "top.jacket" | "top.suit" | "top.apron" => 0.0,
        "bottom.trousers" | "bottom.shorts" => 1.0,
        "bottom.suit" => 0.9,
        "bottom.capri" => 0.6,
        _ => 0.0,
    }
}

/// Garment choices offered per gender, most common first (`pick_outfit` weights by repetition).
pub fn garment_tops(gender: &str) -> &'static [&'static str] {
    tops(gender)
}
pub fn garment_bottoms(gender: &str) -> &'static [&'static str] {
    bottoms(gender)
}
pub fn garment_shoes() -> &'static [&'static str] {
    &SHOE_PARTS
}

/// The garments of a random outfit for a new Sim (the creator colour stays the top's colour).
#[derive(Clone, Debug, PartialEq)]
pub struct PickedOutfit {
    pub top: String,
    pub bottom: String,
    pub shoes: String,
    pub bottom_color: String,
}

/// A random outfit for a new Sim.
pub fn pick_outfit(gender: &str, rand: &mut dyn FnMut() -> f64) -> PickedOutfit {
    let bottom = pick(bottoms(gender), rand());
    let top = pick(tops(gender), rand());
    let shoes = pick_shoes(top, bottom, rand());
    let bottom_color = pick(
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

fn pick_shoes(top: &str, bottom: &str, r: f64) -> &'static str {
    if FORMAL.contains(&top) || FORMAL.contains(&bottom) {
        if r < 0.6 {
            "shoes.dress"
        } else {
            "shoes.boots"
        }
    } else {
        pick(&SHOE_PARTS, r)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct OutfitParams {
    /// Garments worn (ids; those with a shell are also mesh part names; empty = none), then the shell a bottom with
    /// legs is worn as (`legs`).
    pub parts: Vec<String>,
    /// 1 if the bottom is worn as the trousers' shell (`LEGS_SHELL`; drawn unless `bare` has the bottoms), else 0.
    pub legs: f64,
    /// 1 if the top is worn as the long top's shell (`TOPS_SHELL`; drawn unless `bare` has the tops), else 0.
    pub tops: f64,
    /// Skin colour (linear rgb).
    pub skin: [f64; 3],
    /// The body's skin reference colour (linear rgb, 1); the shader tints relative to it.
    pub skin_ref: [f64; 3],
    pub top: [f64; 3],
    pub bottom: [f64; 3],
    /// Shoe colour (linear rgb: the creator's, else the shoe's own).
    pub shoe: [f64; 3],
    /// 1 if the top is painted over the bottom (its hem below the waistband), else 0.
    pub over: f64,
    /// What shows in an open jacket's V (0: none, the top's own colour; an apron's: the whole top white).
    pub shirt: f64,
    /// Its neck line (m, the base body's height): the shirt shows below it, above it only its collar.
    pub neck: f64,
    /// 1 for clothes without hems, cuffs or a waistband (the towel, swimwear), else 0.
    pub plain: f64,
    /// Age (0 young .. 1 elder): the shader deepens the body's baked creases with it.
    pub age: f64,
    pub hair: [f64; 3],
    /// Iris colour (linear rgb).
    pub eyes: [f64; 3],
    /// 1 if the Sim wears hair (its scalp takes the hair colour), else 0.
    pub scalp: f64,
    /// Coverage cuts: top sleeve / hem / crew / scoop, bottom waist / leg, shoe height.
    pub cuts: [f64; 7],
    /// The shells not drawn with it (`SHELL_BITS`): the day clothes draw all theirs (0).
    pub bare: u32,
    /// How loose the top and the bottom are (0..1): how far the painted cloth stands off the skin; and 1 if the bottom
    /// has a shell round the hips (a skirt).
    pub ease: [f64; 3],
}

fn pick<T: Copy>(list: &[T], r: f64) -> T {
    list[((r * list.len() as f64).floor() as usize) % list.len()]
}

fn is_hex(c: &str) -> bool {
    c.len() == 7 && c.starts_with('#') && c[1..].chars().all(|ch| ch.is_ascii_hexdigit())
}

fn hex_to_linear(hex: Option<&str>, fallback: &str) -> [f64; 3] {
    let h = match hex {
        Some(h) if is_hex(h) => h,
        _ => fallback,
    };
    let c = [1, 3, 5].map(|i| f64::from(u8::from_str_radix(&h[i..i + 2], 16).unwrap()) / 255.0);
    c.map(|v| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    })
}

fn luminance(c: &[f64; 3]) -> f64 {
    c[0] * 0.2126 + c[1] * 0.7152 + c[2] * 0.0722
}

/// Eye colours for looks without one (older saves): the creator's `palette.eyes`, mostly brown.
pub const EYE_COLOURS: [&str; 7] = [
    "#4A2E1B", "#6B4226", "#6B4226", "#8A6237", "#5F7A3E", "#4E7BA6", "#7C8A96",
];

/// Share of each (linear) swatch channel real skin reflects (light swatches; see `skin_colour`).
const SKIN_REFLECT: [f64; 3] = [0.68, 0.6, 0.56];

/// A creator skin swatch as the skin's albedo (linear). Swatches are bright UI colours; real skin reflects less, and
/// less blue and green than red (blood under the skin), so light swatches read as warm skin rather than chalk. Deep
/// swatches keep more of their own value, so their faces keep the shading, lips and cavities that shape them.
fn skin_colour(hex: Option<&str>) -> [f64; 3] {
    let c = hex_to_linear(hex, "#D9A882");
    let keep = 1.0 - ((luminance(&c) - 0.03) / 0.12).max(0.0).min(1.0);
    let mut out = c;
    for k in 0..3 {
        out[k] = c[k] * (SKIN_REFLECT[k] + (1.0 - SKIN_REFLECT[k]) * keep * keep);
    }
    out
}

const OFF: f64 = -10.0;

/// The shirt under `top_part` in `top` (linear): a suit's is white, a jacket's a tee that stands out from it, an apron's white.
fn shirt_under(top_part: &str, top: &[f64; 3], r: f64) -> f64 {
    if top_part == "top.apron" {
        return f64::from(SHIRT.apron);
    }
    if top_part == "top.suit" {
        return f64::from(SHIRT.white);
    }
    if top_part != "top.jacket" {
        return 0.0;
    }
    if luminance(top) > 0.2 {
        f64::from(SHIRT.charcoal)
    } else if r < 0.5 {
        f64::from(SHIRT.white)
    } else {
        f64::from(SHIRT.grey)
    }
}

/// What a Sim wears for what it does: its `day` clothes; pyjamas for a night's sleep in bed (`night`); its day
/// clothes with the shoes off for a nap on a bed (`rest`); a towel in the shower, the bath and the sauna (`towel`);
/// swimwear in a hot tub (`swim`). All are painted on the body; the shells the day clothes have (a jacket, a skirt,
/// the shoes) are drawn only with the day clothes (`bare`), so a change of clothes adds nothing to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wear {
    Day,
    Night,
    Rest,
    Towel,
    Swim,
}
pub const WEARS: [Wear; 5] = [Wear::Day, Wear::Night, Wear::Rest, Wear::Towel, Wear::Swim];

/// Shell categories (`OutfitParams.bare`, as the shells' fields: 0 top, 1 bottom, 2 shoes) as bits.
pub struct ShellBits {
    pub top: u32,
    pub bottom: u32,
    pub shoes: u32,
}
pub const SHELL_BITS: ShellBits = ShellBits {
    top: 1,
    bottom: 2,
    shoes: 4,
};
const ALL_SHELLS: u32 = SHELL_BITS.top | SHELL_BITS.bottom | SHELL_BITS.shoes;

/// A base body's heights at rest (m, its fields' heights) the bath clothes are cut by: under the arms, the hips' and
/// the knees' joints; and an open jacket's neck line, 1 cm under `neck_01`.
#[derive(Clone, Copy, Debug)]
pub struct OutfitFit {
    pub chest: f64,
    pub hip: f64,
    pub knee: f64,
    pub neck: f64,
}

const TOWELS: [&str; 4] = ["#F2EFE8", "#CFE0E6", "#E9D8C4", "#D8E3CF"];
const SWIMWEAR: [&str; 6] = [
    "#1F3A5F", "#B23A48", "#2E6E65", "#D98E04", "#3B3B58", "#C45A7A",
];

/// Tops' colours for the outfits a Sim changes into (`spareLook`): the creator's `palette.outfit`.
const SPARE_TOPS: [&str; 9] = [
    "#E98A6B", "#5F86C9", "#8FA89A", "#E2B65B", "#9C7BD1", "#4FBF85", "#34405A", "#F4F1EC",
    "#D45D79",
];

/// The look of a Sim's `outfit`-th outfit (sim-core `Sim::outfit`, changed into at a wardrobe): 0 the creator's, as
/// `appearance` has it; the others garments and colours picked from the id, each with a top or a bottom other than
/// the creator's, its top in another colour and the bottom standing out from it. Everything else (skin, hair) stays.
fn spare_look(
    id: f64,
    gender: &str,
    appearance: Option<&Appearance>,
    body: &BodyData,
    outfit: i32,
) -> Option<Appearance> {
    let appearance = appearance?;
    if outfit <= 0 {
        return Some(appearance.clone());
    }
    let own = day_outfit(id, gender, Some(appearance), body, false, false).parts;
    let mut look = appearance.clone();
    for tries in 0..6 {
        let mut k = 0.0;
        let mut rand = || {
            let v =
                hash_int(id * 31.0 + 100.0 + f64::from(outfit) * 17.0 + f64::from(tries) * 5.0 + k);
            k += 1.0;
            v
        };
        let top: Vec<&str> = SPARE_TOPS
            .iter()
            .copied()
            .filter(|c| !c.eq_ignore_ascii_case(&appearance.body))
            .collect();
        let picked = pick_outfit(gender, &mut rand);
        look = Appearance {
            top: Some(picked.top),
            bottom: Some(picked.bottom),
            shoes: Some(picked.shoes),
            bottom_color: Some(picked.bottom_color),
            body: pick(&top, rand()).to_string(),
            shoes_color: None,
            ..appearance.clone()
        };
        let parts = day_outfit(id, gender, Some(&look), body, false, false).parts;
        // (Not all one colour: a bottom that stands out from the top, as `day_outfit`'s own.)
        let contrast = (luminance(&hex_to_linear(Some(&look.body), "#8FA89A"))
            - luminance(&hex_to_linear(look.bottom_color.as_deref(), "#33415C")))
        .abs();
        if (parts.first() != own.first() || parts.get(1) != own.get(1)) && contrast >= 0.2 {
            break;
        }
    }
    Some(look)
}

/// The outfit for `wear` (`fit`: the base body's, for the towel and swimwear) in the Sim's `outfit`-th clothes
/// (`spare_look`). `painted`: the top stays painted on the body (a resident drawn with the close-up body, the
/// creator's stage).
pub fn outfit_for(
    id: f64,
    gender: &str,
    appearance: Option<&Appearance>,
    body: &BodyData,
    wear: Wear,
    fit: Option<OutfitFit>,
    outfit: i32,
    painted: bool,
) -> OutfitParams {
    let look = spare_look(id, gender, appearance, body, outfit);
    let mut day = day_outfit(
        id,
        gender,
        look.as_ref(),
        body,
        wear == Wear::Night,
        painted,
    );
    if let Some(f) = fit {
        day.neck = f.neck;
    }
    if wear == Wear::Day {
        return day;
    }
    let mut c = day.cuts;
    // Barefoot.
    c[6] = OFF;
    if wear == Wear::Rest {
        return OutfitParams {
            cuts: c,
            bare: SHELL_BITS.shoes,
            ..day
        };
    }
    let cut = |g: &str| body.garments.get(g).cloned().unwrap_or_default();
    if wear == Wear::Night {
        // A long top and trousers.
        let t = cut("top.long");
        let b = cut("bottom.trousers");
        return OutfitParams {
            cuts: [
                t.sleeve.unwrap_or(c[0]),
                t.hem.unwrap_or(c[1]),
                t.crew.unwrap_or(OFF),
                t.scoop.unwrap_or(OFF),
                b.waist.unwrap_or(c[4]),
                b.leg.unwrap_or(c[5]),
                OFF,
            ],
            over: 0.0,
            bare: ALL_SHELLS,
            ease: [1.0, 1.0, 0.0],
            ..day
        };
    }
    let waist = cut("bottom.trousers").waist.unwrap_or(1.0);
    let f = fit.unwrap_or(OutfitFit {
        chest: waist + 0.25,
        hip: waist - 0.15,
        knee: waist - 0.5,
        neck: 0.0,
    });
    let thigh = f.hip - f.knee;
    let r = |k: f64| hash_int(id * 31.0 + k);
    let male = gender == "male";
    if wear == Wear::Towel {
        let towel = hex_to_linear(Some(pick(&TOWELS, r(10.0))), TOWELS[0]);
        // The bottom's cut alone: from under the arms (round the hips) to mid-thigh (above the knees).
        let (top, hem) = if male {
            (waist + 0.01, f.knee + 0.15 * thigh)
        } else {
            (f.chest, f.knee + 0.6 * thigh)
        };
        return OutfitParams {
            bottom: towel,
            cuts: [OFF, 10.0, OFF, OFF, top, hem, OFF],
            over: 0.0,
            plain: 1.0,
            bare: ALL_SHELLS,
            ease: [0.0; 3],
            ..day
        };
    }
    let suit = hex_to_linear(Some(pick(&SWIMWEAR, r(11.0))), SWIMWEAR[0]);
    // Trunks; or a swimsuit, the tank top's cut down to the top of the legs.
    if male {
        return OutfitParams {
            bottom: suit,
            cuts: [
                OFF,
                10.0,
                OFF,
                OFF,
                waist - 0.03,
                f.knee + 0.65 * thigh,
                OFF,
            ],
            over: 0.0,
            plain: 1.0,
            bare: ALL_SHELLS,
            ease: [0.0; 3],
            ..day
        };
    }
    let t = cut("top.tank");
    OutfitParams {
        top: suit,
        cuts: [
            t.sleeve.unwrap_or(-0.62),
            f.hip - 0.035,
            t.crew.unwrap_or(OFF),
            t.scoop.unwrap_or(0.0),
            OFF,
            10.0,
            OFF,
        ],
        over: 0.0,
        plain: 1.0,
        bare: ALL_SHELLS,
        ease: [0.0; 3],
        ..day
    }
}

/// Day outfit (or its colours as pyjamas, `sleep`).
fn day_outfit(
    id: f64,
    gender: &str,
    appearance: Option<&Appearance>,
    body: &BodyData,
    sleep: bool,
    painted: bool,
) -> OutfitParams {
    let r = |k: f64| hash_int(id * 31.0 + k);
    let has = |p: &str| body.garments.contains_key(p);
    let skin = skin_colour(appearance.map(|a| a.skin.as_str()));
    let skin_ref = body.skin_ref;
    // Fabric: the creator colour, a little less saturated-bright than the UI swatch.
    let mut top = hex_to_linear(appearance.map(|a| a.body.as_str()), "#8FA89A").map(|v| v * 0.9);
    let hair = hex_to_linear(appearance.map(|a| a.hair.as_str()), "#5A3B2A");
    let stage = appearance.and_then(|a| a.stage.as_deref());

    // Creator choices (when the body has them), else picks from the id.
    let chosen = |part: Option<&String>, prefix: &str| -> Option<String> {
        part.filter(|p| p.starts_with(prefix) && has(p)).cloned()
    };
    let top_part = chosen(appearance.and_then(|a| a.top.as_ref()), "top.")
        .unwrap_or_else(|| pick(tops(gender), r(7.0)).to_string());
    let picked = chosen(appearance.and_then(|a| a.bottom.as_ref()), "bottom.")
        .unwrap_or_else(|| pick(bottoms(gender), r(6.0)).to_string());
    let skirt = picked == "bottom.skirt";
    let romper = skirt && (body.stage == "baby" || stage == Some("baby")) && has(ROMPER);
    let bottom_part = if romper {
        ROMPER.to_string()
    } else {
        picked.clone()
    };
    let mut bottom: [f64; 3];
    let bottom_color = appearance.and_then(|a| a.bottom_color.as_deref());
    if romper {
        bottom = top;
    } else if bottom_color.is_some_and(is_hex) {
        bottom = hex_to_linear(bottom_color, "#33415C");
    } else {
        bottom = hex_to_linear(
            Some(pick(
                if skirt { &SKIRTS[..] } else { &TROUSERS[..] },
                r(2.0),
            )),
            "#33415C",
        );
        // Avoid a bottom that matches the top too closely.
        if (luminance(&bottom) - luminance(&top)).abs() < 0.03 {
            bottom = hex_to_linear(Some(pick(&TROUSERS, r(3.0))), "#2B2D33");
        }
    }
    let shoe_part = chosen(appearance.and_then(|a| a.shoes.as_ref()), "shoes.")
        .unwrap_or_else(|| pick_shoes(&top_part, &picked, r(8.0)).to_string());
    if sleep {
        top = hex_to_linear(Some(pick(&SLEEP_TOP, r(5.0))), "#9DB4D9");
        bottom = top.map(|v| v * 0.8);
    }

    let mut parts: Vec<String> = [&top_part, &bottom_part, &shoe_part]
        .into_iter()
        .filter(|p| has(p))
        .cloned()
        .collect();
    // A bottom with legs is cloth of its own near the camera: the trousers' shell, whichever of them it is.
    let legs = LEGGED.contains(&bottom_part.as_str())
        && has(&bottom_part)
        && body.parts.contains(LEGS_SHELL)
        && body.stage != "baby"
        && stage != Some("baby");
    if legs && !parts.iter().any(|p| p == LEGS_SHELL) {
        parts.push(LEGS_SHELL.to_string());
    }
    let tops_shell = !painted
        && REGULAR.contains(&top_part.as_str())
        && has(&top_part)
        && body.parts.contains(TOPS_SHELL)
        && body.stage != "baby"
        && stage != Some("baby");
    if tops_shell && !parts.iter().any(|p| p == TOPS_SHELL) {
        parts.push(TOPS_SHELL.to_string());
    }
    let none = GarmentCut::default();
    let t = body.garments.get(&top_part).unwrap_or(&none);
    let b = body.garments.get(&bottom_part).unwrap_or(&none);
    let s = body.garments.get(&shoe_part).unwrap_or(&none);
    let cuts = [
        if has(&top_part) {
            t.sleeve.unwrap_or(OFF)
        } else {
            OFF
        },
        t.hem.unwrap_or(10.0),
        t.crew.unwrap_or(OFF),
        t.scoop.unwrap_or(OFF),
        if has(&bottom_part) {
            b.waist.unwrap_or(OFF)
        } else {
            OFF
        },
        b.leg.unwrap_or(10.0),
        if has(&shoe_part) {
            s.shoe.unwrap_or(OFF)
        } else {
            OFF
        },
    ];
    let shoes_color = appearance.and_then(|a| a.shoes_color.as_deref());
    let eyes_hex = appearance.and_then(|a| a.eyes.clone()).unwrap_or_else(|| {
        EYE_COLOURS[(r(9.0) * EYE_COLOURS.len() as f64).floor() as usize].to_string()
    });
    OutfitParams {
        parts,
        legs: if legs { 1.0 } else { 0.0 },
        tops: if tops_shell { 1.0 } else { 0.0 },
        skin,
        skin_ref,
        top,
        bottom,
        shoe: hex_to_linear(
            if shoes_color.is_some_and(is_hex) {
                shoes_color
            } else {
                s.colour.as_deref()
            },
            "#3A3330",
        ),
        over: if t.over == Some(true) { 1.0 } else { 0.0 },
        shirt: shirt_under(&top_part, &top, r(12.0)),
        // (Without the body's joints, from the waistband: `outfit_for` puts in the neck line when it has them.)
        neck: body
            .garments
            .get("bottom.trousers")
            .and_then(|g| g.waist)
            .unwrap_or(1.0)
            + 0.4,
        plain: 0.0,
        age: if stage == Some("elder") {
            1.0
        } else if stage == Some("adult") {
            0.4
        } else {
            0.0
        },
        hair,
        eyes: hex_to_linear(Some(&eyes_hex), "#6B4226"),
        scalp: if appearance.is_some_and(|a| a.hair_style == HairStyle::None) {
            0.0
        } else {
            1.0
        },
        cuts,
        bare: 0,
        // (Under an apron's shell the trousers lie closer.)
        ease: [
            ease_of(&top_part),
            ease_of(&bottom_part) * if top_part == "top.apron" { 0.3 } else { 1.0 },
            if skirt && !romper { 1.0 } else { 0.0 },
        ],
    }
}

/// Writes the appearance texels into `row` at `offset`.
pub fn write_outfit(o: &OutfitParams, row: &mut [f32], offset: usize) {
    let c = &o.cuts;
    let mut set = |at: usize, v: [f64; 4]| {
        for k in 0..4 {
            row[offset + at + k] = v[k] as f32;
        }
    };
    set(0, [o.skin[0], o.skin[1], o.skin[2], c[0]]);
    set(4, [o.top[0], o.top[1], o.top[2], c[1]]);
    set(8, [o.bottom[0], o.bottom[1], o.bottom[2], c[2]]);
    set(12, [o.hair[0], o.hair[1], o.hair[2], c[3]]);
    // (r: over the bottom 1, or 1 + the shirt + its neck line / 4; else 0, or -1 if plain.)
    set(
        16,
        [
            if o.over != 0.0 {
                1.0 + if o.shirt != 0.0 {
                    o.shirt + o.neck / 4.0
                } else {
                    0.0
                }
            } else {
                -o.plain
            },
            o.age,
            0.0,
            c[4],
        ],
    );
    set(20, [o.skin_ref[0], o.skin_ref[1], o.skin_ref[2], c[5]]);
    set(24, [o.shoe[0], o.shoe[1], o.shoe[2], c[6]]);
    set(28, [o.eyes[0], o.eyes[1], o.eyes[2], o.scalp]);
    // (a: 1 for the trousers' shell, 2 for the long top's, 3 for both.)
    let legs = if o.legs != 0.0 && o.bare & SHELL_BITS.bottom == 0 {
        1.0
    } else {
        0.0
    };
    let tops = if o.tops != 0.0 && o.bare & SHELL_BITS.top == 0 {
        2.0
    } else {
        0.0
    };
    set(32, [o.ease[0], o.ease[1], o.ease[2], legs + tops]);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};

    fn apps() -> Vec<Option<Appearance>> {
        let json = [
            r##"{"body":"#5F86C9","skin":"#C08A64","hair":"#2B2320","hairStyle":"short","height":1,"build":1,"top":"top.tee","bottom":"bottom.trousers","shoes":"shoes.sneakers"}"##,
            r##"{"body":"#E98A6B","skin":"#F1C9A5","hair":"#8A6237","hairStyle":"none","height":1,"top":"top.jacket","bottom":"bottom.skirt","shoes":"shoes.dress","bottomColor":"#5C3B3B","shoesColor":"#222222","eyes":"#4E7BA6","stage":"elder"}"##,
            r##"{"body":"#34405A","skin":"#6F4A32","hair":"#111111","hairStyle":"afro","height":1.05,"top":"top.suit","stage":"adult"}"##,
        ];
        let mut v: Vec<Option<Appearance>> = json
            .iter()
            .map(|j| Some(serde_json::from_str(j).unwrap()))
            .collect();
        v.push(None);
        v
    }

    fn near(what: &str, got: f64, want: &serde_json::Value) {
        let w = want.as_f64().unwrap();
        assert!(
            (got - w).abs() <= 1e-12 * (1.0 + w.abs()),
            "{what}: {got} against {w}"
        );
    }

    fn arr(what: &str, got: &[f64], want: &serde_json::Value) {
        let w = want.as_array().unwrap();
        assert_eq!(got.len(), w.len(), "{what}");
        for (i, g) in got.iter().enumerate() {
            near(&format!("{what}[{i}]"), *g, &w[i]);
        }
    }

    /// `outfitFor` and `writeOutfit` against the TS's, for three bodies, four looks (one with no appearance), every
    /// wear and the first three outfits.
    #[test]
    fn outfits_equal_the_ts() {
        let set = set_with_child();
        let gold = misc();
        let apps = apps();
        let mut n = 0;
        for g in gold["outfits"].as_array().unwrap() {
            let bn = g["body"].as_str().unwrap();
            let ai = g["ai"].as_u64().unwrap() as usize;
            let wear = match g["wear"].as_str().unwrap() {
                "day" => Wear::Day,
                "night" => Wear::Night,
                "rest" => Wear::Rest,
                "towel" => Wear::Towel,
                _ => Wear::Swim,
            };
            let outfit = g["outfit"].as_i64().unwrap() as i32;
            let gender = if bn.starts_with("female") {
                "female"
            } else {
                "male"
            };
            let fit = if wear == Wear::Towel || wear == Wear::Swim {
                Some(OutfitFit {
                    chest: 1.2,
                    hip: 0.9,
                    knee: 0.5,
                    neck: 1.45,
                })
            } else {
                None
            };
            let r = outfit_for(
                (ai * 7 + 3) as f64,
                gender,
                apps[ai].as_ref(),
                set.bodies.get(bn).unwrap(),
                wear,
                fit,
                outfit,
                ai == 2,
            );
            let p = &g["params"];
            let what = format!("{bn} look {ai} {wear:?} outfit {outfit}");
            let parts: Vec<&str> = p["parts"]
                .as_array()
                .unwrap()
                .iter()
                .map(|x| x.as_str().unwrap())
                .collect();
            assert_eq!(
                r.parts.iter().map(String::as_str).collect::<Vec<_>>(),
                parts,
                "{what} parts"
            );
            for (k, v) in [
                ("legs", r.legs),
                ("tops", r.tops),
                ("over", r.over),
                ("shirt", r.shirt),
                ("neck", r.neck),
                ("plain", r.plain),
                ("age", r.age),
                ("scalp", r.scalp),
                ("bare", f64::from(r.bare)),
            ] {
                near(&format!("{what} {k}"), v, &p[k]);
            }
            for (k, v) in [
                ("skin", &r.skin[..]),
                ("skinRef", &r.skin_ref[..]),
                ("top", &r.top[..]),
                ("bottom", &r.bottom[..]),
                ("shoe", &r.shoe[..]),
                ("hair", &r.hair[..]),
                ("eyes", &r.eyes[..]),
                ("cuts", &r.cuts[..]),
                ("ease", &r.ease[..]),
            ] {
                arr(&format!("{what} {k}"), v, &p[k]);
            }
            let mut row = [0f32; 36];
            write_outfit(&r, &mut row, 0);
            let want = g["row"].as_array().unwrap();
            for (i, w) in want.iter().enumerate() {
                let w = w.as_f64().unwrap();
                assert!(
                    (f64::from(row[i]) - w).abs() <= 1e-6 * (1.0 + w.abs()),
                    "{what} row[{i}]"
                );
            }
            n += 1;
        }
        assert_eq!(n, 3 * 4 * 5 * 3);
    }
}
