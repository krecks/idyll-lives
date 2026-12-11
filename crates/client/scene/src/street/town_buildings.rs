//! The town view's buildings, engine-neutral: the town's palette, how a lot's building
//! closed (a named place's, a flats building's: `WorldMeta.lotLooks`) or a far lot's house is fitted to the unit meshes (a
//! rectangle along its longer side, its walls from under its ground to its storeys, its roof's rise), and the unit meshes.

use crate::geometry::{Geo, V3, facing};
use crate::house::materials as m;
use crate::house::{FarPart, as_drawn};
use client_base::js;
use client_base::protocol_town::{BuildingUse, Hours, LotLook, RoofShape};

/// Window styles: none, a house's, a shop's (a shopfront on the ground floor), flats' and offices' (closer bays).
pub struct TownStyle;
impl TownStyle {
    pub const NONE: f64 = 0.0;
    pub const HOUSE: f64 = 1.0;
    pub const SHOP: f64 = 2.0;
    pub const FLATS: f64 = 3.0;
}

/// The roofs the unit meshes have, in their draws' order (a spire: a church's tower's, `tower_of`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RoofKind {
    Gable,
    Hip,
    Flat,
    Mansard,
    Spire,
}
pub const ROOFS: [RoofKind; 5] = [
    RoofKind::Gable,
    RoofKind::Hip,
    RoofKind::Flat,
    RoofKind::Mansard,
    RoofKind::Spire,
];

impl From<RoofShape> for RoofKind {
    fn from(r: RoofShape) -> Self {
        match r {
            RoofShape::Gable => RoofKind::Gable,
            RoofShape::Hip => RoofKind::Hip,
            RoofShape::Flat => RoofKind::Flat,
            RoofShape::Mansard => RoofKind::Mansard,
        }
    }
}

/// A storey (m), as the contract has it.
pub const STOREY: f64 = 3.0;
/// A pitched roof's pitch (`Math.tan(34°)`), a mansard's rise at most (m), a flat roof's parapet (m).
pub const PITCH: f64 = 0.6745085168424267;
const MANSARD_RISE: f64 = 3.2;
pub const PARAPET: f64 = 0.7;
/// How far walls go under the lowest corner's ground (m).
const SINK: f64 = 0.4;

/// The town's palette: wall and roof colour pairs (sRGB), taken by a building's `look` modulo its length.
pub const PALETTE: [(&str, &str); 18] = [
    ("#E9DFCB", "#A9503A"),
    ("#F1E7D3", "#B8623E"),
    ("#D8C39C", "#9C4634"),
    ("#E2C79A", "#8C4E3C"),
    ("#C9A27A", "#B45A3A"),
    ("#B66A4F", "#5C626A"),
    ("#9C5A43", "#A9553A"),
    ("#ECE6D8", "#6B4A3A"),
    ("#DCC9A8", "#BE6E44"),
    ("#E6D2B0", "#94442F"),
    ("#C8B79A", "#4F5258"),
    ("#EADBA8", "#B25438"),
    ("#D9A88A", "#A04C38"),
    ("#E8E4DA", "#B05E3E"),
    ("#C9D8C4", "#8C4E3C"),
    ("#E3CFA0", "#C27448"),
    ("#E6C9B8", "#9E4A36"),
    ("#BCD0E0", "#7A6A5A"),
];
const CHURCH: (&str, &str) = ("#BDB5A5", "#55595F");
const FLAT_ROOF: &str = "#8C8780";
/// How much of their palette colour the town's pitched roofs keep (sRGB).
const ROOF_TONE: f64 = 0.72;

/// A building's window style by what it is, and the share of its windows lit at night.
pub fn style(u: BuildingUse) -> (f64, f64) {
    use BuildingUse::*;
    match u {
        House => (TownStyle::HOUSE, 0.45),
        Terrace => (TownStyle::HOUSE, 0.48),
        Flats => (TownStyle::FLATS, 0.5),
        Shop | Cafe | Restaurant => (TownStyle::SHOP, 0.95),
        Office => (TownStyle::FLATS, 0.18),
        School => (TownStyle::FLATS, 0.08),
        Church => (TownStyle::HOUSE, 0.3),
        Hall => (TownStyle::FLATS, 0.25),
        Workshop => (TownStyle::HOUSE, 0.15),
        Farm => (TownStyle::HOUSE, 0.4),
    }
}
/// Homes: their lights go by the hour.
fn is_home(u: BuildingUse) -> bool {
    matches!(u, BuildingUse::Flats | BuildingUse::Farm)
}
const CLOSED: f64 = 0.06;
const SMALL_HOURS: f64 = 0.15;
const BREAKFAST: f64 = 0.7;

fn ramp(a: f64, b: f64, x: f64) -> f64 {
    f64::min(1.0, f64::max(0.0, (x - a) / (b - a)))
}

/// The share of a home's evening lights on at `minute` of the day, in steps of a twentieth.
pub fn home_lights(minute: f64) -> f64 {
    let h = (((minute / 60.0) % 24.0) + 24.0) % 24.0;
    let k = if h >= 22.0 {
        1.0 - (1.0 - SMALL_HOURS) * ramp(22.0, 24.5, h)
    } else if h < 0.5 {
        1.0 - (1.0 - SMALL_HOURS) * ramp(22.0, 24.5, h + 24.0)
    } else if h < 5.5 {
        SMALL_HOURS
    } else if h < 12.0 {
        SMALL_HOURS + (BREAKFAST - SMALL_HOURS) * ramp(5.5, 7.0, h)
    } else {
        1.0
    };
    js::round(k * 20.0) / 20.0
}

/// Which windows of a place with flats over it `lit_at` asks about (none: the whole building, as the town view lights it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LitPart {
    Place,
    Flats,
}

/// The share of `b`'s windows lit at `minute` of the day on `weekday` (0 = Monday).
pub fn lit_at(b: &TownBuilding, minute: f64, weekday: f64, part: Option<LitPart>) -> f64 {
    if part == Some(LitPart::Flats) {
        return style(BuildingUse::Flats).1 * home_lights(minute);
    }
    if let Some(Hours { open, close, days }) = &b.hours {
        let (open, close) = (*open, *close);
        let days = js::to_int32(*days);
        let m = ((minute % 1440.0) + 1440.0) % 1440.0;
        let day = |w: f64| (days >> (js::to_int32(w) & 31)) & 1 != 0;
        let on = if close > open {
            m >= open && m < close && day(weekday)
        } else {
            (m >= open && day(weekday)) || (m < close && day((weekday + 6.0) % 7.0))
        };
        if on {
            return b.lit;
        }
        return if b.flats && part != Some(LitPart::Place) {
            f64::max(
                b.lit * CLOSED,
                style(BuildingUse::Flats).1 * home_lights(minute),
            )
        } else {
            b.lit * CLOSED
        };
    }
    if b.home {
        b.lit * home_lights(minute)
    } else {
        b.lit
    }
}

/// A building as drawn: a rectangle along (ux, uz) `w` long and `d` deep round (cx, cz), its walls from `base` to `top`,
/// its roof `rise` over them.
#[derive(Clone, Debug, PartialEq)]
pub struct TownBuilding {
    pub roof: RoofKind,
    pub cx: f64,
    pub cz: f64,
    pub ux: f64,
    pub uz: f64,
    pub w: f64,
    pub d: f64,
    pub base: f64,
    pub top: f64,
    pub rise: f64,
    /// sRGB, 0..1: as its walls and roof show from far off.
    pub wall: [f64; 3],
    pub roof_color: [f64; 3],
    /// A lot's building closed: the colours painted on its textured walls and roof near (`wall`, `roof`).
    pub paint: Option<([f64; 3], [f64; 3])>,
    pub church: bool,
    pub floor: f64,
    pub style: f64,
    pub lit: f64,
    pub now: Option<f64>,
    pub home: bool,
    pub hours: Option<Hours>,
    pub flats: bool,
    pub seed: f64,
    pub accent: f64,
    pub chunk: Option<f64>,
    pub tower_end: Option<f64>,
}

/// A far lot's house as the street has it (`TownStreet::town_houses`) and how it looks (`HousePlanner::far_look`).
#[derive(Clone, Debug, PartialEq)]
pub struct TownLotHouse {
    pub id: f64,
    pub chunk: f64,
    pub r#box: [f64; 4],
    pub storeys: f64,
    pub wall: String,
    pub roof: String,
    pub shape: RoofKind,
    pub parts: Vec<FarPart>,
    pub pad: f64,
    pub look: Option<LotLook>,
    pub hours: Option<Hours>,
    pub flats: bool,
    pub tower_end: Option<f64>,
}

fn hex(h: &str) -> [f64; 3] {
    let v = js::to_int32(js::parse_int(h.get(1..).unwrap_or(""), 16));
    [
        ((v >> 16) & 255) as f64 / 255.0,
        ((v >> 8) & 255) as f64 / 255.0,
        (v & 255) as f64 / 255.0,
    ]
}

/// sRGB 0..1 as a hex colour.
pub(crate) fn hex_of(c: &[f64]) -> String {
    let mut s = String::from("#");
    for v in c {
        s.push_str(&format!(
            "{:02x}",
            js::round(f64::min(1.0, f64::max(0.0, *v)) * 255.0) as u32
        ));
    }
    s
}

fn imul(a: i32, b: u32) -> i32 {
    js::imul(a, b as i32)
}

/// A number from 0 to 1 for integers `a`, `b` (stable: a building's variation).
fn hash2(a: f64, b: f64) -> f64 {
    let mut h = imul(js::to_int32(a) ^ 0x9e3779b9u32 as i32, 0x85ebca6b)
        ^ imul(js::to_int32(b + 0x632be5ab as f64), 0xc2b2ae35);
    h = imul(h ^ ((h as u32) >> 15) as i32, 0x2c1b3c6d);
    h ^= ((h as u32) >> 13) as i32;
    h as u32 as f64 / 4294967296.0
}

/// `c` a little lighter or darker and warmer or cooler by `t` and `s` (0..1 each).
fn vary(c: [f64; 3], t: f64, s: f64, amount: f64) -> [f64; 3] {
    let k = 1.0 + (t - 0.5) * 2.0 * amount;
    let warm = (s - 0.5) * amount * 0.5;
    let cl = |v: f64| f64::min(1.0, f64::max(0.0, v));
    [cl(c[0] * k + warm), cl(c[1] * k), cl(c[2] * k - warm)]
}

/// A number of a building's own, from its footprint's corners.
fn footprint_seed(poly: &[[f64; 2]]) -> f64 {
    let mut h = 0x811c9dc5u32 as i32;
    for [x, z] in poly {
        h = imul(
            imul(h ^ js::to_int32(js::round(x * 100.0)), 16777619)
                ^ js::to_int32(js::round(z * 100.0)),
            16777619,
        );
    }
    (h as u32 % 1_000_003) as f64
}

/// A number from 0 to 1 for `a`, `b`, `c` (stable: a building's dressing).
pub fn h(a: f64, b: f64, c: f64) -> f64 {
    let mut x = imul(js::to_int32(a) ^ 0x9e3779b9u32 as i32, 0x85ebca6b)
        ^ imul(js::to_int32(b).wrapping_add(0x632be5ab), 0xc2b2ae35)
        ^ imul(js::to_int32(c).wrapping_add(0x27d4eb2f), 0x165667b1);
    x = imul(x ^ ((x as u32) >> 15) as i32, 0x2c1b3c6d);
    x ^= ((x as u32) >> 13) as i32;
    x as u32 as f64 / 4294967296.0
}

fn paler(c: &[f64], t: f64) -> String {
    hex_of(&c.iter().map(|v| v + (1.0 - v) * t).collect::<Vec<_>>())
}

fn brickish(c: &[f64]) -> bool {
    let lum = 0.299 * c[0] + 0.587 * c[1] + 0.114 * c[2];
    c[0] - c[2] > 0.3 && lum < 0.6
}

/// A wall's finish as dressed near.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Finish {
    Stone,
    Brick,
    Siding,
    Plaster,
}
impl Finish {
    pub fn material(self) -> &'static str {
        match self {
            Finish::Stone => m::STONE,
            Finish::Brick => m::BRICK,
            Finish::Siding => m::SIDING,
            Finish::Plaster => m::PLASTER,
        }
    }
}

/// A lot's building's walls as dressed near, its palette's `wall` (sRGB 0..1) painted on them.
pub fn wall_finish(u: BuildingUse, wall: &[f64]) -> (Finish, String) {
    if u == BuildingUse::Church {
        return (Finish::Stone, paler(wall, 0.35));
    }
    if brickish(wall) {
        return (Finish::Brick, paler(wall, 0.82));
    }
    (
        if matches!(u, BuildingUse::Farm | BuildingUse::Workshop) {
            Finish::Siding
        } else {
            Finish::Plaster
        },
        hex_of(wall),
    )
}

/// A church's tower, in its own frame: from `x0` along it, `tw` square; its top and its spire's tip (m).
pub struct Tower {
    pub x0: f64,
    pub tw: f64,
    pub top: f64,
    pub tip: f64,
}

/// At `t.tower_end` (over its door), else at the end its seed picks.
pub fn church_tower(t: &TownBuilding) -> Tower {
    let (w, d) = (t.w / 2.0, t.d / 2.0);
    let tw = f64::min(f64::min(2.0 * d * 0.55, 4.2), 2.0 * w * 0.4);
    let top = t.top + t.rise + 3.5;
    let e = t.tower_end.unwrap_or(if h(t.seed, 29.0, 0.0) < 0.5 {
        -1.0
    } else {
        1.0
    });
    Tower {
        x0: if e < 0.0 { -w } else { w - tw },
        tw,
        top,
        tip: top + tw * 1.6,
    }
}

/// Church `t`'s tower far off: a box of its walls on its floor, the spire's unit roof on it.
pub fn tower_of(t: &TownBuilding) -> TownBuilding {
    let Tower { x0, tw, top, tip } = church_tower(t);
    let along = x0 + tw / 2.0;
    TownBuilding {
        roof: RoofKind::Spire,
        cx: t.cx + t.ux * along,
        cz: t.cz + t.uz * along,
        w: tw,
        d: tw,
        top,
        rise: tip - top,
        style: TownStyle::NONE,
        lit: 0.0,
        church: false,
        ..t.clone()
    }
}

/// The most storeys a building has: the world's (`build.storeys` in the content).
pub const MOST_STOREYS: f64 = 3.0;

/// A lot's building closed.
pub fn lot_look_building(
    r#box: [f64; 4],
    look: &LotLook,
    storeys: f64,
    pad: f64,
    ground: &dyn Fn(f64, f64) -> f64,
    hours: Option<&Hours>,
    flats: bool,
) -> TownBuilding {
    let [x0, z0, x1, z1] = r#box;
    let poly = [[x0, z0], [x0, z1], [x1, z1], [x1, z0]];
    let index = footprint_seed(&poly);
    let along = x1 - x0 > z1 - z0;
    let (ux, uz) = if along { (1.0, 0.0) } else { (0.0, 1.0) };
    let w = f64::max(1.0, if along { x1 - x0 } else { z1 - z0 });
    let d = f64::max(1.0, if along { z1 - z0 } else { x1 - x0 });
    let (cx, cz) = ((x0 + x1) / 2.0, (z0 + z1) / 2.0);
    let mut lowest = f64::INFINITY;
    for [x, z] in poly {
        lowest = f64::min(lowest, ground(x, z));
    }
    let floor = pad;
    let base = f64::min(floor, lowest) - SINK;
    let real = f64::max(1.0, f64::min(MOST_STOREYS, js::round(storeys)));
    let top = floor + real * STOREY;
    let roof: RoofKind = look.roof.into();
    let rise = match roof {
        RoofKind::Flat => PARAPET,
        RoofKind::Mansard => f64::min(MANSARD_RISE, d * 0.4),
        _ => (d / 2.0) * PITCH,
    };
    let t = hash2(index, look.look);
    let s = hash2(look.look, index + 7.0);
    let n = PALETTE.len() as f64;
    let (mut wall_hex, mut roof_hex) = PALETTE[(((look.look % n) + n) % n) as usize];
    if look.use_ == BuildingUse::Church {
        (wall_hex, roof_hex) = CHURCH;
    }
    let mut roof_color = hex(roof_hex).map(|c| c * ROOF_TONE);
    if roof == RoofKind::Flat {
        let g = hex(FLAT_ROOF);
        let r = hex(roof_hex);
        roof_color = [
            g[0] * 0.8 + r[0] * 0.2,
            g[1] * 0.8 + r[1] * 0.2,
            g[2] * 0.8 + r[2] * 0.2,
        ];
    }
    let (style_, lit) = style(look.use_);
    let home = is_home(look.use_);
    let paint = (vary(hex(wall_hex), t, s, 0.07), vary(roof_color, s, t, 0.1));
    let (finish, colour) = wall_finish(look.use_, &paint.0);
    TownBuilding {
        roof,
        cx,
        cz,
        ux,
        uz,
        w,
        d,
        base,
        top,
        rise,
        wall: hex(&as_drawn(&colour, finish.material(), None)),
        roof_color: hex(&as_drawn(&hex_of(&paint.1), m::ROOF, None)),
        paint: Some(paint),
        church: look.use_ == BuildingUse::Church,
        floor,
        style: style_,
        lit,
        now: None,
        home,
        hours: hours.cloned(),
        flats: flats && !home && real > 1.0,
        seed: hash2(index * 31.0 + 5.0, real),
        accent: hash2(index * 17.0 + 3.0, look.look),
        chunk: None,
        tower_end: None,
    }
}

/// Building `t` as a plain box and its roof into `geo`, in its colours (the street's far LOD of a lot with a look).
pub fn far_building(geo: &mut Geo, t: &TownBuilding) {
    let mut g = Geo::new();
    let (w, d) = (t.w / 2.0, t.d / 2.0);
    let wall = hex_of(&t.wall);
    let roof = hex_of(&t.roof_color);
    let (top, rise) = (t.top, t.rise);
    g.color(&wall, FINISH)
        .r#box(-w, t.base, -d, w, top, d, "ny py", false);
    match t.roof {
        RoofKind::Flat => {
            g.color(&wall, FINISH)
                .r#box(-w, top, -d, w, top + rise, d, "ny py", false);
            g.color(&roof, FINISH).poly(
                &[
                    [-w, top + rise, -d],
                    [w, top + rise, -d],
                    [w, top + rise, d],
                    [-w, top + rise, d],
                ],
                [0.0, 1.0, 0.0],
                None,
                None,
                None,
            );
        }
        RoofKind::Spire => {
            let (ex, ez) = (w + EAVE * t.w, d + EAVE * t.d);
            g.color(&roof, FINISH);
            for (a, b) in [
                ([-ex, -ez], [ex, -ez]),
                ([ex, -ez], [ex, ez]),
                ([ex, ez], [-ex, ez]),
                ([-ex, ez], [-ex, -ez]),
            ] {
                let q: [V3; 3] = [[a[0], top, a[1]], [b[0], top, b[1]], [0.0, top + rise, 0.0]];
                g.poly(
                    &q,
                    facing(q[0], q[1], q[2], [a[0] + b[0], 1.0, a[1] + b[1]]),
                    None,
                    None,
                    None,
                );
            }
        }
        _ => {
            let (ex, ez) = (w + EAVE * t.w, d + EAVE * t.d);
            let r = match t.roof {
                RoofKind::Gable => ex,
                RoofKind::Hip => HIP_RIDGE * t.w,
                _ => HIP_RIDGE * 0.6 * t.w,
            };
            let y = top + rise;
            g.color(&roof, FINISH);
            for s in [-1.0, 1.0] {
                let q: [V3; 4] = [
                    [-ex, top, s * ez],
                    [ex, top, s * ez],
                    [r, y, 0.0],
                    [-r, y, 0.0],
                ];
                g.poly(
                    &q,
                    facing(q[0], q[1], q[2], [0.0, 1.0, s]),
                    None,
                    None,
                    None,
                );
            }
            for s in [-1.0, 1.0] {
                if t.roof == RoofKind::Gable {
                    g.color(&wall, FINISH).poly(
                        &[[s * w, top, -d], [s * w, top, d], [s * w, y, 0.0]],
                        [s, 0.0, 0.0],
                        None,
                        None,
                        None,
                    );
                    continue;
                }
                let q: [V3; 3] = [[s * ex, top, -ez], [s * ex, top, ez], [s * r, y, 0.0]];
                g.color(&roof, FINISH).poly(
                    &q,
                    facing(q[0], q[1], q[2], [s, 1.0, 0.0]),
                    None,
                    None,
                    None,
                );
            }
        }
    }
    geo.merge(g.place(t.ux, t.uz, t.cx, 0.0, t.cz), 0.0);
    if t.church {
        far_building(geo, &tower_of(t));
    }
}

/// The share of a lot's house's windows lit at night while someone is up in it.
const LOT_LIT: f64 = 0.5;

/// A far lot's house as drawn. `up`: someone is up in it.
pub fn lot_building(
    house: &TownLotHouse,
    ground: &dyn Fn(f64, f64) -> f64,
    up: bool,
) -> Vec<TownBuilding> {
    if let Some(look) = &house.look {
        let t = TownBuilding {
            chunk: Some(house.chunk),
            tower_end: house.tower_end,
            ..lot_look_building(
                house.r#box,
                look,
                house.storeys,
                house.pad,
                ground,
                house.hours.as_ref(),
                house.flats,
            )
        };
        return if t.church {
            let tower = tower_of(&t);
            vec![t, tower]
        } else {
            vec![t]
        };
    }
    house
        .parts
        .iter()
        .map(|p| {
            let [x0, z0, x1, z1] = p.r#box;
            let along = x1 - x0 >= z1 - z0;
            let (w, d) = if along {
                (x1 - x0, z1 - z0)
            } else {
                (z1 - z0, x1 - x0)
            };
            let lowest = f64::min(
                f64::min(ground(x0, z0), ground(x1, z0)),
                f64::min(ground(x1, z1), ground(x0, z1)),
            );
            let floor = house.pad + p.from;
            TownBuilding {
                roof: house.shape,
                cx: (x0 + x1) / 2.0,
                cz: (z0 + z1) / 2.0,
                ux: if along { 1.0 } else { 0.0 },
                uz: if along { 0.0 } else { 1.0 },
                w,
                d,
                base: if p.from > 0.0 {
                    floor
                } else {
                    f64::min(house.pad, lowest) - SINK
                },
                top: house.pad + p.to,
                rise: if house.shape == RoofKind::Flat {
                    0.25
                } else {
                    p.rise
                },
                wall: hex(p.wall.as_deref().unwrap_or(&house.wall)),
                roof_color: hex(&house.roof),
                paint: None,
                church: false,
                floor,
                style: if p.wall.is_some() {
                    TownStyle::NONE
                } else {
                    TownStyle::HOUSE
                },
                lit: if up && p.wall.is_none() { LOT_LIT } else { 0.0 },
                now: None,
                home: false,
                hours: None,
                flats: false,
                seed: hash2(house.id, 11.0),
                accent: 0.0,
                chunk: None,
                tower_end: None,
            }
        })
        .collect()
}

/// A far lot's house's windows lit at night or not as someone is up in it or not, in place.
pub fn lot_up(parts: &mut [TownBuilding], up: bool) {
    for b in parts {
        if b.style == TownStyle::HOUSE {
            b.lit = if up { LOT_LIT } else { 0.0 };
        }
    }
}

// ---- the unit meshes ------------------------------------------------------------------------

/// Vertex colour of a wall part (red 1) or a roof part (red 0), toned by `tone` (green; sRGB).
fn part(wall: bool, tone: f64) -> String {
    format!(
        "#{}{:02x}00",
        if wall { "FF" } else { "00" },
        js::round(tone * 255.0) as u32
    )
}
/// The plain finish's rough, not metal (`farHouse`'s).
pub const FINISH: f64 = 0.4;
/// A roof's overhang (unit: a share of the footprint's side).
pub const EAVE: f64 = 0.035;
const HIP_RIDGE: f64 = 0.2;
pub const MANSARD_IN: f64 = 0.08;
pub const MANSARD_BREAK: f64 = 0.72;

/// The unit meshes: walls, then each roof in `ROOFS`' order (a footprint from -0.5 to 0.5 in x and z, 0 to 1 up).
pub struct UnitMeshes {
    pub walls: Geo,
    pub gable: Geo,
    pub hip: Geo,
    pub flat: Geo,
    pub mansard: Geo,
    pub spire: Geo,
}

impl UnitMeshes {
    pub fn roof(&self, r: RoofKind) -> &Geo {
        match r {
            RoofKind::Gable => &self.gable,
            RoofKind::Hip => &self.hip,
            RoofKind::Flat => &self.flat,
            RoofKind::Mansard => &self.mansard,
            RoofKind::Spire => &self.spire,
        }
    }
}

pub fn unit_meshes() -> UnitMeshes {
    let none = None;
    let mut walls = Geo::new();
    walls
        .color(&part(true, 1.0), FINISH)
        .r#box(-0.5, 0.0, -0.5, 0.5, 1.0, 0.5, "ny py", false);
    let e = 0.5 + EAVE;
    let mut gable = Geo::new();
    gable.color(&part(false, 1.0), FINISH);
    for s in [-1.0, 1.0] {
        let q: [V3; 4] = [
            [-e, 0.0, s * e],
            [e, 0.0, s * e],
            [e, 1.0, 0.0],
            [-e, 1.0, 0.0],
        ];
        gable.poly(
            &q,
            facing(q[0], q[1], q[2], [0.0, 1.0, s]),
            none,
            None,
            None,
        );
    }
    gable.color(&part(true, 0.97), FINISH);
    for s in [-1.0, 1.0] {
        gable.poly(
            &[
                [s * 0.5, 0.0, -0.5],
                [s * 0.5, 0.0, 0.5],
                [s * 0.5, 1.0, 0.0],
            ],
            [s, 0.0, 0.0],
            none,
            None,
            None,
        );
    }
    let mut hip = Geo::new();
    hip.color(&part(false, 1.0), FINISH);
    for s in [-1.0, 1.0] {
        let q: [V3; 4] = [
            [-e, 0.0, s * e],
            [e, 0.0, s * e],
            [HIP_RIDGE, 1.0, 0.0],
            [-HIP_RIDGE, 1.0, 0.0],
        ];
        hip.poly(
            &q,
            facing(q[0], q[1], q[2], [0.0, 1.0, s]),
            none,
            None,
            None,
        );
    }
    hip.color(&part(false, 0.93), FINISH);
    for s in [-1.0, 1.0] {
        let q: [V3; 3] = [[s * e, 0.0, -e], [s * e, 0.0, e], [s * HIP_RIDGE, 1.0, 0.0]];
        hip.poly(
            &q,
            facing(q[0], q[1], q[2], [s, 1.0, 0.0]),
            none,
            None,
            None,
        );
    }
    let mut flat = Geo::new();
    let t = 0.025;
    let up = [0.0, 1.0, 0.0];
    flat.color(&part(true, 1.0), FINISH)
        .r#box(-0.5, 0.0, -0.5, 0.5, 1.0, 0.5, "ny py", false);
    flat.color(&part(true, 0.9), FINISH);
    flat.poly(
        &[
            [-0.5, 1.0, -0.5],
            [0.5, 1.0, -0.5],
            [0.5, 1.0, -0.5 + t],
            [-0.5, 1.0, -0.5 + t],
        ],
        up,
        none,
        None,
        None,
    );
    flat.poly(
        &[
            [-0.5, 1.0, 0.5 - t],
            [0.5, 1.0, 0.5 - t],
            [0.5, 1.0, 0.5],
            [-0.5, 1.0, 0.5],
        ],
        up,
        none,
        None,
        None,
    );
    flat.poly(
        &[
            [-0.5, 1.0, -0.5],
            [-0.5 + t, 1.0, -0.5],
            [-0.5 + t, 1.0, 0.5],
            [-0.5, 1.0, 0.5],
        ],
        up,
        none,
        None,
        None,
    );
    flat.poly(
        &[
            [0.5 - t, 1.0, -0.5],
            [0.5, 1.0, -0.5],
            [0.5, 1.0, 0.5],
            [0.5 - t, 1.0, 0.5],
        ],
        up,
        none,
        None,
        None,
    );
    flat.color(&part(true, 0.75), FINISH);
    let i = 0.5 - t;
    flat.r#box(-i, 0.4, -i, i, 1.0, i, "ny py", false).poly(
        &[[-i, 0.4, -i], [i, 0.4, -i], [i, 1.0, -i], [-i, 1.0, -i]],
        [0.0, 0.0, 1.0],
        none,
        None,
        None,
    );
    let faces: [(V3, [V3; 4]); 4] = [
        (
            [0.0, 0.0, 1.0],
            [[-i, 0.4, -i], [i, 0.4, -i], [i, 1.0, -i], [-i, 1.0, -i]],
        ),
        (
            [0.0, 0.0, -1.0],
            [[-i, 0.4, i], [i, 0.4, i], [i, 1.0, i], [-i, 1.0, i]],
        ),
        (
            [1.0, 0.0, 0.0],
            [[-i, 0.4, -i], [-i, 0.4, i], [-i, 1.0, i], [-i, 1.0, -i]],
        ),
        (
            [-1.0, 0.0, 0.0],
            [[i, 0.4, -i], [i, 0.4, i], [i, 1.0, i], [i, 1.0, -i]],
        ),
    ];
    for (n, q) in faces {
        flat.poly(&q, n, none, None, None);
    }
    flat.color(&part(false, 1.0), FINISH).poly(
        &[[-i, 0.4, -i], [i, 0.4, -i], [i, 0.4, i], [-i, 0.4, i]],
        up,
        none,
        None,
        None,
    );
    let mut mansard = Geo::new();
    mansard.color(&part(false, 0.95), FINISH);
    let b = 0.5 - MANSARD_IN;
    let y = MANSARD_BREAK;
    for s in [-1.0, 1.0] {
        let qz: [V3; 4] = [
            [-e, 0.0, s * e],
            [e, 0.0, s * e],
            [b, y, s * b],
            [-b, y, s * b],
        ];
        mansard.poly(
            &qz,
            facing(qz[0], qz[1], qz[2], [0.0, 0.4, s]),
            none,
            None,
            None,
        );
        let qx: [V3; 4] = [
            [s * e, 0.0, -e],
            [s * e, 0.0, e],
            [s * b, y, b],
            [s * b, y, -b],
        ];
        mansard.poly(
            &qx,
            facing(qx[0], qx[1], qx[2], [s, 0.4, 0.0]),
            none,
            None,
            None,
        );
    }
    mansard.color(&part(false, 1.0), FINISH);
    for s in [-1.0, 1.0] {
        let q: [V3; 4] = [
            [-b, y, s * b],
            [b, y, s * b],
            [HIP_RIDGE * 0.6, 1.0, 0.0],
            [-HIP_RIDGE * 0.6, 1.0, 0.0],
        ];
        mansard.poly(
            &q,
            facing(q[0], q[1], q[2], [0.0, 1.0, s]),
            none,
            None,
            None,
        );
        let r: [V3; 3] = [
            [s * b, y, -b],
            [s * b, y, b],
            [s * HIP_RIDGE * 0.6, 1.0, 0.0],
        ];
        mansard.poly(
            &r,
            facing(r[0], r[1], r[2], [s, 1.0, 0.0]),
            none,
            None,
            None,
        );
    }
    let mut spire = Geo::new();
    spire.color(&part(false, 1.0), FINISH);
    for (a, b) in [
        ([-e, -e], [e, -e]),
        ([e, -e], [e, e]),
        ([e, e], [-e, e]),
        ([-e, e], [-e, -e]),
    ] {
        let q: [V3; 3] = [[a[0], 0.0, a[1]], [b[0], 0.0, b[1]], [0.0, 1.0, 0.0]];
        spire.poly(
            &q,
            facing(q[0], q[1], q[2], [a[0] + b[0], 1.0, a[1] + b[1]]),
            none,
            None,
            None,
        );
    }
    UnitMeshes {
        walls,
        gable,
        hip,
        flat,
        mansard,
        spire,
    }
}
