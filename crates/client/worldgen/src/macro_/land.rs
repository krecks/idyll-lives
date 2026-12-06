//! A place's land before and after its town (macro.ts `planned`, `bareDraft`, `fillFrom`, `dryLand`, `settleTown`,
//! `townCover`, the river, `reliefOf`, `heightsOf`, `mirrored`, `sideOf`, `islandSea`, `across`).

use std::f64::consts::PI;

use client_base::content_index::Content;
use client_base::js;
use client_base::noise::{between, clamp01, fbm, mulberry32};
use client_base::pmath;
use client_base::protocol_town::{LandSize, Relief, WaterSide, WorldSize, WorldZone, ZoneKind};

use crate::country_cells::{CELL, Cells};
use crate::land::{COVER, COVER_CELL, LAND_CELL, Land, NONE, cover_span};
use crate::land_edit::{APRON, BuiltLand, Protection};
use crate::land_follow::{seed_bare, smooth_heights};
use crate::land_masks::{outlines, rasterize, rle};
use crate::open_draft::{
    DraftHeights, LandPlan, LandSide, OpenWorldDraft, PlanLake, PlanPond, PlanRiver,
};
use crate::roads::{Box, Pt, dist, inside, round2};
use crate::town_types::{NeighbourhoodDraft, Rect, WorldInfo};
use crate::world::{
    RoadLayout, WaterKind, WorldSpec, land_size, place_of, world_name, world_tagline,
};

use super::pieces::rect;
use super::{BRIDGE_IN, EDGE, LOOK, MASSIF, xor_seed};

/// The mountains rise this far from the valley, the shore, the lake (m), past this much of it flat (m); the low-z
/// side to this share of their height.
pub(super) const MASSIF_RISE: f64 = 260.0;
pub(super) const MASSIF_FLAT: f64 = 70.0;
pub(super) const MASSIF_NEAR: f64 = 0.45;
/// The size of world (m) a lake is drawn for: in a smaller one, smaller in proportion.
pub(super) const LAKE_WORLD: f64 = 992.0;
/// Streams of their own for a river's course and its bridges.
pub(super) const RIVER: i32 = 0x72697672;
/// A river's width (m), how far its meanders swing (m), how far its mountains stand back from it (m).
const RIVER_WIDTH: [f64; 2] = [14.0, 22.0];
const MEANDER: [f64; 2] = [70.0, 110.0];
pub(super) const RIVER_FLAT: f64 = 90.0;
/// An island's coast: a rounded square, its points round it.
pub(super) const ISLAND: f64 = 0.44;
pub(super) const COAST_POINTS: usize = 180;
/// A stream of its own for a place's land plan.
const PLAN: i32 = 0x706c616e;
/// The main town a land is planned for (`SITE_BOX`), by the land's size; the middle of a town (`SITE_CORE`).
fn site_box(size: LandSize) -> Box {
    match size {
        LandSize::Small => Box { w: 300.0, d: 240.0 },
        LandSize::Medium => Box { w: 390.0, d: 320.0 },
        LandSize::Large => Box { w: 430.0, d: 350.0 },
    }
}
const SITE_CORE: Box = Box { w: 200.0, d: 160.0 };
const SITE_LOOK: f64 = 0.12;
const SITE_STEP: f64 = 16.0;
const SITE_SHORE: f64 = 110.0;
const SITE_STEEP: f64 = 1200.0;
const SITE_HIGH: f64 = 2.0;
const POND_NEAR: f64 = 330.0;
const POND_STEEP: f64 = 0.1;
const POND_CLEAR: f64 = 50.0;
const POND_APART: f64 = 80.0;
/// The ground round what is built rises back to a shaped land's own height over this far (m) past the flat apron.
const GRADE_RISE: f64 = 40.0;
/// A bank kept this far over the water beside it (cm) where the grading lowers the land.
const GRADE_BANK: f64 = 25.0;
/// The relief's cells (m).
const RELIEF: f64 = 16.0;
/// The share of the built cells lower than the level the towns are built at (`heightsOf`).
const BUILT_LOW: f64 = 0.05;

pub(super) fn range(rand: &mut dyn FnMut() -> f64, lo: f64, hi: f64) -> f64 {
    lo + (hi - lo) * rand()
}

/// `land.height[i] += v` (a Float32Array).
pub(super) fn add_height(land: &mut Cells, i: usize, v: f64) {
    land.height[i] = (land.height[i] as f64 + v) as f32;
}

/// A place's mountains raised as `m` says (see the TS's `raise`).
pub(super) fn raise(land: &mut Cells, massif: f64, d: f64, m: &dyn Fn(f64, f64) -> f64) {
    for i in 0..land.gw * land.gd {
        let [x, z] = land.centre(i);
        let v = massif
            * pmath::pow(clamp01(m(x, z)), 1.4)
            * (MASSIF_NEAR + (1.0 - MASSIF_NEAR) * clamp01(z / (0.6 * d)));
        add_height(land, i, v);
    }
}

/// The valley's middle line (z at x) between the massif's mountains.
pub(super) fn valley_z(x: f64, d: f64, nseed: f64) -> f64 {
    d / 2.0 + (fbm(x / 420.0, 3.7, nseed + 3.0, 3, 0.0) - 0.47) * 260.0
}

/// An island's coast round a `w` × `d` world.
pub(super) fn coast_of(w: f64, d: f64, nseed: f64) -> Vec<Pt> {
    let (ax, az) = (ISLAND * w, ISLAND * d);
    (0..COAST_POINTS)
        .map(|k| {
            let a = (k as f64 / COAST_POINTS as f64) * PI * 2.0;
            let (c, s) = (pmath::cos(a), pmath::sin(a));
            let r0 = 1.0
                / pmath::cbrt(pmath::pow((c / ax).abs(), 3.0) + pmath::pow((s / az).abs(), 3.0));
            let r = r0
                * (1.0
                    + (fbm(
                        (w / 2.0 + c * r0) / 140.0,
                        (d / 2.0 + s * r0) / 140.0,
                        nseed + 23.0,
                        3,
                        0.0,
                    ) - 0.47)
                        * 0.14);
            [round2(w / 2.0 + c * r), round2(d / 2.0 + s * r)]
        })
        .collect()
}

/// The island's mountains' rule (`raise`'s `m`).
pub(super) fn island_rise(x: f64, z: f64, w: f64, d: f64) -> f64 {
    let (ax, az) = (ISLAND * w, ISLAND * d);
    (0.75
        - pmath::cbrt(
            pmath::pow(((x - w / 2.0) / ax).abs(), 3.0)
                + pmath::pow(((z - d / 2.0) / az).abs(), 3.0),
        ))
        / 0.45
}

/// The lake's water rule at a cell's middle.
pub(super) fn lake_wet(x: f64, z: f64, at: Pt, rx: f64, rz: f64, nseed: f64) -> bool {
    pmath::pow((x - at[0]) / rx, 2.0) + pmath::pow((z - at[1]) / rz, 2.0)
        < 1.0 + (fbm(x / 90.0, z / 90.0, nseed + 6.0, 3, 0.0) - 0.47) * 0.7
}

/// The lake's mountains' rule.
pub(super) fn lake_rise(x: f64, z: f64, at: Pt, rx: f64, rz: f64) -> f64 {
    ((pmath::hypot((x - at[0]) / rx, (z - at[1]) / rz) - 1.9) * rx.min(rz)) / 200.0
}

/// The sea's shore (z from the water's edge, m) at x.
pub(super) fn shore_of(x: f64, deep: f64, nseed: f64) -> f64 {
    deep + (fbm(x / 160.0, 9.1, nseed + 5.0, 3, 0.0) - 0.47) * 90.0
}

/// The first wet z going from `from` towards `dir` across x0..x1 (the shore nearest the town).
pub(super) fn shore_at(land: &Cells, x0: f64, x1: f64, dir: f64, from: f64) -> f64 {
    let (w, d) = (land.w, land.d);
    let mut best = if dir > 0.0 {
        f64::INFINITY
    } else {
        f64::NEG_INFINITY
    };
    let mut x = x0.max(0.0);
    while x <= x1.min(w - 1.0) {
        let mut z = from;
        while z >= 0.0 && z < d {
            if land.water[land.cell(x, z)] != 0 {
                best = if dir > 0.0 { best.min(z) } else { best.max(z) };
                break;
            }
            z += dir * CELL;
        }
        x += CELL;
    }
    best
}

/// A river across a world (`riverOf`): its course and its outline.
#[derive(Clone, Debug)]
pub struct River {
    plan: PlanRiver,
    w: f64,
    nseed: f64,
    /// Its outline, a water zone (on past the world's edges).
    pub poly: Vec<Pt>,
}

impl River {
    /// The river a course makes across a world `w` m wide (`nseed`: the world's noise).
    pub fn of(plan: PlanRiver, w: f64, nseed: f64) -> River {
        let mut r = River {
            plan,
            w,
            nseed,
            poly: Vec::new(),
        };
        let mut xs: Vec<f64> = Vec::new();
        let mut x = -60.0;
        while x <= w + 60.0 {
            xs.push(x);
            x += 4.0;
        }
        let mut poly: Vec<Pt> = xs
            .iter()
            .map(|&x| [x, round2(r.z(x) - r.half(x))])
            .collect();
        poly.extend(xs.iter().rev().map(|&x| [x, round2(r.z(x) + r.half(x))]));
        r.poly = poly;
        r
    }

    fn calm(&self, x: f64) -> f64 {
        let reach = self.plan.reach;
        let t = f64::min(
            1.0,
            (reach[0] - 60.0 - x).max(x - reach[1] - 60.0).max(0.0) / 120.0,
        );
        0.2 + 0.8 * t * t * (3.0 - 2.0 * t)
    }

    /// Its middle line's z at x.
    pub fn z(&self, x: f64) -> f64 {
        let p = &self.plan;
        p.c + p.tilt * (x - self.w / 2.0)
            + (fbm(x / 260.0, p.k, self.nseed + 21.0, 3, 0.0) - 0.5) * 2.5 * p.amp * self.calm(x)
    }

    fn width(&self, x: f64) -> f64 {
        let k = self.plan.k;
        RIVER_WIDTH[0]
            + (RIVER_WIDTH[1] - RIVER_WIDTH[0])
                * f64::min(
                    1.0,
                    (fbm(x / 120.0, k + 3.0, self.nseed + 22.0, 2, 0.0) * 1.6 - 0.3).max(0.0),
                )
    }

    /// Its half-width at x (m, along z: wider where it runs slantwise).
    pub fn half(&self, x: f64) -> f64 {
        (self.width(x) / 2.0) * pmath::hypot(1.0, (self.z(x + 1.0) - self.z(x - 1.0)) / 2.0)
    }
}

/// A river's course as drawn from `rand` (but its calm reach): its middle near the world's (within `middle`), its
/// tilt, its meanders' swing and their noise's offset.
pub(super) fn river_drawn(
    rand: &mut dyn FnMut() -> f64,
    d: f64,
    middle: [f64; 2],
    reach: [f64; 2],
) -> PlanRiver {
    let c = middle[0].max(middle[1].min(d / 2.0 + range(rand, -0.04, 0.04) * d));
    let tilt = range(rand, -0.05, 0.05);
    let amp = range(rand, MEANDER[0], MEANDER[1]);
    let k = rand() * 50.0;
    PlanRiver {
        c,
        tilt,
        amp,
        k,
        reach,
    }
}

/// Across `river` from `p`, square to its course: how far along that way the water begins and ends (m), the point
/// `BRIDGE_IN` m past its far bank, and the way on from there. None if the river is more than `max` m off.
pub(super) fn across(river: &River, p: Pt, max: f64) -> Option<([f64; 2], Pt, Pt)> {
    let toward = if river.z(p[0]) > p[1] { 1.0 } else { -1.0 };
    let t: Pt = [1.0, (river.z(p[0] + 4.0) - river.z(p[0] - 4.0)) / 8.0];
    let l = pmath::hypot(t[0], t[1]);
    let n: Pt = [(-t[1] / l) * toward, (t[0] / l) * toward];
    let (mut first, mut last) = (-1.0, -1.0);
    let mut d = 0.0;
    while d <= max + 80.0 {
        let q: Pt = [p[0] + n[0] * d, p[1] + n[1] * d];
        if (q[1] - river.z(q[0])).abs() < river.half(q[0]) {
            if first < 0.0 {
                first = d;
            }
            last = d;
        } else if first >= 0.0 {
            break;
        }
        if first < 0.0 && d > max {
            return None;
        }
        d += 0.5;
    }
    if first < 0.0 {
        return None;
    }
    let far: Pt = [
        round2(p[0] + n[0] * (last + BRIDGE_IN)),
        round2(p[1] + n[1] * (last + BRIDGE_IN)),
    ];
    Some(([first, last], far, n))
}

/// An island's sea: the world's square with the island's `coast` a hole in it, joined to it by a seam.
pub fn island_sea(coast: &[Pt], w: f64, d: f64) -> Vec<Pt> {
    let west = (0..coast.len()).fold(0, |k, i| if coast[i][0] < coast[k][0] { i } else { k });
    let seam: Pt = [0.0, coast[west][1]];
    let mut out = vec![seam, [0.0, 0.0], [w, 0.0], [w, d], [0.0, d], seam];
    out.extend_from_slice(&coast[west..]);
    out.extend_from_slice(&coast[..=west]);
    out
}

/// A place's land as `planned` makes it.
pub(super) struct Planned {
    pub plan: LandPlan,
    pub land: Cells,
    pub water_polys: Vec<Vec<Pt>>,
    pub woods: Vec<u8>,
    pub meadow: Vec<u8>,
    pub hills: Vec<u8>,
}

fn cells_of(land: &Cells, r: &Rect, each: &mut dyn FnMut(usize)) {
    let (gw, gd) = (land.gw as f64, land.gd as f64);
    let mut z = (r.z / CELL).floor().max(0.0);
    while z <= (gd - 1.0).min(((r.z + r.d) / CELL).floor()) {
        let mut x = (r.x / CELL).floor().max(0.0);
        while x <= (gw - 1.0).min(((r.x + r.w) / CELL).floor()) {
            each((z * gw + x) as usize);
            x += 1.0;
        }
        z += 1.0;
    }
}

/// The woods' noise per cell (a Float32Array), and the cut the most wooded `woods` share of the land is over.
pub(super) fn woods_noise(land: &Cells, nseed: f64, valley: bool, woods: f64) -> (Vec<f32>, f32) {
    let n = land.gw * land.gd;
    let noise: Vec<f32> = (0..n)
        .map(|i| {
            let [x, z] = land.centre(i);
            (fbm(x / 105.0, z / 105.0, nseed + 7.0, 4, 0.0)
                + if valley {
                    f64::min(0.25, land.height[i] as f64 / 400.0)
                } else {
                    0.0
                }) as f32
        })
        .collect();
    let mut sorted = noise.clone();
    sorted.sort_by(|a, b| b.total_cmp(a));
    let cut = sorted
        .get((woods * n as f64).floor() as usize)
        .copied()
        .unwrap_or(1.0);
    (noise, cut)
}

/// The height the `share` of the land's cells is below (`hillCut`).
pub(super) fn hill_cut(land: &Cells, valley: bool) -> f32 {
    let mut heights = land.height.clone();
    heights.sort_by(|a, b| a.total_cmp(b));
    heights[(heights.len() as f64 * if valley { 0.62 } else { 0.82 }).floor() as usize]
}

/// A place's land from `seed`, with no town on it (see the TS's `planned`).
pub(super) fn planned(spec: &WorldSpec, seed: f64) -> Planned {
    let size = spec
        .options
        .as_ref()
        .and_then(|o| o.size)
        .unwrap_or(LandSize::Medium);
    let w = land_size(size);
    let d = w;
    let mut land = Cells::new(w, d);
    let n = land.gw * land.gd;
    let (gw, gd) = (land.gw, land.gd);
    let nseed = (seed % 100000.0) + 17.0;
    let mut stream = mulberry32(xor_seed(seed, PLAN));
    let rand = &mut || stream.next();
    let valley = spec.massif.is_some();
    let massif = spec.massif.map_or(0.0, |m| {
        let mut r = mulberry32(xor_seed(seed, MASSIF));
        range(&mut || r.next(), m[0], m[1])
    });
    for i in 0..n {
        let [x, z] = land.centre(i);
        land.height[i] = (fbm(x / 230.0, z / 230.0, nseed, 4, 0.0) * spec.hills * 2.0) as f32;
    }
    let side = if rand() < 0.5 {
        LandSide::Zmin
    } else {
        LandSide::Zmax
    };
    let dir = if side == LandSide::Zmax { 1.0 } else { -1.0 };
    let bx = site_box(size);
    let spot_x = w / 2.0 + range(rand, -0.08, 0.08) * w;

    // ---- the water, and the mountains risen from it ----
    let mut lake: Option<PlanLake> = None;
    let mut river_plan: Option<PlanRiver> = None;
    let mut river: Option<River> = None;
    let mut coast: Vec<Pt> = Vec::new();
    match spec.water {
        WaterKind::Sea => {
            let deep = range(rand, 120.0, 160.0);
            for i in 0..n {
                let [x, z] = land.centre(i);
                let s = shore_of(x, deep, nseed);
                if if side == LandSide::Zmax {
                    z > d - s
                } else {
                    z < s
                } {
                    land.water[i] = 1;
                }
            }
            if valley {
                raise(&mut land, massif, d, &|x, z| {
                    let s = shore_of(x, deep, nseed);
                    ((if side == LandSide::Zmax {
                        d - s - z
                    } else {
                        z - s
                    }) - 160.0)
                        / MASSIF_RISE
                });
            }
        }
        WaterKind::Lake => {
            let mut at: Pt = [
                w / 2.0 + range(rand, -50.0, 50.0),
                d / 2.0 + range(rand, -40.0, 40.0),
            ];
            let rx = range(rand, 150.0, 185.0) * f64::min(1.0, w / LAKE_WORLD);
            let rz = range(rand, 95.0, 120.0) * f64::min(1.0, w / LAKE_WORLD);
            let room = EDGE / 2.0 + bx.d + 4.0 + rz * 1.4;
            at[1] = if side == LandSide::Zmin {
                at[1].min(d - room)
            } else {
                at[1].max(room)
            };
            for i in 0..n {
                let [x, z] = land.centre(i);
                if lake_wet(x, z, at, rx, rz, nseed) {
                    land.water[i] = 1;
                }
            }
            if valley {
                raise(&mut land, massif, d, &|x, z| lake_rise(x, z, at, rx, rz));
            }
            lake = Some(PlanLake {
                x: round2(at[0]),
                z: round2(at[1]),
                rx: round2(rx),
                rz: round2(rz),
            });
        }
        WaterKind::Island => {
            coast = coast_of(w, d, nseed);
            for i in 0..n {
                let [x, z] = land.centre(i);
                if !inside(&coast, x, z) {
                    land.water[i] = 1;
                }
            }
            if valley {
                raise(&mut land, massif, d, &|x, z| island_rise(x, z, w, d));
            }
        }
        WaterKind::Ponds => {
            if valley {
                raise(&mut land, massif, d, &|x, z| {
                    ((z - valley_z(x, d, nseed)).abs() - MASSIF_FLAT) / MASSIF_RISE
                });
            }
        }
        WaterKind::River => {
            let room = EDGE / 2.0 + bx.d + 40.0;
            let mut rr = mulberry32(xor_seed(seed, RIVER));
            let middle = if side == LandSide::Zmax {
                [room, d]
            } else {
                [0.0, d - room]
            };
            let p = river_drawn(
                &mut || rr.next(),
                d,
                middle,
                [round2(spot_x - bx.w / 2.0), round2(spot_x + bx.w / 2.0)],
            );
            river_plan = Some(p);
            let r = River::of(p, w, nseed);
            for i in 0..n {
                let [x, z] = land.centre(i);
                if (z - r.z(x)).abs() < r.half(x) + CELL / 2.0 {
                    land.water[i] = 1;
                }
            }
            if valley {
                raise(&mut land, massif, d, &|x, z| {
                    ((z - r.z(x)).abs() - RIVER_FLAT) / MASSIF_RISE
                });
            }
            river = Some(r);
        }
    }

    // ---- the main town's site ----
    let core = |c: Pt| {
        rect(
            c[0] - SITE_CORE.w / 2.0,
            c[1] - SITE_CORE.d / 2.0,
            SITE_CORE.w,
            SITE_CORE.d,
        )
    };
    let wet_in = |land: &Cells, r: &Rect| {
        let mut wet = false;
        cells_of(
            land,
            &rect(r.x - CELL, r.z - CELL, r.w + 2.0 * CELL, r.d + 2.0 * CELL),
            &mut |i| wet = wet || land.water[i] == 1,
        );
        wet
    };
    let steepness = |land: &Cells, r: &Rect| {
        let (mut sum, mut k) = (0.0, 0.0);
        cells_of(land, r, &mut |i| {
            sum += land.slope(i);
            k += 1.0;
        });
        if k != 0.0 { sum / k } else { 0.0 }
    };
    let by_water = matches!(
        spec.water,
        WaterKind::Sea | WaterKind::Lake | WaterKind::River | WaterKind::Island
    );
    let z_at = |land: &Cells, x: f64| -> Option<f64> {
        if by_water {
            let middle = match spec.water {
                WaterKind::Island | WaterKind::Sea => d / 2.0,
                WaterKind::Lake => lake.unwrap().z,
                _ => river.as_ref().unwrap().z(x),
            };
            let from = (d - 1.0)
                .min(
                    middle
                        - if spec.water == WaterKind::Island {
                            0.0
                        } else {
                            dir * 260.0
                        },
                )
                .max(0.0);
            let shore = shore_at(
                land,
                x - SITE_CORE.w / 2.0,
                x + SITE_CORE.w / 2.0,
                dir,
                from,
            );
            return Some(if shore.is_finite() {
                shore - dir * SITE_SHORE
            } else {
                d / 2.0
            });
        }
        if valley {
            Some(valley_z(x, d, nseed))
        } else {
            None
        }
    };
    let spot: Pt = [
        spot_x,
        z_at(&land, spot_x).unwrap_or_else(|| d / 2.0 + range(rand, -0.08, 0.08) * d),
    ];
    let (x0, x1) = (
        (EDGE + SITE_CORE.w / 2.0).max(spot_x - SITE_LOOK * w),
        (w - EDGE - SITE_CORE.w / 2.0).min(spot_x + SITE_LOOK * w),
    );
    let z_limit =
        |z: f64| (EDGE / 2.0 + SITE_CORE.d / 2.0).max((d - EDGE / 2.0 - SITE_CORE.d / 2.0).min(z));
    let mut best: Option<(Pt, f64)> = None;
    let mut x = x0;
    while x <= x1 {
        let zs: Vec<f64> = match z_at(&land, x) {
            None => (0..((2.0 * SITE_LOOK * d) / SITE_STEP).floor() as usize + 1)
                .map(|k| spot[1] - SITE_LOOK * d + k as f64 * SITE_STEP)
                .collect(),
            Some(z) => vec![z],
        };
        for z in zs {
            let p: Pt = [x, z_limit(z)];
            let r = core(p);
            if wet_in(&land, &r) {
                continue;
            }
            let score = steepness(&land, &r) * SITE_STEEP
                + dist(p, spot)
                + if valley {
                    land.at(p[0], p[1]) * SITE_HIGH
                } else {
                    0.0
                };
            if best.is_none_or(|b| score < b.1) {
                best = Some((p, score));
            }
        }
        x += SITE_STEP;
    }
    let site: Pt = match best {
        Some((p, _)) => [js::round(p[0]), js::round(p[1])],
        None => [js::round(spot[0]), js::round(z_limit(spot[1]))],
    };

    // ---- ponds, out in the countryside, clear of the site ----
    let mut ponds: Vec<PlanPond> = Vec::new();
    if spec.water == WaterKind::Ponds {
        let count = if spec.ponds[0] == spec.ponds[1] {
            spec.ponds[0]
        } else {
            between(&mut *rand, spec.ponds)
        };
        let (mut k, mut tries) = (0.0, 0);
        while k < count && tries < 200 {
            let r = range(rand, 14.0, 24.0);
            let c: Pt = [range(rand, 60.0, w - 60.0), range(rand, 60.0, d - 60.0)];
            let skip = ((c[0] - site[0]).abs() < bx.w / 2.0 + POND_CLEAR + r
                && (c[1] - site[1]).abs() < bx.d / 2.0 + POND_CLEAR + r)
                || (tries < 100 && dist(c, site) > POND_NEAR + bx.w.max(bx.d) / 2.0)
                || (tries < 150 && land.slope(land.cell(c[0], c[1])) > POND_STEEP)
                || ponds
                    .iter()
                    .any(|q| dist([q.x, q.z], c) < q.r + r + POND_APART);
            tries += 1;
            if skip {
                continue;
            }
            for i in 0..n {
                let [x, z] = land.centre(i);
                if dist([x, z], c)
                    < r * (0.85 + fbm(x / 20.0, z / 20.0, nseed + 8.0 + k, 2, 0.0) * 0.5)
                {
                    land.water[i] = 1;
                }
            }
            ponds.push(PlanPond {
                x: round2(c[0]),
                z: round2(c[1]),
                r: round2(r),
            });
            k += 1.0;
        }
    }

    // ---- the level the towns are built at ----
    let mut levels: Vec<f32> = Vec::new();
    cells_of(&land, &core(site), &mut |i| {
        if land.water[i] == 0 {
            levels.push(land.height[i]);
        }
    });
    levels.sort_by(|a, b| a.total_cmp(b));
    let level = levels
        .get((levels.len() as f64 * BUILT_LOW).floor() as usize)
        .map_or(0.0, |&h| h as f64);

    // ---- woods, meadows and hills ----
    let water_polys = match (&river, coast.is_empty()) {
        (Some(r), _) => vec![r.poly.clone()],
        (None, false) => vec![island_sea(&coast, w, d)],
        _ => outlines(&land.water, gw, gd, 2.0, CELL, f64::INFINITY),
    };
    let (noise, cut) = woods_noise(&land, nseed, valley, spec.woods);
    let hc = hill_cut(&land, valley);
    let mut woods = vec![0u8; n];
    let mut meadow = vec![0u8; n];
    let mut hills = vec![0u8; n];
    for i in 0..n {
        if land.water[i] != 0 {
            continue;
        }
        let [x, z] = land.centre(i);
        woods[i] = u8::from(noise[i] > cut);
        if woods[i] == 0
            && fbm(x / 70.0, z / 70.0, nseed + 11.0, 3, 0.0) > spec.meadow_cut.unwrap_or(0.58)
        {
            meadow[i] = 1;
        }
        if land.height[i] > hc {
            hills[i] = 1;
        }
    }

    let plan = LandPlan {
        v: 1,
        kind: place_of(&spec.kind),
        seed,
        size,
        side,
        site,
        level: round2(level),
        massif: round2(massif),
        river: river_plan,
        lake,
        coast: (!coast.is_empty()).then_some(coast),
        ponds: (!ponds.is_empty()).then_some(ponds),
    };
    Planned {
        plan,
        land,
        water_polys,
        woods,
        meadow,
        hills,
    }
}

/// The side of a land as the landscape takes it.
pub(super) fn water_side(s: LandSide) -> WaterSide {
    match s {
        LandSide::Zmin => WaterSide::Zmin,
        LandSide::Zmax => WaterSide::Zmax,
    }
}

/// A place's land as a draft with no town on it (see the TS's `bareDraft`).
pub(super) fn bare_draft(content: &Content, spec: &WorldSpec, seed: f64) -> NeighbourhoodDraft {
    let Planned {
        plan,
        land,
        water_polys,
        woods,
        meadow,
        hills,
    } = planned(spec, seed);
    let (w, d, gw, gd) = (land.w, land.d, land.gw, land.gd);
    let mut stream = mulberry32(seed);
    let rand = &mut || stream.next();
    let name = world_name(content, &spec.names, rand);
    let tagline = world_tagline(content, spec, rand);
    let mut look = mulberry32(xor_seed(seed, LOOK));
    let mut landscape = spec.landscape(&mut || look.next(), w, d, Some(water_side(plan.side)));
    landscape.water = None;
    if plan.massif != 0.0 && !plan.massif.is_nan() {
        landscape.mountains = Some(js::round(plan.massif));
    }
    let mut zones: Vec<WorldZone> = water_polys
        .iter()
        .map(|p| WorldZone {
            kind: ZoneKind::Water,
            poly: p.clone(),
        })
        .collect();
    let zone = |kind: ZoneKind, mask: &[u8], least: f64| -> Vec<WorldZone> {
        outlines(mask, gw, gd, least, CELL, f64::INFINITY)
            .into_iter()
            .map(|poly| WorldZone { kind, poly })
            .collect()
    };
    zones.extend(zone(ZoneKind::Hill, &hills, 12.0));
    zones.extend(zone(ZoneKind::Meadow, &meadow, 6.0));
    zones.extend(zone(ZoneKind::Woods, &woods, 8.0));
    let level = plan.level;
    let open = OpenWorldDraft {
        areas: Vec::new(),
        zones,
        water: rle(&rasterize(&water_polys, w as usize, d as usize)),
        pads: Default::default(),
        parking: Vec::new(),
        car_parks: None,
        places: None,
        centre: None,
        high_streets: None,
        squares: None,
        relief: Some(relief_of(&land, &[], Some(level))),
        heights: Some(DraftHeights {
            cell: CELL,
            cols: gw as f64,
            rows: gd as f64,
            h: land
                .height
                .iter()
                .map(|&h| (h as f64 - level) as f32)
                .collect(),
        }),
        land: None,
        plan: Some(plan),
        site: None,
        gentle: None,
        uses: None,
    };
    let mut draft = NeighbourhoodDraft {
        name,
        size: None,
        width: w,
        depth: d,
        slots: Vec::new(),
        roads: Vec::new(),
        greens: Vec::new(),
        households: Vec::new(),
        shells: None,
        residents_most: None,
        seed: Some(seed),
        world: Some(WorldInfo {
            kind: spec.kind.clone(),
            size: Some(WorldSize::Big),
            tagline,
            landscape,
            options: spec.options.clone(),
            town_seed: None,
            shaped: None,
        }),
        open: Some(open),
        diagnostics: None,
    };
    let bare = seed_bare(&draft);
    let open = draft.open.as_mut().unwrap();
    open.heights = None;
    open.land = Some(bare);
    draft
}

/// A shaped land's 8 m cells, as the generator and the country roads' router read it (`cells8`, `fillFrom`).
pub fn cells8(field: &Land) -> Cells {
    let mut land = Cells::new(field.cols * LAND_CELL, field.rows * LAND_CELL);
    fill_from(&mut land, field);
    land
}

fn fill_from(land: &mut Cells, field: &Land) {
    let smooth = smooth_heights(field);
    let k = (CELL / LAND_CELL) as usize;
    let c = (CELL / COVER_CELL) as usize;
    let cw = cover_span(field.cols) as usize;
    let cd = cover_span(field.rows) as usize;
    let (cols, rows) = (field.cols as usize, field.rows as usize);
    for cz in 0..land.gd {
        for cx in 0..land.gw {
            let (mut sum, mut n, mut wet) = (0.0_f64, 0.0, 0u8);
            for j in cz * k..rows.min(cz * k + k) {
                for i in cx * k..cols.min(cx * k + k) {
                    let s = j * cols + i;
                    sum += smooth[s] as f64;
                    n += 1.0;
                    if field.wl[s] != NONE && field.wl[s] > field.h[s] {
                        wet = 1;
                    }
                }
            }
            let (mut woods, mut cells) = (0, 0);
            for r in cz * c..cd.min(cz * c + c) {
                for q in cx * c..cw.min(cx * c + c) {
                    cells += 1;
                    if field.cover[r * cw + q] == COVER.woods {
                        woods += 1;
                    }
                }
            }
            let i = cz * land.gw + cx;
            land.height[i] = if n != 0.0 { (sum / n) as f32 } else { 0.0 };
            land.water[i] = wet;
            land.woods[i] = u8::from(woods * 2 > cells && wet == 0);
        }
    }
}

/// A land's dry land (8 m cells), for a town on a land whose water is as planned (`dryLand`).
pub(super) struct DryLand {
    gw: usize,
    gd: usize,
    sat: Vec<i32>,
}

impl DryLand {
    pub fn of(land: &Cells) -> DryLand {
        let (gw, gd) = (land.gw, land.gd);
        let mut sat = vec![0i32; (gw + 1) * (gd + 1)];
        for z in 0..gd {
            let mut row = 0;
            for x in 0..gw {
                row += i32::from(land.water[z * gw + x] != 0);
                sat[(z + 1) * (gw + 1) + x + 1] = sat[z * (gw + 1) + x + 1] + row;
            }
        }
        DryLand { gw, gd, sat }
    }

    fn holds(&self, r: &Rect, by: f64) -> bool {
        let (x0, z0) = (((r.x - by) / CELL).floor(), ((r.z - by) / CELL).floor());
        let (x1, z1) = (
            ((r.x + r.w + by) / CELL).floor() + 1.0,
            ((r.z + r.d + by) / CELL).floor() + 1.0,
        );
        if x0 < 0.0 || z0 < 0.0 || x1 > self.gw as f64 || z1 > self.gd as f64 {
            return false;
        }
        let g = self.gw + 1;
        let (x0, z0, x1, z1) = (x0 as usize, z0 as usize, x1 as usize, z1 as usize);
        self.sat[z1 * g + x1] - self.sat[z0 * g + x1] - self.sat[z1 * g + x0]
            + self.sat[z0 * g + x0]
            == 0
    }

    /// The place nearest box `r`'s (8 m steps within `bounds`) where it and `by` m round it stand on dry land.
    pub fn nearest(&self, r: &Rect, [bx0, bz0, bx1, bz1]: [f64; 4], by: f64) -> Option<Pt> {
        if r.x >= bx0 && r.z >= bz0 && r.x <= bx1 && r.z <= bz1 && self.holds(r, by) {
            return Some([js::round(r.x), js::round(r.z)]);
        }
        let mut best: Option<Pt> = None;
        let mut far = f64::INFINITY;
        let mut z = bz0;
        while z <= bz1 {
            let mut x = bx0;
            while x <= bx1 {
                let d = pmath::hypot(x - r.x, z - r.z);
                if d < far && self.holds(&rect(x, z, r.w, r.d), by) {
                    best = Some([js::round(x), js::round(z)]);
                    far = d;
                }
                x += CELL;
            }
            z += CELL;
        }
        best
    }
}

/// A shaped land with a town laid on it (see the TS's `settleTown`): a copy, flat under what is built and rising back
/// round it, never below a bank over the water beside it; its cover (`cover` first) open within 2 m of anything built.
pub(super) fn settle_town(
    field: &Land,
    built: &BuiltLand,
    cover: &mut dyn FnMut(&mut Land),
) -> Land {
    let (cols, rows) = (field.cols as usize, field.rows as usize);
    let follow = field.seeded == "follow";
    let mut out = Land {
        edited: if follow { field.edited } else { true },
        ..field.clone()
    };
    let guard = Protection::new(cols, rows, Some(built));
    let wet = |out: &Land, k: usize| out.wl[k] != NONE && out.wl[k] > out.h[k];
    if !follow {
        for k in 0..cols * rows {
            if wet(&out, k) {
                continue;
            }
            let d = guard.dist[k] as f64;
            if d >= APRON + GRADE_RISE {
                continue;
            }
            let t = f64::min(1.0, ((d - APRON) / GRADE_RISE).max(0.0));
            out.h[k] = js::round(field.h[k] as f64 * t * t * (3.0 - 2.0 * t)) as i16;
        }
        for j in 0..rows {
            for i in 0..cols {
                let k = j * cols + i;
                if wet(&out, k) || out.h[k] == field.h[k] {
                    continue;
                }
                let mut top = f64::NEG_INFINITY;
                for (ni, nj) in [
                    (i as i64 - 1, j as i64),
                    (i as i64 + 1, j as i64),
                    (i as i64, j as i64 - 1),
                    (i as i64, j as i64 + 1),
                ] {
                    if ni >= 0
                        && nj >= 0
                        && (ni as usize) < cols
                        && (nj as usize) < rows
                        && wet(&out, nj as usize * cols + ni as usize)
                    {
                        top = top.max(out.wl[nj as usize * cols + ni as usize] as f64 + GRADE_BANK);
                    }
                }
                if top > out.h[k] as f64 {
                    out.h[k] = (field.h[k] as f64).min(top) as i16;
                }
            }
        }
    }
    cover(&mut out);
    let cw = cover_span(cols as f64) as usize;
    let c = (COVER_CELL / LAND_CELL) as usize;
    for r in 0..cover_span(rows as f64) as usize {
        for q in 0..cw {
            if guard.dist[(rows - 1).min(r * c + 1) * cols + (cols - 1).min(q * c + 1)] <= 2.0 {
                out.cover[r * cw + q] = COVER.open;
            }
        }
    }
    out
}

/// A town's cover on the land it was laid on (`townCover`): the woods cleared where the town clears them, no meadow
/// in the areas' boxes, its farmland where the ground is open.
pub(super) fn town_cover(laid: &mut Land, land: &Cells, wild: &[u8], fields: &[u8], areas: &[u8]) {
    let cw = cover_span(laid.cols) as usize;
    let cd = cover_span(laid.rows) as usize;
    for r in 0..cd {
        for q in 0..cw {
            let i = land.cell((q as f64 + 0.5) * COVER_CELL, (r as f64 + 0.5) * COVER_CELL);
            let c = r * cw + q;
            if laid.cover[c] == COVER.woods && wild[i] == 0 {
                laid.cover[c] = COVER.open;
            }
            if laid.cover[c] == COVER.meadow && areas[i] != 0 {
                laid.cover[c] = COVER.open;
            }
            if laid.cover[c] == COVER.open && fields[i] != 0 {
                laid.cover[c] = COVER.fields;
            }
        }
    }
}

/// A main town's roads as laid out in `box_`, turned over front to back (its water on the other side).
pub(super) fn mirrored(shape: &RoadLayout, box_: Box) -> RoadLayout {
    let flip = |[x, z]: Pt| -> Pt { [x, box_.d - z] };
    RoadLayout {
        roads: shape
            .roads
            .iter()
            .map(|r| {
                let mut r = r.clone();
                r.points = r.points.iter().map(|&p| flip(p)).collect();
                if let Some(l) = r.lots.filter(|&l| l != 0) {
                    r.lots = Some(-l);
                }
                r
            })
            .collect(),
        greens: shape.greens.as_ref().map(|g| {
            g.iter()
                .map(|g| g.iter().map(|&p| flip(p)).collect())
                .collect()
        }),
        centre: shape.centre.map(flip),
        water: shape.water.map(|w| {
            if w == WaterSide::Zmin {
                WaterSide::Zmax
            } else {
                WaterSide::Zmin
            }
        }),
    }
}

/// The side of a town at `at` its water is on (`sideOf`).
pub(super) fn side_of(plan: &LandPlan, at: Pt, river: Option<&River>, d: f64) -> WaterSide {
    if let Some(r) = river {
        return if at[1] < r.z(at[0]) {
            WaterSide::Zmax
        } else {
            WaterSide::Zmin
        };
    }
    if let Some(l) = plan.lake {
        return if at[1] < l.z {
            WaterSide::Zmax
        } else {
            WaterSide::Zmin
        };
    }
    if plan.coast.is_some() {
        return if at[1] < d / 2.0 {
            WaterSide::Zmin
        } else {
            WaterSide::Zmax
        };
    }
    water_side(plan.side)
}

/// How high the land stands over the level the towns are built at (`reliefOf`), in decimetres per 16 m cell.
pub(super) fn relief_of(land: &Cells, built: &[Rect], at: Option<f64>) -> Relief {
    let k = (RELIEF / CELL) as usize;
    let (cols, rows) = (
        (land.w / RELIEF).ceil() as usize,
        (land.d / RELIEF).ceil() as usize,
    );
    let mut mean = vec![0f32; cols * rows];
    let mut wet = vec![0u8; cols * rows];
    for r in 0..rows {
        for c in 0..cols {
            let (mut sum, mut n, mut water) = (0.0_f64, 0.0, 0.0);
            for dz in 0..k {
                for dx in 0..k {
                    let (x, z) = (c * k + dx, r * k + dz);
                    if x >= land.gw || z >= land.gd {
                        continue;
                    }
                    sum += land.height[z * land.gw + x] as f64;
                    water += f64::from(land.water[z * land.gw + x]);
                    n += 1.0;
                }
            }
            mean[r * cols + c] = if n != 0.0 { (sum / n) as f32 } else { 0.0 };
            wet[r * cols + c] = u8::from(water * 2.0 >= n && n != 0.0);
        }
    }
    let mut on = vec![0u8; cols * rows];
    for b in built {
        let rr = |v: f64, hi: usize| (v / RELIEF).floor().clamp(0.0, hi as f64 - 1.0);
        let (r0, r1) = ((b.z / RELIEF).floor().max(0.0), rr(b.z + b.d, rows));
        let (c0, c1) = ((b.x / RELIEF).floor().max(0.0), rr(b.x + b.w, cols));
        let mut r = r0;
        while r <= r1 {
            let mut c = c0;
            while c <= c1 {
                on[r as usize * cols + c as usize] = 1;
                c += 1.0;
            }
            r += 1.0;
        }
    }
    let mut levels: Vec<f32> = (0..cols * rows)
        .filter(|&i| on[i] != 0 && wet[i] == 0)
        .map(|i| mean[i])
        .collect();
    levels.sort_by(|a, b| a.total_cmp(b));
    let level = at.unwrap_or_else(|| levels.get(levels.len() / 2).map_or(0.0, |&h| h as f64));
    Relief {
        cell: RELIEF,
        cols: cols as f64,
        rows: rows as f64,
        h: (0..cols * rows)
            .map(|i| {
                if wet[i] != 0 {
                    0.0
                } else {
                    f64::max(0.0, js::round((mean[i] as f64 - level) * 10.0)) + 0.0
                }
            })
            .collect(),
    }
}

/// The land's signed heights (`heightsOf`): each 8 m cell's height less the level the towns are built at.
pub(super) fn heights_of(
    land: &Cells,
    built: &[Rect],
    roads: &[client_base::protocol_town::RoadPlan],
) -> DraftHeights {
    let (gw, gd) = (land.gw, land.gd);
    let mut on = vec![0u8; gw * gd];
    for b in built {
        cells_of(land, b, &mut |i| on[i] = 1);
    }
    for r in roads {
        if r.kind == Some(client_base::protocol_town::RoadKind::Trail) {
            continue;
        }
        for &[x, z] in &r.points {
            if x >= 0.0 && z >= 0.0 && x < land.w && z < land.d {
                on[land.cell(x, z)] = 1;
            }
        }
    }
    let mut levels: Vec<f32> = (0..gw * gd)
        .filter(|&i| on[i] != 0 && land.water[i] == 0)
        .map(|i| land.height[i])
        .collect();
    levels.sort_by(|a, b| a.total_cmp(b));
    let level = levels
        .get((levels.len() as f64 * BUILT_LOW).floor() as usize)
        .map_or(0.0, |&h| h as f64);
    DraftHeights {
        cell: CELL,
        cols: gw as f64,
        rows: gd as f64,
        h: land
            .height
            .iter()
            .map(|&h| (h as f64 - level) as f32)
            .collect(),
    }
}

/// The plan of the land `kind` with `options` from `seed` (`planLand`).
pub fn plan_land(spec: &WorldSpec, seed: f64) -> LandPlan {
    planned(spec, seed).plan
}
