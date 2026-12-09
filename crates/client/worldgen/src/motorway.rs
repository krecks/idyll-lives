//! The motorway: a port of web/src/game/motorway.ts (G-04). One in every world where it fits, edge to edge past the
//! main town, on overpasses over the roads it crosses and on a bridge over its water, with one half-diamond junction
//! to the town. Laid in two goes: `route_motorway` (before the villages) and `finish_motorway` (once the country roads
//! are laid). All its maths is `pmath`'s.
//!
//! The TS's per-line caches (`chunked`, `grids`: `WeakMap`s) are left out: each is worked out when asked.

use client_base::js;
use client_base::noise::mulberry32;
use client_base::pmath;
use client_base::protocol_town::{RoadCrossing, RoadKind};
use client_base::road_kinds::{ROAD_KIND, is_separated};
use std::collections::BTreeMap;
use std::f64::consts::PI;

use crate::built_surface::{CROSS_CLEAR, CUT_MAX_MOTORWAY, cut_most_of, jmax, jmin};
use crate::country_cells::{CELL, Cells};
use crate::roads::{
    MEET, RoadEnd, RoadIndex, RoadPlan, SEG_CELL, curve, dist, grid_key, lengths, merge_spans,
    nearest, nearest_on, point_at, resample, right_of, round2, segment_angle, segment_cross,
    segment_grid, sharpest_turn, tangent,
};
use crate::roads_basics::Pt;
use crate::town_types::Rect;

/// How far apart the carriageways' middles lie (m).
pub const APART: f64 = 9.0;
const WIDTH: f64 = ROAD_KIND[RoadKind::Motorway as usize].width;
/// From the middle line to a carriageway's outer edge (m).
const OUTER: f64 = APART / 2.0 + WIDTH / 2.0;
/// How many courses it tries.
pub const CANDIDATES: usize = 24;
/// The tightest it bends (m of radius), measured over `BEND_SPAN` m either way.
pub const BEND_RADIUS: f64 = 150.0;
const BEND_SPAN: f64 = 25.0;
/// How far its outer edge keeps off the main town's box, and a village's (m); how far its middle line passes from the
/// town's box at most.
pub const TOWN_CLEAR: f64 = 50.0;
pub const HAMLET_CLEAR: f64 = 30.0;
pub const TOWN_REACH: f64 = 220.0;
const REACH_AIM: f64 = 150.0;
/// How far its middle line keeps off the world's edges but the two it runs between (m).
pub const SIDE_CLEAR: f64 = 40.0;
const EDGE_IN: f64 = 40.0;
const ROAD_CLEAR: f64 = 40.0;
/// Its water: crossed this square or squarer (radians).
pub const WATER_ANGLE: f64 = PI / 3.0;
const WATER_MOST: f64 = 100.0;
const WATER_CROSSINGS: usize = 1;
const WATER_END: f64 = 90.0;
const DECK_PAST: f64 = 8.0;
const MOTORWAY_GRADE: f64 = ROAD_KIND[RoadKind::Motorway as usize].grade * 0.85;
const CUT: f64 = CUT_MAX_MOTORWAY - 1.0;
const OVER: f64 = 7.0;
const REACHABLE: f64 = 0.7;
const COUNTRY_GRADE: f64 = ROAD_KIND[RoadKind::Country as usize].grade;
const WATER_DECK: f64 = 2.5;
const STEP: f64 = 4.0;
const BAND: f64 = 20.0;
const JUNCTION_BAND: f64 = 36.0;
const JUNCTION_REACH: f64 = 150.0;
const JUNCTION_CLEAR: f64 = JUNCTION_BAND + 24.0;
const AREA_OPEN: f64 = 24.0;
const GATES: usize = 3;
const GATE_APART: f64 = 260.0;
const GATE_END: f64 = 160.0;
const GATE_WATER: f64 = 90.0;
const GATE_SQUARE: f64 = (20.0 * PI) / 180.0;
const GATE_LOOK: f64 = 80.0;
const OVER_HALF: f64 = 15.0;
/// Overpass spans closer than this (m) are one.
pub const MERGE_SPANS: f64 = 150.0;
/// A crossing this much squarer than not (radians) at least.
pub const CROSS_ANGLE: f64 = (45.0 * PI) / 180.0;
const RAMP_WIDTH: f64 = ROAD_KIND[RoadKind::Ramp as usize].width;
const RAMP_ALONG: f64 = 118.0;
const RAMP_TAPER: f64 = 40.0;
const RAMP_BESIDE: f64 = WIDTH / 2.0 + RAMP_WIDTH / 2.0;
/// A ramp meets the road under it in a T this far (m) from the carriageway's middle.
pub const RAMP_T: f64 = 25.0;
const RAMP_INS: [f64; 5] = [38.0, 26.0, 52.0, 16.0, 70.0];
const RAMP_TS: [f64; 3] = [RAMP_T, RAMP_T + 7.0, RAMP_T + 14.0];
const TEE_APART: f64 = 25.0;
/// A ramp's length (m): within these.
pub const RAMP_LENGTH: [f64; 2] = [110.0, 140.0];
const ROOM_TRIES: usize = 6;
const MOTOR: i32 = 0x6d6f746f;
const CHUNK: usize = 32;

fn off_rect(r: &Rect, [x, z]: Pt) -> f64 {
    pmath::hypot(
        jmax(jmax(r.x - x, 0.0), x - r.x - r.w),
        jmax(jmax(r.z - z, 0.0), z - r.z - r.d),
    )
}

/// `Math.sign`.
fn sign(v: f64) -> f64 {
    if v > 0.0 {
        1.0
    } else if v < 0.0 {
        -1.0
    } else {
        v
    }
}

/// A gate the country roads cross the motorway by: where along its middle line (m), there, and the way across.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Gate {
    pub s: f64,
    pub p: Pt,
    pub across: Pt,
}

/// The motorway's course, before the country roads (see the TS's `MotorwayRoute`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MotorwayRoute {
    pub middle: Vec<Pt>,
    pub ways: [RoadPlan; 2],
    pub blocked: Vec<u8>,
    pub gates: Vec<Gate>,
    pub name: String,
    pub junction: f64,
    pub heights: Vec<f64>,
}

/// A road crossing the motorway's middle line: which, how far along it (m) and along the middle line (m), how square.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Crossing {
    pub road: usize,
    pub s: f64,
    pub m: f64,
    pub angle: f64,
}

/// An area as the motorway reads it: its box and its middle.
#[derive(Clone, Debug, PartialEq)]
pub struct Area {
    pub rect: Rect,
    pub centre: Pt,
}

/// How many villages would find room with the motorway's land kept clear as the given test says.
pub type Room<'a> = &'a dyn Fn(&dyn Fn(&Rect) -> bool) -> f64;
/// Where a ramp merges: which of its ends, there, and the carriageway nearest (its index, how far, where along it).
pub type Merge = (usize, Pt, Option<(usize, f64, f64)>);

/// What the motorway's course is tried against (see the TS's `MotorwaySite`). `room` counts the villages a course
/// leaves room for; `height` is the land's as seeded (default its cells', between their middles).
pub struct MotorwaySite<'a> {
    pub land: &'a Cells,
    pub height: Option<&'a dyn Fn(f64, f64) -> f64>,
    pub areas: &'a [Area],
    pub roads: &'a [RoadPlan],
    pub wet: &'a dyn Fn(f64, f64) -> bool,
    pub seed: f64,
    pub room: Option<Room<'a>>,
    pub skip: Option<usize>,
}

impl MotorwaySite<'_> {
    fn height_at(&self, x: f64, z: f64) -> f64 {
        match self.height {
            Some(h) => h(x, z),
            None => self.land.height_at(x, z),
        }
    }
}

/// A cubic Bézier through `p` (its four points), a point about every metre.
fn bezier([a, b, c, d]: [Pt; 4]) -> Vec<Pt> {
    let rough = dist(a, b) + dist(b, c) + dist(c, d);
    let n = f64::max(8.0, (rough * 2.0).ceil()) as usize;
    let mut fine: Vec<Pt> = Vec::with_capacity(n + 1);
    for k in 0..=n {
        let t = k as f64 / n as f64;
        let u = 1.0 - t;
        let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
        fine.push([
            w0 * a[0] + w1 * b[0] + w2 * c[0] + w3 * d[0],
            w0 * a[1] + w1 * b[1] + w2 * c[1] + w3 * d[1],
        ]);
    }
    resample(&fine, 1.0, &lengths(&fine))
}

/// `pts` moved `by` m to its right, each point square off it (its way over two points either side).
fn offset(pts: &[Pt], by: f64) -> Vec<Pt> {
    (0..pts.len())
        .map(|i| {
            let r = right_of(tangent(pts, i, 2));
            [pts[i][0] + r[0] * by, pts[i][1] + r[1] * by]
        })
        .collect()
}

/// `pts` cut to the world (`w` × `d`, `inset` m in): the run of it inside, each end on the edge; None if it runs out
/// and back in (or never in). (TS default: `inset` 0.5.)
fn clip_to(pts: &[Pt], w: f64, d: f64, inset: f64) -> Option<Vec<Pt>> {
    let within = |[x, z]: Pt| x >= inset && z >= inset && x <= w - inset && z <= d - inset;
    let first = pts.iter().position(|&p| within(p))?;
    let mut last = first;
    while last + 1 < pts.len() && within(pts[last + 1]) {
        last += 1;
    }
    if pts[last + 1..].iter().any(|&p| within(p)) {
        return None;
    }
    let edge = |a: Pt, b: Pt| -> Pt {
        let mut t = 1.0;
        for (v, dv) in [(a[0], b[0] - a[0]), (a[1], b[1] - a[1])] {
            // (The TS tells the two apart by value: `v === a[0]`.)
            let hi = if v == a[0] { w - inset } else { d - inset };
            if v + dv * t < inset {
                t = (inset - v) / dv;
            }
            if v + dv * t > hi {
                t = (hi - v) / dv;
            }
        }
        [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
    };
    let mut out = pts[first..=last].to_vec();
    // (A point inside within half a metre of the edge gives way to the point on it.)
    if first > 0 {
        let e = edge(pts[first], pts[first - 1]);
        if out.len() > 2 && dist(e, out[0]) < 0.5 {
            out[0] = e;
        } else {
            out.insert(0, e);
        }
    }
    if last < pts.len() - 1 {
        let e = edge(pts[last], pts[last + 1]);
        let n = out.len();
        if n > 2 && dist(e, out[n - 1]) < 0.5 {
            out[n - 1] = e;
        } else {
            out.push(e);
        }
    }
    Some(out)
}

/// Which edge of the world (north, east, south, west) `p` lies on, within a metre; -1 none.
fn edge_of([x, z]: Pt, w: f64, d: f64) -> i64 {
    [z <= 1.0, x >= w - 1.0, z >= d - 1.0, x <= 1.0]
        .iter()
        .position(|&b| b)
        .map_or(-1, |i| i as i64)
}

/// A profile along a line sampled every `STEP` m (see the TS's `profileOf`): the heights and how much it cuts and
/// fills; None if no such profile exists.
pub fn profile_of(h: &[f64], lift: &BTreeMap<usize, f64>) -> Option<(Vec<f64>, f64)> {
    profile_within(h, lift, MOTORWAY_GRADE, CUT)
}

/// `profile_of` held within `grade` and no more than `most` off the land.
fn profile_within(
    h: &[f64],
    lift: &BTreeMap<usize, f64>,
    grade: f64,
    most: f64,
) -> Option<(Vec<f64>, f64)> {
    let n = h.len();
    let g = grade * STEP;
    let mut lo = vec![0.0; n];
    let mut hi = vec![0.0; n];
    // (Over the water: its banks' lower.)
    let mut bank = vec![f64::NAN; n];
    for k in 0..n {
        if !h[k].is_nan() || !bank[k].is_nan() {
            continue;
        }
        let mut e = k;
        while e + 1 < n && h[e + 1].is_nan() {
            e += 1;
        }
        let sides: Vec<f64> = [k.checked_sub(1).map(|i| h[i]), h.get(e + 1).copied()]
            .into_iter()
            .flatten()
            .filter(|v| !v.is_nan())
            .collect();
        let v = if sides.is_empty() {
            f64::INFINITY
        } else {
            sides.iter().copied().fold(f64::INFINITY, jmin)
        };
        bank[k..=e].fill(v);
    }
    // (Lifted: on its deck, as high as it likes.)
    let bound = |k: usize| -> (f64, f64) {
        if h[k].is_nan() {
            if bank[k].is_finite() {
                (bank[k] - 1.0, bank[k] + WATER_DECK)
            } else {
                (f64::NEG_INFINITY, f64::INFINITY)
            }
        } else if let Some(l) = lift.get(&k) {
            (h[k] + l, f64::INFINITY)
        } else {
            (h[k] - most, h[k] + most)
        }
    };
    for k in 0..n {
        let (a, b) = bound(k);
        (lo[k], hi[k]) = if k == 0 {
            (a, b)
        } else {
            (jmax(a, lo[k - 1] - g), jmin(b, hi[k - 1] + g))
        };
        if lo[k] > hi[k] + 1e-9 {
            return None;
        }
    }
    let mut y = vec![0.0; n];
    let mut cut = 0.0;
    for k in (0..n).rev() {
        let want = if h[k].is_nan() {
            if k + 1 < n { y[k + 1] } else { 0.0 }
        } else {
            h[k]
        };
        let (a, b) = if k + 1 < n {
            (jmax(lo[k], y[k + 1] - g), jmin(hi[k], y[k + 1] + g))
        } else {
            (lo[k], hi[k])
        };
        y[k] = jmax(
            a,
            jmin(
                b,
                if want.is_finite() {
                    want
                } else if a.is_finite() {
                    a
                } else {
                    b
                },
            ),
        );
        if !h[k].is_nan() {
            cut += (y[k] - h[k]).abs() * STEP;
        }
    }
    Some((y, cut))
}

/// The stretches of `pts` over the water: their first and last point's arc lengths (m), and indices.
fn wet_runs(
    pts: &[Pt],
    wet: &dyn Fn(f64, f64) -> bool,
    ls: &[f64],
) -> Vec<(f64, f64, usize, usize)> {
    let mut out = Vec::new();
    let mut from: Option<usize> = None;
    for i in 0..=pts.len() {
        let w = i < pts.len() && wet(pts[i][0], pts[i][1]);
        if w && from.is_none() {
            from = Some(i);
        }
        if let (false, Some(f)) = (w, from) {
            out.push((ls[f], ls[i - 1], f, i - 1));
            from = None;
        }
    }
    out
}

/// A course tried: its middle line, its whole line (on past the world's edges), its score (lower better), and its
/// profile's samples.
struct Course {
    middle: Vec<Pt>,
    line: Vec<Pt>,
    score: f64,
    heights: Vec<f64>,
}

/// Why a course is turned away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Why {
    Edge,
    Side,
    Gate,
    Room,
    Bend,
    Town,
    Far,
    Village,
    Road,
    Water,
    Grade,
}

fn why_text(why: Why) -> String {
    match why {
        Why::Edge => "runs out of the world and back".into(),
        Why::Side => format!("runs within {} m of the world's edge", SIDE_CLEAR),
        Why::Gate => "has no place a road from the town could climb to and pass under it".into(),
        Why::Room => "leaves room for fewer villages".into(),
        Why::Bend => format!("bends tighter than {} m", BEND_RADIUS),
        Why::Town => format!("comes within {} m of the town", TOWN_CLEAR),
        Why::Far => format!("passes further than {} m from the town", TOWN_REACH),
        Why::Village => format!("comes within {} m of a village", HAMLET_CLEAR),
        Why::Road => "runs into a road".into(),
        Why::Water => "crosses the water too long, too slanting or too often".into(),
        Why::Grade => format!(
            "climbs too steeply for its {} % within {} m of cut and fill",
            js::number_to_string(js::round(
                ROAD_KIND[RoadKind::Motorway as usize].grade * 100.0
            )),
            js::number_to_string(CUT_MAX_MOTORWAY)
        ),
    }
}

/// The heights its profile reads along `middle`, every `STEP` m (NaN over the water).
fn heights_along(middle: &[Pt], site: &MotorwaySite, ls: &[f64]) -> Vec<f64> {
    resample(middle, STEP, ls)
        .into_iter()
        .map(|[x, z]| {
            if (site.wet)(x, z) {
                f64::NAN
            } else {
                site.height_at(x, z)
            }
        })
        .collect()
}

/// Course `middle` judged: its score, or why it doesn't do. `index`: the roads laid already (not trails), if any.
fn judge(
    middle: Vec<Pt>,
    line: &[Pt],
    site: &MotorwaySite,
    index: Option<&RoadIndex>,
) -> Result<Course, Why> {
    let (land, areas, wet) = (site.land, site.areas, site.wet);
    let (w, d) = (land.w, land.d);
    let (a, b) = (
        edge_of(middle[0], w, d),
        edge_of(middle[middle.len() - 1], w, d),
    );
    if a < 0 || b < 0 || (a + 2) % 4 != b {
        return Err(Why::Edge);
    }
    if sharpest_turn(&middle, BEND_SPAN).angle > BEND_SPAN / BEND_RADIUS {
        return Err(Why::Bend);
    }
    let lm = lengths(&middle);
    let l_m = lm[lm.len() - 1];
    for i in (0..middle.len()).step_by(4) {
        let [x, z] = middle[i];
        let by = [z, w - x, d - z, x];
        if by
            .iter()
            .enumerate()
            .any(|(k, &v)| k as i64 != a && k as i64 != b && v < SIDE_CLEAR)
            && lm[i] > SIDE_CLEAR
            && lm[i] < l_m - SIDE_CLEAR
        {
            return Err(Why::Side);
        }
    }
    let main = &areas[0].rect;
    let mut reach = f64::INFINITY;
    for i in (0..middle.len()).step_by(2) {
        let p = middle[i];
        let off = off_rect(main, p);
        reach = jmin(reach, off);
        if off < TOWN_CLEAR + OUTER {
            return Err(Why::Town);
        }
        if areas
            .iter()
            .enumerate()
            .any(|(k, v)| k > 0 && off_rect(&v.rect, p) < HAMLET_CLEAR + OUTER)
        {
            return Err(Why::Village);
        }
    }
    if reach > TOWN_REACH {
        return Err(Why::Far);
    }
    if let Some(index) = index {
        for i in (0..middle.len()).step_by(4) {
            if index
                .nearest(middle[i][0], middle[i][1], Some(ROAD_CLEAR))
                .is_some()
            {
                return Err(Why::Road);
            }
        }
    }
    // Its water: once at most between its ends, square enough, not too long; at an end, `WATER_END` m at most.
    let ls = &lm;
    let runs = wet_runs(&middle, wet, ls);
    let at_end = |i0: usize, i1: usize| i0 == 0 || i1 == middle.len() - 1;
    if runs.iter().filter(|r| !at_end(r.2, r.3)).count() > WATER_CROSSINGS {
        return Err(Why::Water);
    }
    let mut water = 0.0;
    for &(s0, s1, i0, i1) in &runs {
        let along = s1 - s0 + 1.0;
        if along
            > (if at_end(i0, i1) {
                WATER_END
            } else {
                WATER_MOST
            })
            || (i0 == 0 && i1 == middle.len() - 1)
        {
            return Err(Why::Water);
        }
        let pa = point_at(&middle, (s0 + s1) / 2.0, ls);
        let (p, n) = (pa.p, right_of(pa.t));
        let mut across = 0.0;
        for k in [1.0, -1.0] {
            let mut dd = 1.0;
            while dd < 300.0 && wet(p[0] + n[0] * dd * k, p[1] + n[1] * dd * k) {
                across += 1.0;
                dd += 1.0;
            }
        }
        if across < along * pmath::sin(WATER_ANGLE) / pmath::cos(WATER_ANGLE) {
            return Err(Why::Water);
        }
        water += along;
    }
    let heights = heights_along(&middle, site, ls);
    let Some((_, cut)) = profile_of(&heights, &BTreeMap::new()) else {
        return Err(Why::Grade);
    };
    let score = (cut / ls[ls.len() - 1]) * 20.0 + water * 0.4 + (reach - REACH_AIM).abs() * 0.05;
    Ok(Course {
        middle,
        line: line.to_vec(),
        heights,
        score,
    })
}

/// The courses it tries (see the TS's `candidates`).
fn candidates(site: &MotorwaySite) -> Vec<Vec<Pt>> {
    let (land, areas) = (site.land, site.areas);
    let (w, d) = (land.w, land.d);
    let mut rand = mulberry32((js::to_int32(site.seed) ^ MOTOR) as u32 as f64);
    let main = &areas[0].rect;
    let mut out: Vec<Vec<Pt>> = Vec::new();
    const OUT: f64 = 60.0;
    // The world along axis `across`: its length and breadth, the town's box across it, a box's span across it, a curve.
    struct Frame {
        l: f64,
        s: f64,
        lo: f64,
        hi: f64,
        across: u8,
    }
    let frame = |across: u8| Frame {
        l: if across == 0 { w } else { d },
        s: if across == 0 { d } else { w },
        lo: if across == 0 { main.z } else { main.x },
        hi: if across == 0 {
            main.z + main.d
        } else {
            main.x + main.w
        },
        across,
    };
    let span = |f: &Frame, r: &Rect| {
        if f.across == 0 {
            (r.z, r.d)
        } else {
            (r.x, r.w)
        }
    };
    let lay = |f: &Frame, ctrl: [Pt; 4]| {
        bezier(if f.across == 0 {
            ctrl
        } else {
            ctrl.map(|[x, z]| [z, x])
        })
    };
    for across in [0u8, 1] {
        let f = frame(across);
        for side in [-1.0, 1.0] {
            // (Where a line straight along that side of the town would pass clear of the villages.)
            let clear = |off: f64| {
                let at = if side < 0.0 { f.lo - off } else { f.hi + off };
                areas.iter().enumerate().all(|(k, v)| {
                    let (a, wd) = span(&f, &v.rect);
                    k == 0
                        || a - at > HAMLET_CLEAR + OUTER + 10.0
                        || at - a - wd > HAMLET_CLEAR + OUTER + 10.0
                })
            };
            let mut open: Vec<f64> = Vec::new();
            let mut off = TOWN_CLEAR + OUTER + 6.0;
            while off <= TOWN_REACH - 10.0 {
                if clear(off) {
                    open.push(off);
                }
                off += 10.0;
            }
            let offs = if open.is_empty() {
                vec![80.0, 150.0, 210.0]
            } else {
                vec![open[0], open[open.len() / 2], open[open.len() - 1]]
            };
            for off in offs {
                let pass = if side < 0.0 { f.lo - off } else { f.hi + off };
                for v in 0..2 {
                    let mut tilt =
                        || pass + (rand.next() - 0.5) * f.s * (if v == 0 { 0.12 } else { 0.5 });
                    let e0 = jmax(40.0, jmin(f.s - 40.0, tilt()));
                    let e1 = jmax(40.0, jmin(f.s - 40.0, tilt()));
                    if pass < 40.0 || pass > f.s - 40.0 {
                        continue;
                    }
                    let k = 0.35;
                    out.push(lay(
                        &f,
                        [
                            [-OUT, e0],
                            [f.l * 0.36, pass + (e0 - pass) * k],
                            [f.l * 0.64, pass + (e1 - pass) * k],
                            [f.l + OUT, e1],
                        ],
                    ));
                }
            }
        }
    }
    // And straight along the edges past the town as far off it as it may pass.
    out.truncate(CANDIDATES);
    for across in [0u8, 1] {
        let f = frame(across);
        for side in [-1.0, 1.0] {
            let pass = if side < 0.0 {
                jmax(SIDE_CLEAR + EDGE_IN, f.lo - TOWN_REACH + EDGE_IN)
            } else {
                jmin(f.s - SIDE_CLEAR - EDGE_IN, f.hi + TOWN_REACH - EDGE_IN)
            };
            if (if side < 0.0 { f.lo - pass } else { pass - f.hi }) < TOWN_CLEAR + OUTER + 6.0 {
                continue;
            }
            out.push(lay(
                &f,
                [
                    [-OUT, pass],
                    [f.l * 0.36, pass],
                    [f.l * 0.64, pass],
                    [f.l + OUT, pass],
                ],
            ));
        }
    }
    out
}

/// Its base name (`M5`), and its junction's number.
fn names_of(seed: f64) -> (String, f64) {
    let mut rand = mulberry32((js::to_int32(seed) ^ MOTOR ^ 0x6e616d65) as u32 as f64);
    let name = format!("M{}", 1.0 + (rand.next() * 69.0).floor());
    (name, 2.0 + (rand.next() * 28.0).floor())
}

/// Its carriageways off middle line `middle` (running on past the world's edges), cut to the world.
pub fn carriageways(middle: &[Pt], w: f64, d: f64) -> Option<[RoadPlan; 2]> {
    let way = |side: i8| -> Option<RoadPlan> {
        // (Traffic on the right as the game shows it: the first off the middle line to `right_of`'s other side.)
        let pts = clip_to(&offset(middle, (-(side as f64) * APART) / 2.0), w, d, 0.5)?;
        (pts.len() >= 2).then(|| RoadPlan {
            points: pts.iter().map(|&[x, z]| [round2(x), round2(z)]).collect(),
            width: WIDTH,
            ends: [RoadEnd::Out, RoadEnd::Out],
            name: None,
            lots: None,
            island: None,
            kind: Some(RoadKind::Motorway),
            area: None,
            bridge: None,
            bridges: None,
            oneway: Some(side),
            raised: None,
            crosses: None,
        })
    };
    let (a, b) = (way(1), way(-1));
    Some([a?, b?])
}

/// The motorway's course over `site`: its middle line, carriageways (not yet named, nor raised), the cells the
/// country roads keep off and their gates; or why none fits.
pub fn route_motorway(site: &MotorwaySite) -> Result<MotorwayRoute, String> {
    let land = site.land;
    let (w, d) = (land.w, land.d);
    let mut why: Vec<(Why, usize)> = Vec::new();
    let count = |why: &mut Vec<(Why, usize)>, y: Why| match why.iter_mut().find(|(k, _)| *k == y) {
        Some(e) => e.1 += 1,
        None => why.push((y, 1)),
    };
    // (The roads laid already, not trails, as every course is judged against them.)
    let others: Vec<RoadPlan> = site
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let index = (!others.is_empty()).then(|| RoadIndex::new(&others));
    let mut fit: Vec<Course> = Vec::new();
    for line in candidates(site) {
        let judged = match clip_to(&line, w, d, 0.0) {
            Some(middle) => judge(middle, &line, site, index.as_ref()),
            None => Err(Why::Edge),
        };
        match judged {
            Ok(c) => fit.push(c),
            Err(y) => count(&mut why, y),
        }
    }
    let full = site.room.map_or(0.0, |room| room(&|_| true));
    let skip = site.skip.unwrap_or(0);
    let want = skip + 1;
    // Of the courses that fit, the best first with a gate, the first `ROOM_TRIES` of those, the most room first.
    fit.sort_by(|a, b| {
        a.score
            .partial_cmp(&b.score)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut all: Vec<(MotorwayRoute, f64)> = Vec::new();
    let mut tries = 0;
    for best in &fit {
        let gates = gates_of(&best.middle, &best.heights, site);
        if gates.is_empty() {
            count(&mut why, Why::Gate);
            continue;
        }
        let Some(ways) = carriageways(&best.line, w, d) else {
            continue;
        };
        let (name, junction) = names_of(site.seed);
        let blocked = blocked_of(&best.middle, &gates, land, site.areas);
        let route = MotorwayRoute {
            middle: best.middle.clone(),
            ways,
            blocked,
            gates,
            name,
            junction,
            heights: best.heights.clone(),
        };
        let room = match site.room {
            Some(r) => r(&|rect: &Rect| clear_of_motorway(&route.middle, &route.gates, rect)),
            None => full,
        };
        tries += 1;
        // (Not where it leaves the villages too little room.)
        if room < full {
            count(&mut why, Why::Room);
        } else {
            all.push((route, room));
        }
        if (want == 1 && room >= full) || tries >= ROOM_TRIES {
            break;
        }
    }
    all.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    if all.len() > skip && all[skip].1 >= all[0].1 {
        return Ok(all.swap_remove(skip).0);
    }
    if skip > 0 {
        return Err("No motorway: no course tried leaves its junction room and the country roads a way round it.".into());
    }
    // (Why: the villages' room if a course that fits was turned away for it, else what turned the most away.)
    let most = if why.iter().any(|(k, _)| *k == Why::Room) {
        Some(Why::Room)
    } else {
        let mut sorted = why.clone();
        sorted.sort_by_key(|e| std::cmp::Reverse(e.1));
        sorted.first().map(|e| e.0)
    };
    Err(format!(
        "No motorway: {} {}.",
        if most == Some(Why::Room) {
            "every course that fits"
        } else {
            "every course tried"
        },
        most.map_or("fails".to_string(), why_text)
    ))
}

/// Route `route`, chosen before the villages, once they are down (`site.areas`): its gates chosen again and the cells
/// the country roads keep off with them.
pub fn with_villages(route: &MotorwayRoute, site: &MotorwaySite) -> MotorwayRoute {
    let gates = gates_of(&route.middle, &route.heights, site);
    if gates.is_empty() {
        return route.clone();
    }
    let blocked = blocked_of(&route.middle, &gates, site.land, site.areas);
    MotorwayRoute {
        gates,
        blocked,
        ..route.clone()
    }
}

/// Whether a village's box `rect` keeps clear of the route (`middle`, `gates`): `HAMLET_CLEAR` m off its
/// carriageways' outer edges, and `JUNCTION_CLEAR` m off its middle line by its junction's gate.
pub fn clear_of_motorway(middle: &[Pt], gates: &[Gate], rect: &Rect) -> bool {
    let junction = gates.first().map_or(f64::NEG_INFINITY, |g| g.s);
    let (ls, boxes) = chunks_of(middle);
    let reach = jmax(HAMLET_CLEAR + OUTER, JUNCTION_CLEAR);
    for (i0, i1, x0, z0, x1, z1) in boxes {
        // (A stretch whose box lies further off than either keeps: none of its points nearer.)
        if x0 - reach > rect.x + rect.w
            || rect.x - reach > x1
            || z0 - reach > rect.z + rect.d
            || rect.z - reach > z1
        {
            continue;
        }
        for i in i0..=i1 {
            let off = off_rect(rect, middle[i]);
            if off < HAMLET_CLEAR + OUTER
                || (off < JUNCTION_CLEAR && (ls[i] - junction).abs() <= JUNCTION_REACH)
            {
                return false;
            }
        }
    }
    true
}

/// A middle line's lengths, and its stretches of `CHUNK` points with their boxes.
type Chunk = (usize, usize, f64, f64, f64, f64);
fn chunks_of(middle: &[Pt]) -> (Vec<f64>, Vec<Chunk>) {
    let mut boxes = Vec::new();
    let mut i0 = 0;
    while i0 < middle.len() {
        let i1 = (middle.len() - 1).min(i0 + CHUNK - 1);
        let pts = &middle[i0..=i1];
        let f = |k: usize, most: bool| {
            pts.iter().map(|p| p[k]).fold(
                if most {
                    f64::NEG_INFINITY
                } else {
                    f64::INFINITY
                },
                if most { jmax } else { jmin },
            )
        };
        boxes.push((i0, i1, f(0, false), f(1, false), f(0, true), f(1, true)));
        i0 += CHUNK;
    }
    (lengths(middle), boxes)
}

/// The gates on course `middle` (its profile `heights`): the junction's nearest the main town first; none if it has
/// no room for one.
fn gates_of(middle: &[Pt], heights: &[f64], site: &MotorwaySite) -> Vec<Gate> {
    let ls = lengths(middle);
    let l_total = ls[ls.len() - 1];
    let runs = wet_runs(middle, site.wet, &ls);
    let town = site.areas[0].centre;
    // The octant step nearest square across at `s`, and how far off square it is.
    let square_at = |s: f64| -> (Pt, f64) {
        let n = right_of(point_at(middle, s, &ls).t);
        let k = js::round(pmath::atan2(n[1], n[0]) / (PI / 4.0));
        let a = (k * PI) / 4.0;
        let across: Pt = [js::round(pmath::cos(a)), js::round(pmath::sin(a))];
        let off = pmath::acos(jmin(
            1.0,
            (n[0] * across[0] + n[1] * across[1]).abs() / pmath::hypot(across[0], across[1]),
        ));
        (across, off)
    };
    let mut chosen: Vec<Gate> = Vec::new();
    let mut lifts: BTreeMap<usize, f64> = BTreeMap::new();
    // Lifting the profile at `s` (and the gates chosen) still leaves one within its grade.
    let liftable = |lifts: &BTreeMap<usize, f64>, s: f64| -> Option<BTreeMap<usize, f64>> {
        let mut at = lifts.clone();
        let k0 = js::round(s / STEP) as i64;
        for k in k0 - 3..=k0 + 3 {
            if k >= 0 && (k as usize) < heights.len() {
                at.insert(k as usize, OVER);
            }
        }
        profile_of(heights, &at).map(|_| at)
    };
    // Whether a gate may go at `s` whatever the gates chosen.
    let fits_at = |s: f64| -> bool {
        let got = s >= GATE_END
            && s <= l_total - GATE_END
            && runs
                .iter()
                .all(|&(s0, s1, _, _)| s < s0 - GATE_WATER || s > s1 + GATE_WATER)
            && square_at(s).1 <= GATE_SQUARE;
        if !got {
            return false;
        }
        let pa = point_at(middle, s, &ls);
        let (p, n) = (pa.p, right_of(pa.t));
        // (Its way across in the world, out past where the country roads keep off; and dry.)
        [-1.0, 1.0].iter().all(|&k| {
            let q: Pt = [
                p[0] + n[0] * k * (JUNCTION_BAND + CELL * 4.0),
                p[1] + n[1] * k * (JUNCTION_BAND + CELL * 4.0),
            ];
            q[0] > 8.0 && q[1] > 8.0 && q[0] < site.land.w - 8.0 && q[1] < site.land.d - 8.0
        }) && [-1.0, 1.0].iter().all(|&k| {
            let mut dd = 0.0;
            while dd <= JUNCTION_BAND + CELL {
                if (site.wet)(p[0] + n[0] * dd * k, p[1] + n[1] * dd * k) {
                    return false;
                }
                dd += 4.0;
            }
            true
        })
    };
    // The best gate within `GATE_LOOK` m of `want` (the squarest, then the nearest), if one may go there.
    let place = |chosen: &mut Vec<Gate>,
                 lifts: &mut BTreeMap<usize, f64>,
                 want: f64,
                 apart: f64,
                 allow: &dyn Fn(f64) -> bool|
     -> bool {
        let mut pick: Option<(f64, f64, BTreeMap<usize, f64>)> = None;
        let mut s = jmax(0.0, want - GATE_LOOK);
        while s <= jmin(l_total, want + GATE_LOOK) {
            let ok = chosen.iter().all(|g| (g.s - s).abs() >= apart) && fits_at(s);
            if ok && allow(s) {
                let score = square_at(s).1 * 200.0 + (s - want).abs();
                if pick.as_ref().is_none_or(|p| score < p.1)
                    && let Some(lift) = liftable(lifts, s)
                {
                    pick = Some((s, score, lift));
                }
            }
            s += 4.0;
        }
        let Some((s, _, lift)) = pick else {
            return false;
        };
        lifts.extend(lift);
        chosen.push(Gate {
            s,
            p: point_at(middle, s, &ls).p,
            across: square_at(s).0,
        });
        true
    };
    // The junction's: the nearest the main town, where a road from the town could climb to it.
    let bx = &site.areas[0].rect;
    let reach = |s: f64| {
        let p = point_at(middle, s, &ls).p;
        let q: Pt = [
            jmax(bx.x, jmin(bx.x + bx.w, p[0])),
            jmax(bx.z, jmin(bx.z + bx.d, p[1])),
        ];
        (site.height_at(p[0], p[1]) - site.height_at(q[0], q[1])).abs()
            <= REACHABLE * COUNTRY_GRADE * dist(p, q)
    };
    let mut by_town: Vec<(f64, f64)> = ls
        .iter()
        .enumerate()
        .filter(|(i, _)| i % 8 == 0)
        .map(|(i, &s)| (s, dist(middle[i], town)))
        .collect();
    by_town.sort_by(|a, b| {
        (a.1 - b.1)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(
                (a.0 - b.0)
                    .partial_cmp(&0.0)
                    .unwrap_or(std::cmp::Ordering::Equal),
            )
    });
    for &(s, _) in &by_town {
        if place(&mut chosen, &mut lifts, s, 0.0, &reach) {
            break;
        }
        if dist(point_at(middle, s, &ls).p, town) > TOWN_REACH * 2.5 {
            break;
        }
    }
    if chosen.is_empty() {
        return chosen;
    }
    // Then by the villages across it from the town, then in the middle of the longest stretch left.
    let side_of = |p: Pt| nearest(middle, p[0], p[1], Some(&ls)).side;
    let town_side = side_of(town);
    let apart = jmax(GATE_APART, JUNCTION_REACH + GATE_LOOK);
    for v in &site.areas[1..] {
        if chosen.len() >= GATES {
            break;
        }
        if side_of(v.centre) == town_side {
            continue;
        }
        place(
            &mut chosen,
            &mut lifts,
            nearest(middle, v.centre[0], v.centre[1], Some(&ls)).s,
            apart,
            &|_| true,
        );
    }
    while chosen.len() < GATES {
        let mut cuts = vec![0.0];
        let mut ss: Vec<f64> = chosen.iter().map(|g| g.s).collect();
        ss.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        cuts.extend(ss);
        cuts.push(l_total);
        let mut longest = [0.0, 0.0];
        for k in 0..cuts.len() - 1 {
            if cuts[k + 1] - cuts[k] > longest[1] - longest[0] {
                longest = [cuts[k], cuts[k + 1]];
            }
        }
        if longest[1] - longest[0] < apart * 2.0 {
            break;
        }
        if !place(
            &mut chosen,
            &mut lifts,
            (longest[0] + longest[1]) / 2.0,
            apart,
            &|_| true,
        ) {
            break;
        }
    }
    chosen
}

/// The land cells the country roads keep off: `BAND` m of the middle line, wider about the junction's gate, but the
/// gates and by the areas.
fn blocked_of(middle: &[Pt], gates: &[Gate], land: &Cells, areas: &[Area]) -> Vec<u8> {
    let (gw, gd) = (land.gw as i64, land.gd as i64);
    let mut out = vec![0u8; land.gw * land.gd];
    let ls = lengths(middle);
    let junction = &gates[0];
    let open = |c: Pt| areas.iter().all(|a| off_rect(&a.rect, c) >= AREA_OPEN);
    for i in (0..middle.len()).step_by(2) {
        land.mark(
            &mut out,
            middle[i],
            if (ls[i] - junction.s).abs() <= JUNCTION_REACH {
                JUNCTION_BAND
            } else {
                BAND
            },
            Some(&open),
        );
    }
    for (k, g) in gates.iter().enumerate() {
        let reach = (if k == 0 { JUNCTION_BAND } else { BAND }) + CELL * 2.0;
        let (cx, cz) = (
            (g.p[0] / CELL).floor() as i64,
            (g.p[1] / CELL).floor() as i64,
        );
        let (dx, dz) = (g.across[0] as i64, g.across[1] as i64);
        let n = (reach / (CELL * pmath::hypot(g.across[0], g.across[1]))).ceil() as i64 + 1;
        let mut clear = |x: i64, z: i64| {
            if x >= 0 && z >= 0 && x < gw && z < gd {
                out[(z * gw + x) as usize] = 0;
            }
        };
        for j in -n..=n {
            clear(cx + j * dx, cz + j * dz);
            // (A diagonal way through two cells wide: no corner of a blocked cell cut.)
            if dx != 0 && dz != 0 {
                clear(cx + j * dx + dx, cz + j * dz);
            }
        }
    }
    out
}

/// Where a road under the motorway at its junction's gate runs through it: the gate's cells' ends either side, the
/// near one on the side `town` is on, and the way across from it.
pub fn gate_ends(route: &MotorwayRoute, town: Pt) -> (Pt, Pt, Pt) {
    let g = &route.gates[0];
    let c: Pt = [
        ((g.p[0] / CELL).floor() + 0.5) * CELL,
        ((g.p[1] / CELL).floor() + 0.5) * CELL,
    ];
    let l = pmath::hypot(g.across[0], g.across[1]);
    let mut dir: Pt = [g.across[0] / l, g.across[1] / l];
    if (town[0] - c[0]) * dir[0] + (town[1] - c[1]) * dir[1] > 0.0 {
        dir = [-dir[0], -dir[1]];
    }
    let reach = (((JUNCTION_BAND + CELL * 2.0) / (CELL * l)).ceil() + 1.0) * CELL * l;
    (
        [c[0] - dir[0] * reach, c[1] - dir[1] * reach],
        [c[0] + dir[0] * reach, c[1] + dir[1] * reach],
        dir,
    )
}

/// Where each road of `roads` (not a motorway's, a ramp or a trail) crosses middle line `middle`, in the roads' order.
pub fn crossings(middle: &[Pt], roads: &[RoadPlan]) -> Vec<Crossing> {
    let grid = segment_grid(middle);
    let lm = lengths(middle);
    let mut out: Vec<Crossing> = Vec::new();
    for (ri, r) in roads.iter().enumerate() {
        if is_separated(r.kind) || r.kind == Some(RoadKind::Trail) {
            continue;
        }
        let lr = lengths(&r.points);
        for j in 0..r.points.len().saturating_sub(1) {
            let (p, q) = (r.points[j], r.points[j + 1]);
            let mut seen: Vec<usize> = Vec::new();
            for cz in (jmin(p[1], q[1]) / SEG_CELL).floor() as i64
                ..=(jmax(p[1], q[1]) / SEG_CELL).floor() as i64
            {
                for cx in (jmin(p[0], q[0]) / SEG_CELL).floor() as i64
                    ..=(jmax(p[0], q[0]) / SEG_CELL).floor() as i64
                {
                    for &e in grid.get(&grid_key(cx, cz)).map_or(&[][..], |v| &v[..]) {
                        let k = e - 1;
                        if seen.contains(&k) {
                            continue;
                        }
                        seen.push(k);
                        let (a, b) = (middle[k], middle[k + 1]);
                        let Some(hit) = segment_cross(p, q, a, b) else {
                            continue;
                        };
                        if hit.t < 0.0 || hit.t >= 1.0 || hit.u < 0.0 || hit.u >= 1.0 {
                            continue;
                        }
                        out.push(Crossing {
                            road: ri,
                            s: lr[j] + hit.t * (lr[j + 1] - lr[j]),
                            m: lm[k] + hit.u * (lm[k + 1] - lm[k]),
                            angle: segment_angle(p, q, a, b),
                        });
                    }
                }
            }
        }
    }
    out.sort_by(|x, y| {
        x.road
            .cmp(&y.road)
            .then(x.s.partial_cmp(&y.s).unwrap_or(std::cmp::Ordering::Equal))
    });
    out
}

/// The motorway as laid (`finish_motorway`): its roads (two carriageways, then its ramps), and per road it passes over
/// (by index, in the order first met), the carriageways it passes under (`base` on) and where along that road.
#[derive(Clone, Debug, PartialEq)]
pub struct MotorwayLaid {
    pub roads: Vec<RoadPlan>,
    pub under: Vec<(usize, Vec<(usize, f64)>)>,
    pub junction: usize,
    pub crossings: Vec<Crossing>,
}

/// The motorway laid on `route` over the roads laid since (`roads`, its own go at index `base` on): raised where each
/// road crosses under it, bridged over its water, its half-diamond on the crossing nearest the main town (`town`) that
/// has room, at its junction's gate (`gates`' first). Named by `name`. None if no crossing there has room for its
/// junction, or its profile can't stand clear over the roads under it on the land `height` (`clears_under`).
#[allow(clippy::too_many_arguments)]
pub fn finish_motorway(
    route: &MotorwayRoute,
    roads: &[RoadPlan],
    wet: &dyn Fn(f64, f64) -> bool,
    town: Pt,
    base: usize,
    name: &mut dyn FnMut(&str) -> String,
    height: Option<&dyn Fn(f64, f64) -> f64>,
) -> Option<MotorwayLaid> {
    let found = crossings(&route.middle, roads);
    let lm = lengths(&route.middle);
    let far: Vec<f64> = found
        .iter()
        .map(|c| dist(point_at(&route.middle, c.m, &lm).p, town))
        .collect();
    let mut by_town: Vec<usize> = (0..found.len()).collect();
    by_town.sort_by(|&a, &b| {
        (far[a] - far[b])
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(found[a].road.cmp(&found[b].road))
    });
    if !clears_under(route, &found, roads, wet, height) {
        return None;
    }
    let index = RoadIndex::new(roads);
    for ci in by_town {
        let c = &found[ci];
        if roads[c.road].kind == Some(RoadKind::Trail)
            || c.angle < CROSS_ANGLE
            || (c.m - route.gates[0].s).abs() > GATE_APART / 2.0
        {
            continue;
        }
        let Some((off, on, _)) = half_diamond(route, ci, &found, roads, &index, wet) else {
            continue;
        };
        let ways = [
            decked(&route.ways[0], &found, roads, wet),
            decked(&route.ways[1], &found, roads, wet),
        ];
        let dir = compass(&route.middle);
        let named = |mut r: RoadPlan, n: String| {
            r.name = Some(n);
            r
        };
        let mut laid = Vec::with_capacity(4);
        laid.push(named(
            ways[0].0.clone(),
            name(&format!("{} {}", route.name, dir[0])),
        ));
        laid.push(named(
            ways[1].0.clone(),
            name(&format!("{} {}", route.name, dir[1])),
        ));
        laid.push(named(
            off,
            name(&format!(
                "{} Junction {} Exit",
                route.name,
                js::number_to_string(route.junction)
            )),
        ));
        laid.push(named(
            on,
            name(&format!(
                "{} Junction {} Entry",
                route.name,
                js::number_to_string(route.junction)
            )),
        ));
        let mut under: Vec<(usize, Vec<(usize, f64)>)> = Vec::new();
        for (k, w) in ways.iter().enumerate() {
            for &(road, s) in &w.1 {
                match under.iter_mut().find(|e| e.0 == road) {
                    Some(e) => e.1.push((base + k, s)),
                    None => under.push((road, vec![(base + k, s)])),
                }
            }
        }
        for (_, list) in &mut under {
            list.sort_by(|a, b| {
                (a.1 - b.1)
                    .partial_cmp(&0.0)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then(a.0.cmp(&b.0))
            });
        }
        return Some(MotorwayLaid {
            roads: laid,
            under,
            junction: c.road,
            crossings: found,
        });
    }
    None
}

/// Which way each carriageway's cars go, by the compass.
fn compass(middle: &[Pt]) -> [&'static str; 2] {
    let (a, b) = (middle[0], middle[middle.len() - 1]);
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    // (North is -z.)
    if dx.abs() >= dz.abs() {
        if dx > 0.0 {
            ["Eastbound", "Westbound"]
        } else {
            ["Westbound", "Eastbound"]
        }
    } else if dz > 0.0 {
        ["Southbound", "Northbound"]
    } else {
        ["Northbound", "Southbound"]
    }
}

/// Carriageway `way` with its decks (`raised` over each road crossing it, `bridge` over its water, `crosses`), and
/// where along each road it crosses it is.
/// Whether its profile (`profile_within`, at its kind's own grade and `CUT_MAX_MOTORWAY`: the limits the built land is
/// held to) still fits with its deck `CROSS_CLEAR` m over each road crossing under it (`found`) as low as that road could
/// lie there: within its grade and its cut (`cut_most_of`, a mountain country road's at most) of the land all along it.
/// Not judged without the land (`height`).
fn clears_under(
    route: &MotorwayRoute,
    found: &[Crossing],
    roads: &[RoadPlan],
    wet: &dyn Fn(f64, f64) -> bool,
    height: Option<&dyn Fn(f64, f64) -> f64>,
) -> bool {
    let Some(height) = height else {
        return true;
    };
    let heights = &route.heights;
    let mut lift: BTreeMap<usize, f64> = BTreeMap::new();
    for c in found {
        let r = &roads[c.road];
        let kind = r.kind.unwrap_or(RoadKind::Street);
        let (grade, cut) = (ROAD_KIND[kind as usize].grade, cut_most_of(kind, true));
        let ls = lengths(&r.points);
        let mut low = f64::NEG_INFINITY;
        for (j, &[x, z]) in r.points.iter().enumerate() {
            if !wet(x, z) {
                low = jmax(low, height(x, z) - cut - grade * (ls[j] - c.s).abs());
            }
        }
        let k0 = js::round(c.m / STEP) as i64;
        for k in k0 - 3..=k0 + 3 {
            if k >= 0 && (k as usize) < heights.len() && !heights[k as usize].is_nan() {
                let k = k as usize;
                let was = lift.get(&k).copied().unwrap_or(-CUT_MAX_MOTORWAY);
                lift.insert(k, jmax(was, low + CROSS_CLEAR - heights[k]));
            }
        }
    }
    profile_within(
        heights,
        &lift,
        ROAD_KIND[RoadKind::Motorway as usize].grade,
        CUT_MAX_MOTORWAY,
    )
    .is_some()
}

fn decked(
    way: &RoadPlan,
    found: &[Crossing],
    roads: &[RoadPlan],
    wet: &dyn Fn(f64, f64) -> bool,
) -> (RoadPlan, Vec<(usize, f64)>) {
    let ls = lengths(&way.points);
    let l_total = ls[ls.len() - 1];
    let mut crosses: Vec<(usize, f64, f64)> = Vec::new();
    let mut spans: Vec<[f64; 2]> = Vec::new();
    for c in found {
        let r = &roads[c.road];
        let Some((s, u, angle)) = cross_one(&way.points, &r.points) else {
            continue;
        };
        let half = jmax(
            OVER_HALF,
            (r.width / 2.0 + 8.0) / jmax(0.3, pmath::sin(angle)) + 4.0,
        );
        crosses.push((c.road, round2(s), round2(u)));
        spans.push([jmax(0.0, s - half), jmin(l_total, s + half)]);
    }
    let mut out = way.clone();
    let raised: Vec<[f64; 2]> = merge_spans(&spans, MERGE_SPANS)
        .into_iter()
        .map(|[a, b]| [round2(a), round2(b)])
        .collect();
    if !raised.is_empty() {
        out.raised = Some(raised);
    }
    let runs = wet_runs(&way.points, wet, &ls);
    if !runs.is_empty() {
        let decks: Vec<[f64; 2]> = runs
            .iter()
            .map(|&(s0, s1, _, _)| {
                // (A deck out to its end reaches it: rounded up, not down short of it, the last metre over the water off it.)
                [
                    round2(jmax(0.0, s0 - DECK_PAST)),
                    if s1 + DECK_PAST >= l_total {
                        (l_total * 100.0).ceil() / 100.0
                    } else {
                        round2(s1 + DECK_PAST)
                    },
                ]
            })
            .collect();
        out.bridge = Some(decks[0]);
        if decks.len() > 1 {
            out.bridges = Some(decks[1..].to_vec());
        }
    }
    if !crosses.is_empty() {
        crosses.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        out.crosses = Some(
            crosses
                .iter()
                .map(|&(road, s, _)| RoadCrossing {
                    road: road as f64,
                    s,
                })
                .collect(),
        );
    }
    let under = crosses.iter().map(|&(road, _, u)| (road, u)).collect();
    (out, under)
}

/// Where polyline `a` crosses polyline `b` first (the first of `a`'s segments that does, the first of `b`'s on it):
/// along each (m), and how square (radians from along).
fn cross_one(a: &[Pt], b: &[Pt]) -> Option<(f64, f64, f64)> {
    let grid = segment_grid(a);
    let mut best: Option<(usize, usize, f64, f64)> = None;
    for j in 0..b.len().saturating_sub(1) {
        let (c, d) = (b[j], b[j + 1]);
        let mut tried: Vec<usize> = Vec::new();
        for cz in (jmin(c[1], d[1]) / SEG_CELL).floor() as i64
            ..=(jmax(c[1], d[1]) / SEG_CELL).floor() as i64
        {
            for cx in (jmin(c[0], d[0]) / SEG_CELL).floor() as i64
                ..=(jmax(c[0], d[0]) / SEG_CELL).floor() as i64
            {
                for &e in grid.get(&grid_key(cx, cz)).map_or(&[][..], |v| &v[..]) {
                    let i = e - 1;
                    if tried.contains(&i) || best.is_some_and(|b| i >= b.0) {
                        continue;
                    }
                    tried.push(i);
                    let (p, q) = (a[i], a[i + 1]);
                    if jmax(c[0], d[0]) < jmin(p[0], q[0])
                        || jmin(c[0], d[0]) > jmax(p[0], q[0])
                        || jmax(c[1], d[1]) < jmin(p[1], q[1])
                        || jmin(c[1], d[1]) > jmax(p[1], q[1])
                    {
                        continue;
                    }
                    let Some(hit) = segment_cross(p, q, c, d) else {
                        continue;
                    };
                    if hit.t < 0.0 || hit.t > 1.0 || hit.u < 0.0 || hit.u > 1.0 {
                        continue;
                    }
                    best = Some((i, j, hit.t, hit.u));
                }
            }
        }
    }
    let (i, j, t, u) = best?;
    let (la, lb) = (lengths(a), lengths(b));
    Some((
        la[i] + t * (la[i + 1] - la[i]),
        lb[j] + u * (lb[j + 1] - lb[j]),
        segment_angle(a[i], a[i + 1], b[j], b[j + 1]),
    ))
}

/// The half-diamond at crossing `found[ci]`: an off-ramp from one carriageway and an on-ramp onto the other, both on
/// one side of the road under it; None if neither side has room.
pub fn half_diamond(
    route: &MotorwayRoute,
    ci: usize,
    found: &[Crossing],
    roads: &[RoadPlan],
    index: &RoadIndex,
    wet: &dyn Fn(f64, f64) -> bool,
) -> Option<(RoadPlan, RoadPlan, i8)> {
    let c = &found[ci];
    let middle = &route.middle;
    let lm = lengths(middle);
    let l_total = lm[lm.len() - 1];
    let under = &roads[c.road];
    let lu = lengths(&under.points);
    let sides: [i8; 2] = if c.m > l_total / 2.0 {
        [-1, 1]
    } else {
        [1, -1]
    };
    for side in sides {
        // (Side -1: off the first carriageway and onto the second; side +1: off the second and onto the first.)
        let off_way = if side < 0 { 0 } else { 1 };
        let mut ramps: Vec<RoadPlan> = Vec::new();
        for k in [off_way, 1 - off_way] {
            let lane = if k == 0 { -1.0 } else { 1.0 };
            let Some(ramp) = ramp_of(middle, &lm, c, side as f64, lane, under, &lu) else {
                break;
            };
            let pts: Vec<Pt> = if k == off_way {
                ramp
            } else {
                ramp.into_iter().rev().collect()
            };
            ramps.push(RoadPlan {
                points: pts.iter().map(|&[x, z]| [round2(x), round2(z)]).collect(),
                width: RAMP_WIDTH,
                ends: if k == off_way {
                    [RoadEnd::Merge, RoadEnd::Join]
                } else {
                    [RoadEnd::Join, RoadEnd::Merge]
                },
                name: None,
                lots: None,
                island: None,
                kind: Some(RoadKind::Ramp),
                area: None,
                bridge: None,
                bridges: None,
                oneway: Some(1),
                raised: None,
                crosses: None,
            });
        }
        if ramps.len() < 2 {
            continue;
        }
        // (Room for both: dry, clear of every road but its own two, of the motorway's other crossings, of junctions.)
        let along = [
            c.m + side as f64 * (RAMP_ALONG + 15.0),
            c.m - side as f64 * 10.0,
        ];
        let (amin, amax) = (jmin(along[0], along[1]), jmax(along[0], along[1]));
        if amin < 10.0 || amax > l_total - 10.0 {
            continue;
        }
        if found
            .iter()
            .enumerate()
            .any(|(oi, o)| oi != ci && o.m >= amin - 20.0 && o.m <= amax + 20.0)
        {
            continue;
        }
        let ends = [under.points[0], under.points[under.points.len() - 1]];
        let fits = ramps.iter().all(|r| {
            let ls = lengths(&r.points);
            let joins_first = r.ends[0] == RoadEnd::Join;
            let tee = if joins_first {
                r.points[0]
            } else {
                r.points[r.points.len() - 1]
            };
            r.points.iter().enumerate().all(|(i, p)| {
                if wet(p[0], p[1]) {
                    return false;
                }
                let from_t = if joins_first {
                    ls[i]
                } else {
                    ls[ls.len() - 1] - ls[i]
                };
                if from_t < 12.0 {
                    return true;
                }
                match index.nearest(p[0], p[1], Some(RAMP_WIDTH / 2.0 + 7.0 + 4.0)) {
                    None => true,
                    Some(near) => near.road == c.road && from_t < 30.0,
                }
            }) && !roads.iter().enumerate().any(|(i, o)| {
                i != c.road
                    && o.kind != Some(RoadKind::Trail)
                    && [o.points[0], o.points[o.points.len() - 1]]
                        .iter()
                        .any(|&e| {
                            dist(e, tee) < TEE_APART && !ends.iter().any(|&u| dist(u, e) < 1.0)
                        })
            })
        });
        if !fits {
            continue;
        }
        let mut it = ramps.into_iter();
        let (off, on) = (it.next()?, it.next()?);
        return Some((off, on, side));
    }
    None
}

/// A ramp's points from its merge to its T (see the TS's `rampOf`); None if the road under it doesn't run on far
/// enough past the carriageway there, or meets the ramp too slantingly.
fn ramp_of(
    middle: &[Pt],
    lm: &[f64],
    c: &Crossing,
    side: f64,
    lane: f64,
    under: &RoadPlan,
    lu: &[f64],
) -> Option<Vec<Pt>> {
    // A point `a` m along from the crossing (on `side`), `b` m out to the carriageway's right from its middle.
    let at = |a: f64, b: f64| -> Pt {
        let pa = point_at(middle, c.m + side * a, lm);
        let r = right_of(pa.t);
        let out = lane * (APART / 2.0 + b);
        [pa.p[0] + r[0] * out, pa.p[1] + r[1] * out]
    };
    let l_u = lu[lu.len() - 1];
    let off = |s: f64| -> (f64, f64) {
        let p = point_at(&under.points, s, lu).p;
        let m = nearest_on(middle, lm, p[0], p[1]);
        let pa = point_at(middle, m.s, lm);
        let r = right_of(pa.t);
        (
            (p[0] - pa.p[0]) * r[0] + (p[1] - pa.p[1]) * r[1],
            (m.s - c.m) * side,
        )
    };
    // Where the road under it is `want` m across the middle line, nearest the crossing; None if it ends first.
    let tee_at = |want: f64| -> Option<(f64, f64)> {
        for dir in [1.0, -1.0] {
            let mut s = c.s;
            while s >= 0.0 && s <= l_u {
                let (across, along) = off(s);
                if across.abs() > want.abs() + 1.0 {
                    break;
                }
                if sign(across) == sign(want) && across.abs() >= want.abs() {
                    return if s < 15.0 || s > l_u - 15.0 {
                        None
                    } else {
                        Some((s, along))
                    };
                }
                s += dir * 0.5;
            }
        }
        None
    };
    for out in RAMP_TS {
        let Some((ts, t0)) = tee_at(lane * (APART / 2.0 + out)) else {
            continue;
        };
        for run_in in RAMP_INS {
            let ctrl = [
                at(t0 + RAMP_ALONG, 0.0),
                at(t0 + RAMP_ALONG - 12.0, 0.6),
                at(t0 + RAMP_ALONG - RAMP_TAPER / 2.0, RAMP_BESIDE / 2.0),
                at(t0 + RAMP_ALONG - RAMP_TAPER, RAMP_BESIDE),
                at(t0 + run_in, RAMP_BESIDE),
                point_at(&under.points, ts, lu).p,
            ];
            let pts = curve(&ctrl, 1.0, false);
            let ls = lengths(&pts);
            let len = ls[ls.len() - 1];
            if len < RAMP_LENGTH[0] || len > RAMP_LENGTH[1] {
                continue;
            }
            // (At its T, square enough to the road under it.)
            let t = point_at(&under.points, ts, lu).t;
            let e = pts.len() - 1;
            let (a, b) = (pts[e.saturating_sub(8)], pts[e]);
            let l = dist(a, b);
            let l = if l == 0.0 { 1.0 } else { l };
            if (((b[0] - a[0]) * t[1] - (b[1] - a[1]) * t[0]) / l).abs() >= pmath::sin(MEET + 0.05)
            {
                return Some(pts);
            }
        }
    }
    None
}

/// What is wrong with a world's motorway as laid (its carriageways and ramps among `roads`): none if all is well.
pub fn motorway_problems(roads: &[RoadPlan]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let name = |r: &RoadPlan| r.name.clone().unwrap_or_else(|| "undefined".into());
    let ways: Vec<usize> = (0..roads.len())
        .filter(|&i| roads[i].kind == Some(RoadKind::Motorway))
        .collect();
    let ramps: Vec<usize> = (0..roads.len())
        .filter(|&i| roads[i].kind == Some(RoadKind::Ramp))
        .collect();
    if ways.is_empty() {
        return out;
    }
    if ways.len() != 2 {
        out.push(format!("{} carriageways", ways.len()));
    }
    if ramps.len() != 2 {
        out.push(format!("{} ramps", ramps.len()));
    }
    let len = |pts: &[Pt]| {
        let ls = lengths(pts);
        ls[ls.len() - 1]
    };
    // Traffic on the right as the game shows it: each carriageway's other on the left of the way its cars go.
    for &i in &ways {
        let r = &roads[i];
        let ls = lengths(&r.points);
        let pa = point_at(&r.points, ls[ls.len() - 1] / 2.0, &ls);
        let one = r.oneway.unwrap_or(1) as f64;
        let go: Pt = [pa.t[0] * one, pa.t[1] * one];
        let Some(&other) = ways.iter().find(|&&j| j != i) else {
            continue;
        };
        let op = &roads[other].points;
        let q = nearest(op, pa.p[0], pa.p[1], None);
        let qp = point_at(op, q.s, &lengths(op)).p;
        let left = (qp[1] - pa.p[1]) * go[0] - (qp[0] - pa.p[0]) * go[1];
        if left <= 0.0 {
            out.push(format!("{}: the other carriageway on its right", name(r)));
        }
    }
    for &i in &ramps {
        let r = &roads[i];
        // (Never across a carriageway.)
        let inner = &r.points
            [3.min(r.points.len())..r.points.len().saturating_sub(3).max(3.min(r.points.len()))];
        for &j in &ways {
            if cross_one(inner, &roads[j].points).is_some() {
                out.push(format!("{} crosses {}", name(r), name(&roads[j])));
            }
        }
        let Some((e, _, way)) = merge_of(roads, r) else {
            out.push(format!("{}: no merge", name(r)));
            continue;
        };
        let Some((wi, wdist, ws)) = way.filter(|w| w.1 <= roads[w.0].width / 2.0) else {
            out.push(format!("{}: its merge off its carriageway", name(r)));
            continue;
        };
        let _ = wdist;
        let w = &roads[wi];
        let t = point_at(&w.points, ws, &lengths(&w.points)).t;
        let one = w.oneway.unwrap_or(1) as f64;
        let go: Pt = [t[0] * one, t[1] * one];
        let rl = len(&r.points);
        let mid = point_at(&r.points, rl / 2.0, &lengths(&r.points)).p;
        let q = point_at(
            &w.points,
            nearest(&w.points, mid[0], mid[1], None).s,
            &lengths(&w.points),
        )
        .p;
        if (mid[0] - q[0]) * go[1] - (mid[1] - q[1]) * go[0] <= 0.0 {
            out.push(format!("{}: on its carriageway's left", name(r)));
        }
        // (Off a carriageway it leaves it, onto one it joins it, the way its cars go.)
        let rt = point_at(
            &r.points,
            if e == 0 { 1.0 } else { rl - 1.0 },
            &lengths(&r.points),
        )
        .t;
        if rt[0] * go[0] + rt[1] * go[1] < 0.5 {
            out.push(format!("{}: against its carriageway's way", name(r)));
        }
    }
    out
}

/// Where ramp `ramp` merges with the motorway: which of its ends, there, and the carriageway nearest there (its
/// index, how far its middle is, where along it). None: no end of it merges.
pub fn merge_of(roads: &[RoadPlan], ramp: &RoadPlan) -> Option<Merge> {
    let e = ramp.ends.iter().position(|&x| x == RoadEnd::Merge)?;
    let at = if e == 0 {
        ramp.points[0]
    } else {
        ramp.points[ramp.points.len() - 1]
    };
    let mut way: Option<(usize, f64, f64)> = None;
    for (j, r) in roads.iter().enumerate() {
        if r.kind != Some(RoadKind::Motorway) {
            continue;
        }
        let n = nearest(&r.points, at[0], at[1], None);
        if way.is_none_or(|w| n.dist < w.1) {
            way = Some((j, n.dist, n.s));
        }
    }
    Some((e, at, way))
}

#[cfg(test)]
mod tests {
    //! web/tests/motorway.test.ts, the same cases and values.
    use super::*;

    fn off_rect_t(r: &Rect, [x, z]: Pt) -> f64 {
        (r.x - x)
            .max(0.0)
            .max(x - r.x - r.w)
            .hypot((r.z - z).max(0.0).max(z - r.z - r.d))
    }
    fn len(r: &RoadPlan) -> f64 {
        let ls = lengths(&r.points);
        ls[ls.len() - 1]
    }
    fn edge(p: Pt, w: f64, d: f64) -> i64 {
        edge_of(p, w, d)
    }
    fn pt(pts: &[Pt], s: f64) -> crate::roads::PointAt {
        point_at(pts, s, &lengths(pts))
    }

    /// A land `w` × `d` with height `h` and water where `wet` says, a town's box in its middle.
    struct Site {
        land: Cells,
        areas: Vec<Area>,
        wet: Box<dyn Fn(f64, f64) -> bool>,
    }
    fn site(
        w: f64,
        d: f64,
        h: impl Fn(f64, f64) -> f64,
        wet: impl Fn(f64, f64) -> bool + 'static,
    ) -> Site {
        let mut land = Cells::new(w, d);
        for i in 0..land.gw * land.gd {
            let [x, z] = land.centre(i);
            land.height[i] = h(x, z) as f32;
            land.water[i] = u8::from(wet(x, z));
        }
        let rect = Rect {
            x: w / 2.0 - 100.0,
            z: d / 2.0 - 100.0,
            w: 200.0,
            d: 200.0,
            look: None,
        };
        Site {
            land,
            areas: vec![Area {
                rect,
                centre: [w / 2.0, d / 2.0],
            }],
            wet: Box::new(wet),
        }
    }
    impl Site {
        fn on<'a>(&'a self, areas: &'a [Area]) -> MotorwaySite<'a> {
            MotorwaySite {
                land: &self.land,
                height: None,
                areas,
                roads: &[],
                wet: &*self.wet,
                seed: 7.0,
                room: None,
                skip: None,
            }
        }
        fn route(&self) -> Result<MotorwayRoute, String> {
            route_motorway(&self.on(&self.areas))
        }
    }
    fn flat() -> Site {
        site(832.0, 832.0, |_, _| 0.0, |_, _| false)
    }

    #[test]
    fn on_open_flat_land_edge_to_edge_past_the_town_clear_of_it() {
        let s = flat();
        let route = s.route().unwrap();
        let middle = &route.middle;
        assert_eq!(
            (edge(middle[0], 832.0, 832.0) + 2) % 4,
            edge(middle[middle.len() - 1], 832.0, 832.0)
        );
        for w in &route.ways {
            assert_eq!(w.kind, Some(RoadKind::Motorway));
            assert_eq!(w.ends, [RoadEnd::Out, RoadEnd::Out]);
            assert!(edge(w.points[0], 832.0, 832.0) >= 0);
            assert!(edge(w.points[w.points.len() - 1], 832.0, 832.0) >= 0);
            assert!(sharpest_turn(&w.points, 25.0).angle < 25.0 / BEND_RADIUS + 0.01);
        }
        let near = middle
            .iter()
            .map(|&p| off_rect_t(&s.areas[0].rect, p))
            .fold(f64::INFINITY, f64::min);
        assert!(near >= TOWN_CLEAR + APART);
        assert!(near <= TOWN_REACH);
    }

    #[test]
    fn two_carriageways_apart_m_apart_laid_for_traffic_on_the_right() {
        let route = flat().route().unwrap();
        let [a, b] = &route.ways;
        let mid = pt(&a.points, len(a) / 2.0).p;
        assert!((nearest(&b.points, mid[0], mid[1], None).dist - APART).abs() < 0.05);
        assert_eq!([a.oneway, b.oneway], [Some(1), Some(-1)]);
        assert_eq!(motorway_problems(&route.ways), vec!["0 ramps".to_string()]);
    }

    #[test]
    fn the_country_roads_keep_off_it_but_at_its_gates_the_junctions_the_nearest_the_town() {
        let s = flat();
        let route = s.route().unwrap();
        let (blocked, gates, middle) = (&route.blocked, &route.gates, &route.middle);
        assert!(!gates.is_empty() && gates.len() <= 3);
        let town = s.areas[0].centre;
        let nearest_s = nearest(middle, town[0], town[1], None).s;
        assert!((gates[0].s - nearest_s).abs() < 120.0);
        let ls = lengths(middle);
        for k in (0..middle.len()).step_by(10) {
            let at_gate = gates.iter().any(|g| (g.s - ls[k]).abs() < 6.0);
            if !at_gate && ls[k] > 20.0 && ls[k] < ls[ls.len() - 1] - 20.0 {
                assert_eq!(blocked[s.land.cell(middle[k][0], middle[k][1])], 1);
            }
        }
        for g in gates {
            assert_eq!(blocked[s.land.cell(g.p[0], g.p[1])], 0);
        }
    }

    #[test]
    fn the_same_land_the_same_course() {
        let (a, b) = (flat().route().unwrap(), flat().route().unwrap());
        assert_eq!(a.ways, b.ways);
        assert_eq!(a.gates, b.gates);
    }

    #[test]
    fn none_on_an_island_with_a_wide_sea_round_it_nor_up_a_mountainside() {
        let island = site(
            832.0,
            832.0,
            |_, _| 0.0,
            |x, z| (x - 416.0).hypot(z - 416.0) > 300.0,
        )
        .route();
        assert!(island.unwrap_err().starts_with("No motorway: "));
        let steep = site(832.0, 832.0, |x, z| (x + z) * 0.2, |_, _| false).route();
        assert!(steep.unwrap_err().contains("climbs too steeply"));
    }

    #[test]
    fn on_an_island_a_strait_off_the_worlds_edge_out_over_it_on_a_bridge_at_either_end() {
        let wet = |x: f64, z: f64| x.min(z).min(832.0 - x).min(832.0 - z) < 60.0;
        let route = site(832.0, 832.0, |_, _| 0.0, wet).route().unwrap();
        let m = &route.middle;
        assert!(wet(m[0][0], m[0][1]) && wet(m[m.len() - 1][0], m[m.len() - 1][1]));
        assert!(m[80..m.len() - 80].iter().all(|p| !wet(p[0], p[1])));
        for g in &route.gates {
            assert!(!wet(g.p[0], g.p[1]));
        }
    }

    #[test]
    fn the_villages_after_it_keep_clear_of_it_its_gates_chosen_again_by_them() {
        let s = flat();
        let route = s.route().unwrap();
        let (middle, gates) = (&route.middle, &route.gates);
        let ls = lengths(middle);
        let l = ls[ls.len() - 1];
        let bx = |sa: f64, off: f64, side: f64| {
            let pa = point_at(middle, sa, &ls);
            let (cx, cz) = (
                pa.p[0] - pa.t[1] * (off + 50.0) * side,
                pa.p[1] + pa.t[0] * (off + 50.0) * side,
            );
            Rect {
                x: cx - 50.0,
                z: cz - 50.0,
                w: 100.0,
                d: 100.0,
                look: None,
            }
        };
        let far = if gates[0].s > l / 2.0 {
            120.0
        } else {
            l - 120.0
        };
        let clear = |r: &Rect| clear_of_motorway(middle, gates, r);
        assert!(!clear(&bx(far, 10.0, 1.0)));
        assert!(clear(&bx(far, HAMLET_CLEAR + APART + 15.0, 1.0)));
        assert!(!clear(&bx(gates[0].s, HAMLET_CLEAR + APART + 15.0, 1.0)));
        assert!(clear(&bx(gates[0].s, 90.0, 1.0)));
        let villages: Vec<Area> = [bx(far, 60.0, 1.0), bx(far, 60.0, -1.0)]
            .into_iter()
            .map(|rect| Area {
                centre: [rect.x + 50.0, rect.z + 50.0],
                rect,
            })
            .collect();
        let areas: Vec<Area> = s
            .areas
            .iter()
            .cloned()
            .chain(villages.iter().cloned())
            .collect();
        let again = with_villages(&route, &s.on(&areas));
        assert_eq!(again.gates[0], gates[0]);
        assert_eq!(&again.middle, middle);
        for v in &villages {
            assert_eq!(again.blocked[s.land.cell(v.centre[0], v.centre[1])], 0);
        }
    }

    #[test]
    fn its_profile_within_its_grade_cut_and_filled_no_more_than_it_may_lifted_where_a_road_passes_under()
     {
        let none = BTreeMap::new();
        assert_eq!(profile_of(&[0.0; 4], &none).unwrap().1, 0.0);
        // (A 20 m step: no profile within 5 % and 7 m of cut and fill over 4 m.)
        assert!(profile_of(&[0.0, 0.0, 20.0, 20.0], &none).is_none());
        let flat = vec![0.0; 80];
        let (y, _) = profile_of(&flat, &BTreeMap::from([(40, 6.6)])).unwrap();
        assert!(y[40] >= 6.6);
        for k in 1..flat.len() {
            assert!((y[k] - y[k - 1]).abs() <= 0.05 * 4.0 + 1e-9);
        }
        // (Over the water, any height.)
        assert!(profile_of(&[0.0, f64::NAN, f64::NAN, 0.0], &none).is_some());
    }

    /// A middle line along x at z = 400, a country road north to south under it at x = 420, the town to the north.
    fn junction() -> (Vec<Pt>, RoadPlan, MotorwayLaid) {
        let w = 832.0;
        let middle: Vec<Pt> = (0..=832).map(|i| [i as f64, 400.0]).collect();
        let mut line = vec![[-20.0, 400.0]];
        line.extend(middle.iter().copied());
        line.push([w + 20.0, 400.0]);
        let ways = carriageways(&line, w, w).unwrap();
        let road = RoadPlan {
            points: (0..=600).map(|i| [420.0, 100.0 + i as f64]).collect(),
            width: 7.0,
            ends: [RoadEnd::Join, RoadEnd::Out],
            name: Some("Under Road".into()),
            lots: None,
            island: None,
            kind: Some(RoadKind::Country),
            area: None,
            bridge: None,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        };
        let route = MotorwayRoute {
            middle: middle.clone(),
            ways,
            blocked: vec![0],
            gates: vec![Gate {
                s: 420.0,
                p: [420.0, 400.0],
                across: [0.0, 1.0],
            }],
            name: "M9".into(),
            junction: 4.0,
            heights: vec![],
        };
        let laid = finish_motorway(
            &route,
            std::slice::from_ref(&road),
            &|_, _| false,
            [420.0, 200.0],
            1,
            &mut |n| n.to_string(),
            None,
        )
        .unwrap();
        (middle, road, laid)
    }

    #[test]
    fn where_a_road_crosses_its_middle_line_and_how_square() {
        let (middle, road, _) = junction();
        let found = crossings(&middle, &[road]);
        assert_eq!(found.len(), 1);
        assert!((found[0].m - 420.0).abs() < 5e-7);
        assert!((found[0].s - 300.0).abs() < 5e-7);
        assert!((found[0].angle - PI / 2.0).abs() < 5e-7);
    }

    #[test]
    fn a_raised_span_over_the_road_on_each_carriageway_listed_on_both_roads() {
        let (_, _, laid) = junction();
        let (a, b) = (&laid.roads[0], &laid.roads[1]);
        assert_eq!(
            [a.name.as_deref(), b.name.as_deref()],
            [Some("M9 Eastbound"), Some("M9 Westbound")]
        );
        for (k, w) in [a, b].into_iter().enumerate() {
            // (Its points from x = 0.5, the world's edge.)
            assert_eq!(
                w.crosses,
                Some(vec![RoadCrossing {
                    road: 0.0,
                    s: 419.5
                }])
            );
            assert!(
                crate::roads::deck_spans(w)
                    .iter()
                    .any(|&[s0, s1]| s0 < 415.0 && s1 > 425.0)
            );
            assert!(
                laid.under
                    .iter()
                    .find(|e| e.0 == 0)
                    .unwrap()
                    .1
                    .iter()
                    .any(|u| u.0 == 1 + k)
            );
        }
        assert_eq!(laid.junction, 0);
    }

    #[test]
    fn a_half_diamond_two_ramps_of_110_to_140_m_to_their_carriageways_right_a_t_on_the_road_under_it()
     {
        let (_, road, laid) = junction();
        let mut roads = vec![road.clone()];
        roads.extend(laid.roads.iter().cloned());
        assert_eq!(motorway_problems(&roads), Vec::<String>::new());
        let ramps: Vec<&RoadPlan> = laid
            .roads
            .iter()
            .filter(|r| r.kind == Some(RoadKind::Ramp))
            .collect();
        assert_eq!(ramps.len(), 2);
        assert_eq!(
            ramps.iter().map(|r| r.ends).collect::<Vec<_>>(),
            vec![
                [RoadEnd::Merge, RoadEnd::Join],
                [RoadEnd::Join, RoadEnd::Merge]
            ]
        );
        for r in &ramps {
            assert!(len(r) >= RAMP_LENGTH[0] && len(r) <= RAMP_LENGTH[1]);
            let t = if r.ends[0] == RoadEnd::Join {
                r.points[0]
            } else {
                r.points[r.points.len() - 1]
            };
            assert!(nearest(&road.points, t[0], t[1], None).dist < 0.5);
            // (Out 25 m or more past its carriageway's middle; met at MEET or squarer.)
            assert!((t[1] - 400.0).abs() >= APART / 2.0 + 24.0);
            let e = if r.ends[0] == RoadEnd::Join {
                8.0
            } else {
                len(r) - 8.0
            };
            assert!(pt(&r.points, e).t[0].abs() > MEET.sin());
        }
        // (Both on one side of the road under it.)
        let sides: Vec<f64> = ramps
            .iter()
            .map(|r| sign(pt(&r.points, len(r) / 2.0).p[0] - 420.0))
            .collect();
        assert_eq!(sides[0], sides[1]);
    }
}

#[cfg(test)]
mod golden {
    //! Every call the TS generator made to the motorway while it laid the four worlds of `goldens/routes.json` (from
    //! `goldens/g04.ts`), made again here with what it was given: each answer to the bit.
    use super::*;
    use crate::country_router::golden::{cells_of, num, of, picked, roads_of, unrle, worlds};
    use serde_json::Value;
    use std::cell::RefCell;
    use std::collections::HashMap;

    fn route_of(v: &Value) -> MotorwayRoute {
        MotorwayRoute {
            middle: of(&v["middle"]),
            ways: of(&v["ways"]),
            blocked: unrle(&v["blocked"]),
            gates: of(&v["gates"]),
            name: v["name"].as_str().unwrap().into(),
            junction: num(&v["junction"]),
            heights: v["heights"].as_array().unwrap().iter().map(num).collect(),
        }
    }
    /// Equal to the bit, NaN as NaN.
    fn same(a: &MotorwayRoute, b: &MotorwayRoute) -> bool {
        a.middle == b.middle
            && a.ways == b.ways
            && a.blocked == b.blocked
            && a.gates == b.gates
            && a.name == b.name
            && a.junction == b.junction
            && a.heights.len() == b.heights.len()
            && a.heights
                .iter()
                .zip(&b.heights)
                .all(|(x, y)| x.to_bits() == y.to_bits() || (x.is_nan() && y.is_nan()))
    }

    #[test]
    fn the_motorways_calls_match_the_goldens() {
        let mut wrong: Vec<String> = Vec::new();
        let mut count = 0;
        let mut took = std::time::Duration::ZERO;
        for world in worlds().as_array().unwrap() {
            let name = world["name"].as_str().unwrap();
            let cells = cells_of(world);
            let roads = roads_of(world);
            let masks: Vec<Vec<u8>> = world["masks"]
                .as_array()
                .unwrap()
                .iter()
                .map(unrle)
                .collect();
            let (w, d) = (cells[0].w, cells[0].d);
            let wet_of = |id: &Value| {
                let m = &masks[id.as_u64().unwrap() as usize];
                move |x: f64, z: f64| {
                    x >= 0.0
                        && z >= 0.0
                        && x < w
                        && z < d
                        && m[(z.floor() * w + x.floor()) as usize] == 1
                }
            };
            for (ci, call) in world["motorway"].as_array().unwrap().iter().enumerate() {
                count += 1;
                let m = call["m"].as_str().unwrap();
                let out = &call["out"];
                let t0 = std::time::Instant::now();
                let ok = if m == "finish" {
                    let route = route_of(&call["route"]);
                    let rs = picked(&roads, &call["roads"]);
                    let names: Vec<String> = of(&call["names"]);
                    let mut k = 0;
                    let mut named_ok = true;
                    let mut name_of = |n: &str| {
                        named_ok &= names.get(k).is_some_and(|x| x == n);
                        k += 2;
                        names.get(k - 1).cloned().unwrap_or_default()
                    };
                    let wet = wet_of(&call["wet"]);
                    let heights: Option<HashMap<String, f64>> = call.get("height").map(|h| {
                        h.as_array()
                            .unwrap()
                            .iter()
                            .map(|e| (e[0].as_str().unwrap().to_string(), num(&e[1])))
                            .collect()
                    });
                    let missed = RefCell::new(0);
                    let height = |x: f64, z: f64| {
                        let key =
                            format!("{},{}", js::number_to_string(x), js::number_to_string(z));
                        heights
                            .as_ref()
                            .unwrap()
                            .get(&key)
                            .copied()
                            .unwrap_or_else(|| {
                                *missed.borrow_mut() += 1;
                                0.0
                            })
                    };
                    let got = finish_motorway(
                        &route,
                        &rs,
                        &wet,
                        of(&call["town"]),
                        call["base"].as_u64().unwrap() as usize,
                        &mut name_of,
                        heights
                            .as_ref()
                            .map(|_| &height as &dyn Fn(f64, f64) -> f64),
                    );
                    let want = (!out.is_null()).then(|| MotorwayLaid {
                        roads: of(&out["roads"]),
                        under: out["under"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|e| {
                                (
                                    e[0].as_u64().unwrap() as usize,
                                    e[1].as_array()
                                        .unwrap()
                                        .iter()
                                        .map(|u| {
                                            (u["road"].as_u64().unwrap() as usize, num(&u["s"]))
                                        })
                                        .collect(),
                                )
                            })
                            .collect(),
                        junction: out["junction"].as_u64().unwrap() as usize,
                        crossings: out["crossings"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|c| Crossing {
                                road: c["road"].as_u64().unwrap() as usize,
                                s: num(&c["s"]),
                                m: num(&c["m"]),
                                angle: num(&c["angle"]),
                            })
                            .collect(),
                    });
                    named_ok && k == names.len() && *missed.borrow() == 0 && got == want
                } else {
                    let s = &call["site"];
                    let areas: Vec<Area> = s["areas"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|a| Area {
                            rect: of(&a["rect"]),
                            centre: of(&a["centre"]),
                        })
                        .collect();
                    let rs = picked(&roads, &s["roads"]);
                    let wet = wet_of(&s["wet"]);
                    let heights: Option<HashMap<String, f64>> = s.get("height").map(|h| {
                        h.as_array()
                            .unwrap()
                            .iter()
                            .map(|e| (e[0].as_str().unwrap().to_string(), num(&e[1])))
                            .collect()
                    });
                    let missed = RefCell::new(0);
                    let height = |x: f64, z: f64| {
                        let key =
                            format!("{},{}", js::number_to_string(x), js::number_to_string(z));
                        heights
                            .as_ref()
                            .unwrap()
                            .get(&key)
                            .copied()
                            .unwrap_or_else(|| {
                                *missed.borrow_mut() += 1;
                                0.0
                            })
                    };
                    let rooms: Option<Vec<f64>> = s.get("room").map(of);
                    let asked = RefCell::new(0);
                    let room = |_: &dyn Fn(&Rect) -> bool| {
                        let mut k = asked.borrow_mut();
                        *k += 1;
                        rooms
                            .as_ref()
                            .unwrap()
                            .get(*k - 1)
                            .copied()
                            .unwrap_or(f64::NAN)
                    };
                    let site = MotorwaySite {
                        land: &cells[s["cells"].as_u64().unwrap() as usize],
                        height: heights
                            .as_ref()
                            .map(|_| &height as &dyn Fn(f64, f64) -> f64),
                        areas: &areas,
                        roads: &rs,
                        wet: &wet,
                        seed: num(&s["seed"]),
                        room: rooms.as_ref().map(|_| &room as Room),
                        skip: s.get("skip").map(|k| k.as_u64().unwrap() as usize),
                    };
                    let ok = if m == "route" {
                        match route_motorway(&site) {
                            Err(failed) => out
                                .get("failed")
                                .is_some_and(|f| f.as_str() == Some(&failed)),
                            Ok(r) => out.get("failed").is_none() && same(&r, &route_of(out)),
                        }
                    } else {
                        same(
                            &with_villages(&route_of(&call["route"]), &site),
                            &route_of(out),
                        )
                    };
                    ok && *missed.borrow() == 0
                        && *asked.borrow() == rooms.as_ref().map_or(0, |r| r.len())
                };
                took += t0.elapsed();
                if !ok {
                    wrong.push(format!("{name}: call {ci} ({m})"));
                }
            }
        }
        eprintln!("the motorway's {count} calls: {took:?}");
        assert!(count >= 10, "{count} calls");
        assert!(
            wrong.is_empty(),
            "{} of {count} calls differ: {:?}",
            wrong.len(),
            wrong
        );
    }
}
