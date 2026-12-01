//! A motorway as drawn (engine-neutral): a port of web/src/render/shared/motorway.ts (S-05).
//!
//! A motorway is two one-way `motorway` roads, one carriageway each way (`road_kinds`): `motorway_pairs` finds which two
//! run side by side, and `barrier_runs` the line between them where the concrete barrier stands, the verge between their
//! edges as wide as they lie apart. `inside_of` says which side of a carriageway is its inside. `deck_levels`: the heights
//! of a road raised over another where the world has no built surface to give them.
//!
//! The TS keeps per-array `WeakMap` caches (pairs, runs, decks, sign places); here each call works its answer out again.

use super::road_meshes::RoadLevels;
use crate::geometry::{Geo, V3, encode_finish};
use client_base::pmath;
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::road_kinds::{is_separated, kind_info, oneway_of};
use client_worldgen::roads_basics::{Pt, left_of, lengths, point_at};
use client_worldgen::roads_index::{RoadIndex, raised_spans};
use client_worldgen::roads_query::nearest;
use std::collections::BTreeMap;

/// A motorway's measures (m): its carriageway's lanes, each `lane` wide, begin `inner` in from its inside edge (where the
/// barrier stands, half of it on each carriageway), the shoulder outside them. The barrier: `base` wide at the road, `top`
/// wide at `high`, its foot `foot` high before its face leans in. Two carriageways are a pair where their middles lie no
/// more than `apart` further apart than their half widths. `clear`: how high a deck's road stands over what passes under it.
pub struct Motorway {
    pub inner: f64,
    pub lane: f64,
    pub base: f64,
    pub top: f64,
    pub high: f64,
    pub foot: f64,
    pub kink: f64,
    pub apart: f64,
    pub clear: f64,
}
pub const MOTORWAY: Motorway = Motorway {
    inner: 0.55,
    lane: 3.5,
    base: 0.6,
    top: 0.2,
    high: 0.85,
    foot: 0.08,
    kink: 0.28,
    apart: 24.0,
    clear: 6.4,
};
/// The barrier's concrete (a vertex colour in the plain finish: no material of its own).
pub const BARRIER_CONCRETE: &str = "#A8A59D";
pub fn barrier_finish() -> f64 {
    encode_finish(0.92, 0.0)
}

/// An overpass's measures (m, `street.ts` `overpass`).
pub struct Overpass {
    pub slab: f64,
    pub lid: f64,
    pub apron: f64,
    pub parapet: f64,
    pub foot: f64,
    pub foot_high: f64,
    pub top: f64,
    pub pier: f64,
    pub column: f64,
    pub cap: f64,
    pub cap_deep: f64,
    pub sink: f64,
    pub abutment: f64,
    pub wide: f64,
    pub low: f64,
}
pub const OVERPASS: Overpass = Overpass {
    slab: 1.1,
    lid: 0.3,
    apron: 0.5,
    parapet: 1.0,
    foot: 0.5,
    foot_high: 0.3,
    top: 0.24,
    pier: 20.0,
    column: 1.1,
    cap: 1.2,
    cap_deep: 0.8,
    sink: 0.4,
    abutment: 1.2,
    wide: 8.0,
    low: 2.4,
};
/// Its concrete (and the overview's plain decks', `low_decks`).
pub const OVERPASS_CONCRETE: &str = "#ABA8A0";

/// How far apart along a carriageway the barrier's line is taken (m).
const BARRIER_STEP: f64 = 2.0;

/// A carriageway's pair: the other one's index, its side (+1: towards (t.z, -t.x) of the way its points run), and the
/// verge between their edges at this one's middle (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MotorwayPair {
    pub other: usize,
    pub side: i8,
    pub verge: f64,
}

/// Each motorway carriageway's pair among `roads` (by index, in order): the nearest other whose middle is within
/// `MOTORWAY.apart` of its edge at its own middle and runs the other way (or, one-way either way, alongside).
pub fn motorway_pairs(roads: &[RoadPlan]) -> BTreeMap<usize, MotorwayPair> {
    let mut out = BTreeMap::new();
    let ways: Vec<usize> = roads
        .iter()
        .enumerate()
        .filter(|(_, r)| r.kind == Some(RoadKind::Motorway) && r.points.len() >= 2)
        .map(|(i, _)| i)
        .collect();
    for &i in &ways {
        let a = &roads[i];
        let ls = lengths(&a.points);
        let here = point_at(&a.points, ls[ls.len() - 1] / 2.0, &ls);
        let (p, t) = (here.p, here.t);
        let mut best: Option<(MotorwayPair, f64)> = None;
        for &j in &ways {
            if j == i {
                continue;
            }
            let b = &roads[j];
            let near = nearest(&b.points, p[0], p[1], None);
            if near.dist > (a.width + b.width) / 2.0 + MOTORWAY.apart
                || best.is_some_and(|(_, d)| near.dist >= d)
            {
                continue;
            }
            let lb = lengths(&b.points);
            let q = point_at(&b.points, near.s, &lb);
            if (q.t[0] * t[0] + q.t[1] * t[1]).abs() < 0.9 {
                continue;
            }
            let side = if (q.p[0] - p[0]) * t[1] - (q.p[1] - p[1]) * t[0] >= 0.0 {
                1
            } else {
                -1
            };
            best = Some((
                MotorwayPair {
                    other: j,
                    side,
                    verge: f64::max(0.0, near.dist - (a.width + b.width) / 2.0),
                },
                near.dist,
            ));
        }
        if let Some((pair, _)) = best {
            out.insert(i, pair);
        }
    }
    out
}

/// Road `ri`'s inside (+1: towards (t.z, -t.x) of the way its points run; -1: the other side): towards its pair, if it
/// has one; else, its cars keeping to the right as the game shows it, the left of the way they go.
pub fn inside_of(roads: &[RoadPlan], ri: usize) -> i8 {
    inside_with(&motorway_pairs(roads), roads, ri)
}

/// `inside_of` over pairs already found (`motorway_pairs`).
pub fn inside_with(pairs: &BTreeMap<usize, MotorwayPair>, roads: &[RoadPlan], ri: usize) -> i8 {
    if let Some(p) = pairs.get(&ri) {
        return p.side;
    }
    if oneway_of(roads[ri].kind, roads[ri].oneway) < 0 {
        1
    } else {
        -1
    }
}

/// A point on the line between two carriageways: where, how far along each (m), and the verge between their edges (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BarrierPoint {
    pub x: f64,
    pub z: f64,
    pub sa: f64,
    pub sb: f64,
    pub verge: f64,
}

/// The line between carriageways `a` and `b` (a pair: `motorway_pairs`), in runs: a point every `BARRIER_STEP` m along
/// `a` where `b` runs beside it, midway between their middles. A run breaks where they part (one of fewer than two
/// points is left out).
pub fn barrier_runs(a: &RoadPlan, b: &RoadPlan) -> Vec<Vec<BarrierPoint>> {
    let ls_a = lengths(&a.points);
    let total = ls_a[ls_a.len() - 1];
    let index = RoadIndex::new(std::slice::from_ref(b));
    let ls_b = lengths(&b.points);
    let touch = (a.width + b.width) / 2.0;
    let mut runs = Vec::new();
    let mut run: Vec<BarrierPoint> = Vec::new();
    let n = f64::max(1.0, pmath_round(total / BARRIER_STEP));
    let mut k = 0.0;
    while k <= n {
        let sa = (total * k) / n;
        k += 1.0;
        let here = point_at(&a.points, sa, &ls_a);
        let (p, t) = (here.p, here.t);
        let d = index.distance(0, p[0], p[1], Some(touch + MOTORWAY.apart));
        let sb = if d < f64::INFINITY {
            index.along(0, p[0], p[1])
        } else {
            0.0
        };
        let q = if d < f64::INFINITY {
            Some(point_at(&b.points, sb, &ls_b))
        } else {
            None
        };
        // (Beside it: alongside, not where its end turns away, nor past its end.)
        let beside = q.filter(|q| {
            d >= touch - 1.0
                && (q.t[0] * t[0] + q.t[1] * t[1]).abs() > 0.9
                && sb > 0.01
                && sb < ls_b[ls_b.len() - 1] - 0.01
        });
        let Some(q) = beside else {
            if run.len() > 1 {
                runs.push(std::mem::take(&mut run));
            }
            run.clear();
            continue;
        };
        run.push(BarrierPoint {
            x: (p[0] + q.p[0]) / 2.0,
            z: (p[1] + q.p[1]) / 2.0,
            sa,
            sb,
            verge: f64::max(0.0, d - touch),
        });
    }
    if run.len() > 1 {
        runs.push(run);
    }
    runs
}

/// `Math.round`.
fn pmath_round(x: f64) -> f64 {
    client_base::js::round(x)
}

/// One pair's barrier runs: the two carriageways' indexes with each run.
pub struct PairRuns {
    pub a: usize,
    pub b: usize,
    pub runs: Vec<Vec<BarrierPoint>>,
}

/// Every pair's barrier runs among `roads`, each pair once.
pub fn all_barriers(roads: &[RoadPlan]) -> Vec<PairRuns> {
    let pairs = motorway_pairs(roads);
    let mut out = Vec::new();
    for (&a, pair) in &pairs {
        let b = pair.other;
        // (Each pair once: from the first of the two, or from either where only one found the other.)
        if a > b && pairs.get(&b).is_some_and(|p| p.other == a) {
            continue;
        }
        out.push(PairRuns {
            a,
            b,
            runs: barrier_runs(&roads[a], &roads[b]),
        });
    }
    out
}

/// The barrier's profile across (m from its middle, m up): the full one, a foot then the face leaning in to its top;
/// `plain`, the overview's, three faces.
fn profile(plain: bool) -> Vec<[f64; 2]> {
    let m = &MOTORWAY;
    let (b, t) = (m.base / 2.0, m.top / 2.0);
    if plain {
        return vec![[-b, 0.0], [-t, m.high], [t, m.high], [b, 0.0]];
    }
    vec![
        [-b, 0.0],
        [-b, m.foot],
        [-b + 0.11, m.kink],
        [-t, m.high],
        [t, m.high],
        [b - 0.11, m.kink],
        [b, m.foot],
        [b, 0.0],
    ]
}

/// The barrier along `run` into `g` (its concrete as a vertex colour in the plain finish), standing at `y(p)` (the
/// carriageways' height there: their mean), its ends closed. `plain`: the overview's, three faces a piece.
pub fn barrier(g: &mut Geo, run: &[BarrierPoint], y: &dyn Fn(&BarrierPoint) -> f64, plain: bool) {
    if run.len() < 2 {
        return;
    }
    let prof = profile(plain);
    g.color(BARRIER_CONCRETE, barrier_finish());
    let ys: Vec<f64> = run.iter().map(y).collect();
    // Each point's left (x, z turned a quarter: (z, -x)), from the line through its neighbours.
    let left: Vec<Pt> = (0..run.len())
        .map(|i| {
            let (a, b) = (&run[i.saturating_sub(1)], &run[(i + 1).min(run.len() - 1)]);
            let l = pmath::hypot(b.x - a.x, b.z - a.z);
            let l = if l == 0.0 { 1.0 } else { l };
            [(b.z - a.z) / l, -(b.x - a.x) / l]
        })
        .collect();
    let at = |i: usize, [u, v]: [f64; 2]| -> V3 {
        [
            run[i].x + left[i][0] * u,
            ys[i] + v,
            run[i].z + left[i][1] * u,
        ]
    };
    for i in 0..run.len() - 1 {
        for k in 0..prof.len() - 1 {
            let (p, q) = (prof[k], prof[k + 1]);
            // (The face's normal across: its profile's edge turned out, from the right (-u) over the top to the left.)
            let (du, dv) = (q[0] - p[0], q[1] - p[1]);
            let l = pmath::hypot(du, dv);
            let l = if l == 0.0 { 1.0 } else { l };
            let (nu, nv) = (-dv / l, du / l);
            let l2 = left[i];
            g.poly(
                &[at(i, p), at(i + 1, p), at(i + 1, q), at(i, q)],
                [l2[0] * nu, nv, l2[1] * nu],
                None,
                None,
                None,
            );
        }
    }
    // Its two ends.
    for (i, s) in [(0usize, -1i32), (run.len() - 1, 1)] {
        let j = if s < 0 { 1 } else { run.len() - 2 };
        let (dx, dz) = (run[i].x - run[j].x, run[i].z - run[j].z);
        let l = pmath::hypot(dx, dz);
        let l = if l == 0.0 { 1.0 } else { l };
        let pts: Vec<V3> = prof.iter().map(|p| at(i, *p)).collect();
        g.poly(&pts, [dx / l, 0.0, dz / l], None, None, None);
    }
}

/// A road's heights on a world with no built surface (`deck_levels`).
pub struct DeckLevels<'a> {
    roads: &'a [RoadPlan],
    raised: Vec<Vec<[f64; 2]>>,
    ramps: Vec<Option<Ramp>>,
}

#[derive(Clone, Copy)]
struct Ramp {
    from: usize,
    y: f64,
    length: f64,
}

impl DeckLevels<'_> {
    fn index(&self, road: &RoadPlan) -> Option<usize> {
        self.roads.iter().position(|r| std::ptr::eq(r, road))
    }
    fn deck(&self, i: usize, s: f64) -> f64 {
        let spans = &self.raised[i];
        if spans.is_empty() {
            return 0.0;
        }
        let reach = MOTORWAY.clear / f64::max(0.02, kind_info(self.roads[i].kind).grade);
        let mut y = 0.0_f64;
        for &[a, b] in spans {
            let off = if s < a {
                a - s
            } else if s > b {
                s - b
            } else {
                0.0
            };
            let t = f64::max(0.0, 1.0 - off / reach);
            y = y.max(MOTORWAY.clear * t * t * (3.0 - 2.0 * t));
        }
        y
    }
}

impl RoadLevels for DeckLevels<'_> {
    fn road(&self, road: &RoadPlan, s: f64) -> f64 {
        let Some(i) = self.index(road) else {
            return 0.0;
        };
        if let Some(ramp) = self.ramps[i] {
            let t = f64::max(
                0.0,
                f64::min(
                    1.0,
                    if ramp.from == 0 {
                        1.0 - s / ramp.length
                    } else {
                        s / ramp.length
                    },
                ),
            );
            return ramp.y * t * t * (3.0 - 2.0 * t);
        }
        self.deck(i, s)
    }
    fn junction(&self, _x: f64, _z: f64) -> f64 {
        0.0
    }
}

/// The heights of `roads` raised over others (`RoadPlan.raised`) on a world with no built surface to give them (None:
/// none is raised, everything at 0 as ever): a raised stretch's road `MOTORWAY.clear` m up, its approaches climbing to it
/// at its kind's grade (smoothly, from the ground); a ramp merging into a raised carriageway from that carriageway's height
/// at its merging end down to the ground at its other; every other road and every junction at 0.
pub fn deck_levels(roads: &[RoadPlan]) -> Option<DeckLevels<'_>> {
    let raised: Vec<Vec<[f64; 2]>> = roads.iter().map(raised_spans).collect();
    if raised.iter().all(|s| s.is_empty()) {
        return None;
    }
    let mut levels = DeckLevels {
        roads,
        raised,
        ramps: vec![None; roads.len()],
    };
    // A ramp's height from its merging end's (the carriageway's there) down to its other.
    for (ri, r) in roads.iter().enumerate() {
        let e = if r.ends[0] == client_base::protocol_town::RoadEnd::Merge {
            0
        } else if r.ends[1] == client_base::protocol_town::RoadEnd::Merge {
            1
        } else {
            continue;
        };
        if r.points.len() < 2 {
            continue;
        }
        let p = if e == 0 {
            r.points[0]
        } else {
            r.points[r.points.len() - 1]
        };
        let mut y = 0.0_f64;
        for (ci, c) in roads.iter().enumerate() {
            if levels.raised[ci].is_empty() {
                continue;
            }
            let near = nearest(&c.points, p[0], p[1], None);
            if near.dist <= c.width / 2.0 {
                y = y.max(levels.deck(ci, near.s));
            }
        }
        let ls = lengths(&r.points);
        if y > 0.0 {
            levels.ramps[ri] = Some(Ramp {
                from: e,
                y,
                length: ls[ls.len() - 1],
            });
        }
    }
    Some(levels)
}

/// A road stands up off the ground (on walls, `lifted_stretches`) where its height (`deck_levels`) is more than this (m).
const LIFTED: f64 = 0.4;

/// Where `road` stands up off the ground on `levels`: its stretches (arc lengths, m), a metre at a time.
pub fn lifted_stretches(road: &RoadPlan, levels: &dyn RoadLevels) -> Vec<[f64; 2]> {
    if road.points.len() < 2 {
        return Vec::new();
    }
    let ls = lengths(&road.points);
    let total = ls[ls.len() - 1];
    let mut out = Vec::new();
    let n = f64::max(1.0, total.ceil());
    let mut from: Option<f64> = None;
    let mut k = 0.0;
    while k <= n {
        let s = (total * k) / n;
        k += 1.0;
        let up = levels.road(road, s) > LIFTED;
        if up && from.is_none() {
            from = Some(s);
        }
        if !up {
            if let Some(f) = from.take() {
                out.push([f, s]);
            }
        }
    }
    if let Some(f) = from {
        out.push([f, total]);
    }
    out
}

/// `stretches` less `cut` (both arc lengths, in order), each left longer than `least`.
pub fn without(stretches: &[[f64; 2]], cut: &[[f64; 2]], least: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = stretches.to_vec();
    for &[c0, c1] in cut {
        out = out
            .iter()
            .flat_map(|&[a, b]| {
                if c1 <= a || c0 >= b {
                    vec![[a, b]]
                } else {
                    let mut v = Vec::new();
                    if c0 > a {
                        v.push([a, c0]);
                    }
                    if c1 < b {
                        v.push([c1, b]);
                    }
                    v
                }
            })
            .collect();
    }
    out.into_iter().filter(|[a, b]| b - a > least).collect()
}

/// The point `off` m to the side of `p` on a road going `t` there (+: towards (t.z, -t.x)).
pub fn aside(p: Pt, t: Pt, off: f64) -> Pt {
    let l = left_of(t);
    [p[0] + l[0] * off, p[1] + l[1] * off]
}

/// A road's points by arc length, its way along and its left there: walked forward (`at`), back only from the start.
pub struct Walk<'a> {
    i: usize,
    pts: &'a [Pt],
    ls: &'a [f64],
}

impl<'a> Walk<'a> {
    pub fn new(pts: &'a [Pt], ls: &'a [f64]) -> Self {
        Walk { i: 0, pts, ls }
    }

    pub fn at(&mut self, s: f64) -> (Pt, Pt) {
        let (pts, ls) = (self.pts, self.ls);
        if s < ls[self.i] {
            self.i = 0;
        }
        while self.i + 2 < ls.len() && ls[self.i + 1] < s {
            self.i += 1;
        }
        let i = self.i;
        let len = ls[i + 1] - ls[i];
        let len = if len == 0.0 { 1.0 } else { len };
        let f = f64::max(0.0, f64::min(1.0, (s - ls[i]) / len));
        let (a, b) = (pts[i], pts[i + 1]);
        let t = [(b[0] - a[0]) / len, (b[1] - a[1]) / len];
        ([a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f], t)
    }
}

/// How long the overview's deck pieces are at most (m).
const LOW_DECK_STEP: f64 = 4.0;

/// The overview's decks (the overpasses, `RoadPlan.raised`, and a motorway's or a ramp's bridges) and the barriers between
/// the motorways' carriageways, plainly, into `g`: a deck's two sides from its parapet's top down to under its slab, its
/// parapets' faces to the road and its underside; on a world with no built surface (`levels` from `deck_levels`, `solid`),
/// a ramp up to one walled down to the ground.
pub fn low_decks(
    g: &mut Geo,
    roads: &[RoadPlan],
    levels: Option<&dyn RoadLevels>,
    solid: bool,
    spans_of: &dyn Fn(&RoadPlan) -> Vec<[f64; 2]>,
) {
    g.color(OVERPASS_CONCRETE, barrier_finish());
    let pairs = motorway_pairs(roads);
    for (ri, road) in roads.iter().enumerate() {
        if road.points.len() < 2 {
            continue;
        }
        let raised = raised_spans(road);
        let concrete = is_separated(road.kind);
        let mut open = raised.clone();
        if concrete {
            open.extend(spans_of(road));
        }
        let walled = match levels {
            Some(l) if solid => without(&lifted_stretches(road, l), &open, 0.05),
            _ => Vec::new(),
        };
        if open.is_empty() && walled.is_empty() {
            continue;
        }
        let ls = lengths(&road.points);
        let mut walk = Walk::new(&road.points, &ls);
        let inner = pairs.get(&ri).map_or(0, |p| p.side);
        let y_at = |s: f64| levels.map_or(0.0, |l| l.road(road, s));
        let half = road.width / 2.0;
        for (list, down) in [(&open, false), (&walled, true)] {
            for &[s0, s1] in list {
                let n = f64::max(1.0, ((s1 - s0) / LOW_DECK_STEP).ceil()) as usize;
                for k in 0..n {
                    let (a, b) = (
                        s0 + ((s1 - s0) * k as f64) / n as f64,
                        s0 + ((s1 - s0) * (k + 1) as f64) / n as f64,
                    );
                    let (pa, pb) = (walk.at(a), walk.at(b));
                    let (ya, yb) = (y_at(a), y_at(b));
                    let pt = |q: &(Pt, Pt), off: f64, y: f64| -> V3 {
                        let [x, z] = aside(q.0, q.1, off);
                        [x, y, z]
                    };
                    for side in [1i8, -1] {
                        if side == inner {
                            continue;
                        }
                        let sf = f64::from(side);
                        let o = sf * half;
                        let out: V3 = [pa.1[1] * sf, 0.0, -pa.1[0] * sf];
                        let (ba, bb) = if down {
                            (0.0, 0.0)
                        } else {
                            (ya - OVERPASS.slab, yb - OVERPASS.slab)
                        };
                        g.poly(
                            &[
                                pt(&pa, o, ba),
                                pt(&pb, o, bb),
                                pt(&pb, o, yb + OVERPASS.parapet),
                                pt(&pa, o, ya + OVERPASS.parapet),
                            ],
                            out,
                            None,
                            None,
                            None,
                        );
                        g.poly(
                            &[
                                pt(&pa, o, ya + OVERPASS.parapet),
                                pt(&pb, o, yb + OVERPASS.parapet),
                                pt(&pb, o, yb),
                                pt(&pa, o, ya),
                            ],
                            [-out[0], 0.0, -out[2]],
                            None,
                            None,
                            None,
                        );
                    }
                    if !down {
                        g.poly(
                            &[
                                pt(&pa, half, ya - OVERPASS.slab),
                                pt(&pa, -half, ya - OVERPASS.slab),
                                pt(&pb, -half, yb - OVERPASS.slab),
                                pt(&pb, half, yb - OVERPASS.slab),
                            ],
                            [0.0, -1.0, 0.0],
                            None,
                            None,
                            None,
                        );
                    }
                }
            }
        }
    }
    for PairRuns { a, b, runs } in all_barriers(roads) {
        for run in &runs {
            barrier(
                g,
                run,
                &|q| {
                    levels.map_or(0.0, |l| {
                        (l.road(&roads[a], q.sa) + l.road(&roads[b], q.sb)) / 2.0
                    })
                },
                true,
            );
        }
    }
}

/// The motorway's direction sign (`crates/art/outside/src/street_furniture/motorway.rs`), its face (+z) to the traffic coming.
pub const MOTORWAY_SIGN: &str = "model.motorwaySign";
/// Where the signs stand (m): before an exit along its carriageway, how far out past a road's edge, and how wide a gore must be for one.
const SIGN_BEFORE: [f64; 2] = [150.0, 300.0];
const SIGN_OUT: f64 = 1.6;
const SIGN_GORE: f64 = 4.0;
/// How far from a ramp's end at the street its sign stands (m).
const SIGN_RAMP_IN: f64 = 10.0;

/// A sign's spot: where it stands, which way it faces (yaw: its +z turned to (sin, cos)), and how high its foot is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SignSpot {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub y: f64,
}

/// A sign's place, its height still to come: on road `on[k].0` at `on[k].1` m along it (two: at their mean height).
struct SignPlace {
    x: f64,
    z: f64,
    yaw: f64,
    on: Vec<(usize, f64)>,
}

/// Where the motorway's direction signs stand among `roads`, at their heights (`levels`; none: 0): for each off-ramp (a
/// ramp leaving its carriageway at its merging end), beside the carriageway `SIGN_BEFORE` m before the exit where it runs
/// that far, outside its shoulder, and in the gore where the ramp has parted from it far enough; for each on-ramp, by the
/// street where it begins, on its right. Each faces the traffic coming to it.
pub fn sign_spots(roads: &[RoadPlan], levels: Option<&dyn RoadLevels>) -> Vec<SignSpot> {
    let y_of = |(r, s): &(usize, f64)| levels.map_or(0.0, |l| l.road(&roads[*r], *s));
    sign_places(roads)
        .iter()
        .map(|p| SignSpot {
            x: p.x,
            z: p.z,
            yaw: p.yaw,
            y: if p.on.len() > 1 {
                (y_of(&p.on[0]) + y_of(&p.on[1])) / 2.0
            } else {
                y_of(&p.on[0])
            },
        })
        .collect()
}

fn sign_places(roads: &[RoadPlan]) -> Vec<SignPlace> {
    use client_base::protocol_town::RoadEnd;
    let mut out = Vec::new();
    let facing = |t: Pt, way: f64| pmath::atan2(-t[0] * way, -t[1] * way);
    let pairs = motorway_pairs(roads);
    for (rk, ramp) in roads.iter().enumerate() {
        if ramp.kind != Some(RoadKind::Ramp) || ramp.points.len() < 2 {
            continue;
        }
        let e = if ramp.ends[0] == RoadEnd::Merge {
            0
        } else if ramp.ends[1] == RoadEnd::Merge {
            1
        } else {
            continue;
        };
        let way = if oneway_of(ramp.kind, ramp.oneway) < 0 {
            -1.0
        } else {
            1.0
        };
        let ls = lengths(&ramp.points);
        let total = ls[ls.len() - 1];
        // (Leaving: its cars go from its merging end; joining: towards it.)
        let leaves = (e == 0) == (way > 0.0);
        let mp = if e == 0 {
            ramp.points[0]
        } else {
            ramp.points[ramp.points.len() - 1]
        };
        let ci = roads.iter().position(|c| {
            c.kind == Some(RoadKind::Motorway)
                && c.points.len() >= 2
                && nearest(&c.points, mp[0], mp[1], None).dist <= c.width / 2.0
        });
        if leaves {
            if let Some(ci) = ci {
                let c = &roads[ci];
                let cls = lengths(&c.points);
                let c_way = if oneway_of(c.kind, c.oneway) < 0 {
                    -1.0
                } else {
                    1.0
                };
                let at = nearest(&c.points, mp[0], mp[1], Some(&cls)).s;
                let outside = -f64::from(inside_with(&pairs, roads, ci));
                for before in SIGN_BEFORE {
                    let s = at - before * c_way;
                    if s < 0.0 || s > cls[cls.len() - 1] {
                        continue;
                    }
                    let here = point_at(&c.points, s, &cls);
                    let [x, z] = aside(here.p, here.t, outside * (c.width / 2.0 + SIGN_OUT));
                    out.push(SignPlace {
                        x,
                        z,
                        yaw: facing(here.t, c_way),
                        on: vec![(ci, s)],
                    });
                }
                // In the gore: the first place along the ramp it has parted from the carriageway far enough, midway between.
                let index = RoadIndex::new(std::slice::from_ref(c));
                let apart = (c.width + ramp.width) / 2.0 + SIGN_GORE;
                let mut k = 1.0;
                while k * 2.0 < total {
                    let s = if e == 0 { k * 2.0 } else { total - k * 2.0 };
                    k += 1.0;
                    let here = point_at(&ramp.points, s, &ls);
                    let (p, t) = (here.p, here.t);
                    // (Plainly too near, by the index: a millimetre short of far enough, so the measure below never decides otherwise.)
                    if index.distance(0, p[0], p[1], Some(apart - 1e-3)) < f64::INFINITY {
                        continue;
                    }
                    let near = nearest(&c.points, p[0], p[1], Some(&cls));
                    let gap = near.dist - (c.width + ramp.width) / 2.0;
                    if gap < SIGN_GORE {
                        continue;
                    }
                    let q = point_at(&c.points, near.s, &cls).p;
                    // (Midway across the gap, out from both roads' middles: their edges half the gap away each.)
                    let f = (ramp.width / 2.0 + gap / 2.0)
                        / (if near.dist == 0.0 { 1.0 } else { near.dist });
                    out.push(SignPlace {
                        x: p[0] + (q[0] - p[0]) * f,
                        z: p[1] + (q[1] - p[1]) * f,
                        yaw: facing(t, way),
                        on: vec![(rk, s), (ci, near.s)],
                    });
                    break;
                }
            }
        }
        if !leaves {
            // By the street where it begins: on its right as the game shows it, a little way in.
            let s = if e == 0 {
                total - SIGN_RAMP_IN
            } else {
                SIGN_RAMP_IN
            };
            if s <= 0.0 || s >= total {
                continue;
            }
            let here = point_at(&ramp.points, s, &ls);
            let [x, z] = aside(here.p, here.t, way * (ramp.width / 2.0 + SIGN_OUT));
            out.push(SignPlace {
                x,
                z,
                yaw: facing(here.t, way),
                on: vec![(rk, s)],
            });
        }
    }
    out
}
