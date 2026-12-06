//! Road shapes, rules, joins and rasters: a port of web/src/game/roads.ts:384-904,1050-1094,1114-1176 (W0-029).
//!
//! Notes on the port: `loop` is `loop_` (a keyword); `Fit.box` is `box_`; the `RoadPlan | null` and `-1: none` of the
//! TS are `Option` and `i64`; TS default arguments are explicit parameters (named in each doc comment) except the two
//! option objects (`ThroughOpts`, `BranchOpts`); `roadIndex`'s `WeakMap` is left out (the caller keeps the `RoadIndex`).

use std::collections::HashMap;
use std::f64::consts::PI;

use client_base::noise::lerp;
use client_base::pmath;
use client_base::protocol_town::RoadKind;
use client_base::road_kinds::{ROAD_KIND, is_separated, kind_info};

use crate::roads_basics::{self, LANE_WIDTH, MAIN_WIDTH, Pt, RoadEnd, RoadPlan, SIDEWALK};
use crate::roads_basics::{curve, inside, left_of, lengths, point_at, range, round2, tangent};
use crate::roads_index::{RoadIndex, WALK_OFF_EDGE, deck_spans, in_spans, with_crosses};
use crate::roads_query::nearest;

type Rand<'a> = &'a mut dyn FnMut() -> f64;

/// A plain road: only its points, width and ends.
fn plan(points: Vec<Pt>, width: f64, ends: [RoadEnd; 2]) -> RoadPlan {
    RoadPlan {
        points,
        width,
        ends,
        name: None,
        lots: None,
        island: None,
        kind: None,
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

/// `x || 1`: a zero or a NaN is 1.
fn or_one(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() { 1.0 } else { x }
}

/// `Math.sign`.
fn sign(x: f64) -> f64 {
    if x > 0.0 {
        1.0
    } else if x < 0.0 {
        -1.0
    } else {
        x
    }
}

// ---- shapes ------------------------------------------------------------------------------

/// Which way a `through` road runs across its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Along {
    X,
    Z,
}

/// `through`'s options (TS defaults: `along` x, `at` 0.5, `amp` 10, `bends` 2, `width` `MAIN_WIDTH`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThroughOpts {
    pub along: Along,
    pub at: f64,
    pub amp: f64,
    pub bends: f64,
    pub width: f64,
}

impl Default for ThroughOpts {
    fn default() -> Self {
        ThroughOpts {
            along: Along::X,
            at: 0.5,
            amp: 10.0,
            bends: 2.0,
            width: MAIN_WIDTH,
        }
    }
}

/// A road across the whole of `box` (along x, or along z), winding gently: `bends` turns, as far as
/// `amp` m off the middle (`at`: where across the box its middle runs, 0..1). Both ends lead out of town.
pub fn through(rand: Rand, box_: roads_basics::Box, opts: ThroughOpts) -> RoadPlan {
    let ThroughOpts {
        along,
        at,
        amp,
        bends,
        width,
    } = opts;
    let (len, across) = if along == Along::X {
        (box_.w, box_.d)
    } else {
        (box_.d, box_.w)
    };
    let n = bends + 2.0;
    let mut ctrl: Vec<Pt> = Vec::new();
    let mut i = 0.0;
    while i <= n {
        let u = lerp(-24.0, len + 24.0, i / n);
        // Straight where it leaves town (the country road goes on from there).
        let off = if i == 0.0 || i == n {
            0.0
        } else {
            (if i % 2.0 != 0.0 { 1.0 } else { -1.0 }) * amp * range(&mut *rand, 0.45, 1.0)
        };
        let v = across * at + off;
        ctrl.push(if along == Along::X { [u, v] } else { [v, u] });
        i += 1.0;
    }
    plan(
        curve(&ctrl, 1.0, false),
        width,
        [RoadEnd::Out, RoadEnd::Out],
    )
}

/// `branch`'s options (TS defaults: `width` `LANE_WIDTH`, `end` dead).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BranchOpts {
    pub width: f64,
    pub end: RoadEnd,
}

impl Default for BranchOpts {
    fn default() -> Self {
        BranchOpts {
            width: LANE_WIDTH,
            end: RoadEnd::Dead,
        }
    }
}

/// A lane off `parent` at arc length `s`, on its `side` (+1 or -1), `length` m long, curling `curl` radians
/// as it goes (a dead end, or `end`).
pub fn branch(
    parent: &RoadPlan,
    s: f64,
    side: f64,
    length: f64,
    curl: f64,
    opts: BranchOpts,
) -> RoadPlan {
    let at = point_at(&parent.points, s, &lengths(&parent.points));
    let (p, t) = (at.p, at.t);
    let l = left_of(t);
    let n: Pt = [l[0] * side, l[1] * side];
    let turn = |a: f64| -> Pt {
        [
            n[0] * pmath::cos(a) - n[1] * pmath::sin(a),
            n[0] * pmath::sin(a) + n[1] * pmath::cos(a),
        ]
    };
    let mut ctrl: Vec<Pt> = vec![p];
    for k in [0.34, 0.67, 1.0] {
        let d = turn(curl * k);
        let prev = ctrl[ctrl.len() - 1];
        ctrl.push([
            prev[0] + d[0] * length * 0.34,
            prev[1] + d[1] * length * 0.34,
        ]);
    }
    plan(
        curve(&ctrl, 1.0, false),
        opts.width,
        [RoadEnd::Join, opts.end],
    )
}

/// What `loop_` makes: the crescent road and the green it encloses with its parent.
#[derive(Clone, Debug, PartialEq)]
pub struct Loop {
    pub road: RoadPlan,
    pub green: Vec<Pt>,
}

/// A crescent off `parent`: leaves it at arc length `s0` and comes back at `s1`, bowing out `depth`
/// m on its `side` round a green (the green: what it encloses with the parent, `green`). (`width`: TS default `LANE_WIDTH`.)
pub fn loop_(parent: &RoadPlan, s0: f64, s1: f64, side: f64, depth: f64, width: f64) -> Loop {
    let pls = lengths(&parent.points);
    let a = point_at(&parent.points, s0, &pls);
    let b = point_at(&parent.points, s1, &pls);
    let out = |q: &roads_basics::PointAt, k: f64| -> Pt {
        let n = left_of(q.t);
        [
            q.p[0] + n[0] * side * depth * k,
            q.p[1] + n[1] * side * depth * k,
        ]
    };
    let mid = point_at(&parent.points, (s0 + s1) / 2.0, &pls);
    let ctrl: Vec<Pt> = vec![a.p, out(&a, 0.75), out(&mid, 1.05), out(&b, 0.75), b.p];
    let points = curve(&ctrl, 1.0, false);
    let back: Vec<Pt> = parent
        .points
        .iter()
        .enumerate()
        .filter(|(i, _)| pls[*i] > s0 && pls[*i] < s1)
        .map(|(_, p)| *p)
        .rev()
        .collect();
    let mut green = points.clone();
    green.extend(back);
    Loop {
        road: plan(points, width, [RoadEnd::Join, RoadEnd::Join]),
        green,
    }
}

/// A lane round a clearing: a closed loop round (`cx`, `cz`), `rx` by `rz` m, wobbling a little. (`width`: TS default `LANE_WIDTH`.)
pub fn ring(rand: Rand, cx: f64, cz: f64, rx: f64, rz: f64, width: f64) -> RoadPlan {
    let n = 7.0;
    let turn = rand() * PI * 2.0;
    let mut ctrl: Vec<Pt> = Vec::new();
    let mut i = 0.0;
    while i < n {
        let a = turn + (i / n) * PI * 2.0;
        let k = range(&mut *rand, 0.88, 1.08);
        ctrl.push([cx + pmath::cos(a) * rx * k, cz + pmath::sin(a) * rz * k]);
        i += 1.0;
    }
    plan(
        curve(&ctrl, 1.0, true),
        width,
        [RoadEnd::Loop, RoadEnd::Loop],
    )
}

/// A roundabout: a small ring round (`cx`, `cz`), `r` m to the middle of its lane, a fountain in the middle. (`width`: TS default `LANE_WIDTH`.)
pub fn roundabout(cx: f64, cz: f64, r: f64, width: f64) -> RoadPlan {
    let n = f64::max(12.0, client_base::js::round((2.0 * PI * r) / 1.5));
    let ctrl: Vec<Pt> = (0..n as usize)
        .map(|i| {
            let i = i as f64;
            [
                cx + pmath::cos((i / n) * PI * 2.0) * r,
                cz + pmath::sin((i / n) * PI * 2.0) * r,
            ]
        })
        .collect();
    let mut road = plan(
        curve(&ctrl, 1.0, true),
        width,
        [RoadEnd::Loop, RoadEnd::Loop],
    );
    road.island = Some("fountain".to_string());
    road
}

/// Where two roads cross (nearest the middle of each, if they cross more than once): None if they don't come within `within` m. (TS default `within` 2.)
pub fn crossing(a: &RoadPlan, b: &RoadPlan, within: f64) -> Option<Pt> {
    let mut best: Option<(f64, Pt)> = None;
    for p in &a.points {
        let dist = nearest(&b.points, p[0], p[1], None).dist;
        if dist < within && best.is_none_or(|(d, _)| dist < d) {
            best = Some((dist, *p));
        }
    }
    best.map(|(_, p)| p)
}

/// `road` with what lies within `r` m of `c` taken out: the pieces either side, joining what goes there.
pub fn cut_around(road: &RoadPlan, c: Pt, r: f64) -> Vec<RoadPlan> {
    let near = |p: &Pt| pmath::hypot(p[0] - c[0], p[1] - c[1]) < r;
    let Some(first) = road.points.iter().position(near) else {
        return vec![road.clone()];
    };
    let mut last = first;
    while last + 1 < road.points.len() && near(&road.points[last + 1]) {
        last += 1;
    }
    let mut pieces: Vec<RoadPlan> = Vec::new();
    if first >= 2 {
        let mut p = road.clone();
        p.points = road.points[..first + 1].to_vec();
        p.ends = [road.ends[0], RoadEnd::Join];
        pieces.push(p);
    }
    if road.points.len() - last >= 3 {
        let mut p = road.clone();
        p.points = road.points[last..].to_vec();
        p.ends = [RoadEnd::Join, road.ends[1]];
        pieces.push(p);
    }
    pieces
}

/// A lane through points of the caller's choosing (`ends`: what is at each end). (`width`: TS default `LANE_WIDTH`.)
pub fn lane(ctrl: &[Pt], ends: [RoadEnd; 2], width: f64) -> RoadPlan {
    plan(curve(ctrl, 1.0, false), width, ends)
}

/// A polyline with points put in along its longer stretches, none longer than `most` m: what
/// `curve` makes of it keeps to it (a long stretch beside a short one swings the curve out past
/// the short one's end and back, a kink).
pub fn evenly(pts: &[Pt], most: f64) -> Vec<Pt> {
    let mut out: Vec<Pt> = if pts.is_empty() {
        Vec::new()
    } else {
        vec![pts[0]]
    };
    for i in 1..pts.len() {
        let n = (pmath::hypot(pts[i - 1][0] - pts[i][0], pts[i - 1][1] - pts[i][1]) / most).ceil();
        let mut k = 1.0;
        while k < n {
            out.push([
                pts[i - 1][0] + ((pts[i][0] - pts[i - 1][0]) * k) / n,
                pts[i - 1][1] + ((pts[i][1] - pts[i - 1][1]) * k) / n,
            ]);
            k += 1.0;
        }
        out.push(pts[i]);
    }
    out
}

// ---- joining the roads up ------------------------------------------------------------------

/// A lane left with a dead end (a court) reaches at most this far past the last road it meets (m).
pub const COURT: f64 = 45.0;
/// Roads running alongside each other keep this far apart (m, from the other's edge to the middle).
pub const APART: f64 = 18.0;
/// Cross streets keep further from the roads they run alongside (room for a lot between, m).
const STREETS_APART: f64 = 30.0;
/// Where a road meets another, no third comes within this of it (m).
pub const ROOM: f64 = 14.0;
/// The tightest bend a new stretch of road takes (m, to its middle), and the least angle it meets a road at.
const TIGHTEST: f64 = 9.0;
pub const MEET: f64 = (35.0 * PI) / 180.0;
/// How far a dead end looks for a road to go on to (m).
const REACH: f64 = 120.0;

/// Where new stretches of road may run: inside `box_`, `margin` m from its edge (default 14), off the `greens`.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub box_: roads_basics::Box,
    pub margin: Option<f64>,
    pub greens: Option<Vec<Vec<Pt>>>,
}

fn unit(x: f64, z: f64) -> Pt {
    let l = or_one(pmath::hypot(x, z));
    [x / l, z / l]
}
/// `v` turned `a` radians.
fn turned([x, z]: Pt, a: f64) -> Pt {
    [
        x * pmath::cos(a) - z * pmath::sin(a),
        x * pmath::sin(a) + z * pmath::cos(a),
    ]
}
fn dot(a: Pt, b: Pt) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
/// The signed angle from `a` to `b` (radians).
fn angle_to(a: Pt, b: Pt) -> f64 {
    pmath::atan2(a[0] * b[1] - a[1] * b[0], dot(a, b))
}

/// The way a road leaves at its last point (a unit direction, from 3 m back).
pub fn end_dir(pts: &[Pt]) -> Pt {
    let ls = lengths(pts);
    let back = point_at(pts, ls[ls.len() - 1] - 3.0, &ls).p;
    let e = pts[pts.len() - 1];
    unit(e[0] - back[0], e[1] - back[1])
}

/// A smooth stretch of road from `a`, leaving it along `da`, to `b`, arriving along `db` (unit
/// directions): a cubic Bézier, as a `curve` (a point every metre or so).
pub fn connector(a: Pt, da: Pt, b: Pt, db: Pt) -> Vec<Pt> {
    let k = pmath::hypot(b[0] - a[0], b[1] - a[1]) * 0.38;
    let p1: Pt = [a[0] + da[0] * k, a[1] + da[1] * k];
    let p2: Pt = [b[0] - db[0] * k, b[1] - db[1] * k];
    let mut ctrl: Vec<Pt> = Vec::new();
    for i in 0..=6 {
        let t = i as f64 / 6.0;
        let (u0, u1, u2, u3) = (
            pmath::pow(1.0 - t, 3.0),
            3.0 * pmath::pow(1.0 - t, 2.0) * t,
            3.0 * (1.0 - t) * t * t,
            pmath::pow(t, 3.0),
        );
        ctrl.push([
            u0 * a[0] + u1 * p1[0] + u2 * p2[0] + u3 * b[0],
            u0 * a[1] + u1 * p1[1] + u2 * p2[1] + u3 * b[1],
        ]);
    }
    curve(&ctrl, 1.0, false)
}

/// What `bends` finds: how far a polyline turns left and right, and whether it bends too tight.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bends {
    pub left: f64,
    pub right: f64,
    pub tight: bool,
}

/// How far a polyline turns left and right (radians, over 3 m steps), and whether it bends tighter than `TIGHTEST` anywhere.
pub fn bends(pts: &[Pt]) -> Bends {
    let ls = lengths(pts);
    let big_l = ls[ls.len() - 1];
    let (mut left, mut right, mut tight) = (0.0, 0.0, false);
    let mut prev: Option<Pt> = None;
    let mut s = 0.0;
    while s + 3.0 <= big_l + 1e-6 {
        let a = point_at(pts, s, &ls).p;
        let b = point_at(pts, f64::min(big_l, s + 3.0), &ls).p;
        let t = unit(b[0] - a[0], b[1] - a[1]);
        if let Some(prev) = prev {
            let d = angle_to(prev, t);
            if d > 0.0 {
                left += d;
            } else {
                right -= d;
            }
            if d.abs() > 3.0 / TIGHTEST {
                tight = true;
            }
        }
        prev = Some(t);
        s += 3.0;
    }
    Bends { left, right, tight }
}

/// Whether a new stretch of road (`pts`, `width` wide) fits among `roads`: inside the box and off
/// the greens, touching no road but road `from` at its start and road `to` at its end (-1: none),
/// and nowhere running alongside another nearer than `apart` (m, from its edge; TS default `APART`). `skip`: roads it
/// may cross (step 2's street over a footpath, which it then cuts: `edit/streets.ts`); none, else.
#[allow(clippy::too_many_arguments)]
pub fn clear_of(
    pts: &[Pt],
    width: f64,
    roads: &[RoadPlan],
    index: &RoadIndex,
    fit: &Fit,
    from: i64,
    to: i64,
    apart: f64,
    skip: Option<&dyn Fn(usize) -> bool>,
) -> bool {
    let m = fit.margin.unwrap_or(14.0);
    if pts
        .iter()
        .any(|&[x, z]| x < m || z < m || x > fit.box_.w - m || z > fit.box_.d - m)
    {
        return false;
    }
    let ls = lengths(pts);
    let big_l = ls[ls.len() - 1];
    let no_greens: Vec<Vec<Pt>> = Vec::new();
    let greens = fit.greens.as_ref().unwrap_or(&no_greens);
    let widest = roads.iter().fold(width, |m, r| f64::max(m, r.width));
    for i in 0..pts.len() {
        let [x, z] = pts[i];
        let (s, u) = (ls[i], big_l - ls[i]);
        if s > 4.0 && u > 4.0 && greens.iter().any(|g| inside(g, x, z)) {
            return false;
        }
        let t = tangent(pts, i, 1);
        for (r, near) in index.around(x, z, widest / 2.0 + apart) {
            if skip.is_some_and(|f| f(r)) {
                continue;
            }
            let clear = roads[r].width / 2.0 + width / 2.0 + 1.0;
            // (Where it leaves its road and where it meets the other, it comes in at 35° or more.)
            let free = clear * 1.8 + 1.0;
            if near.dist < clear
                && !((r as i64 == from && s < free) || (r as i64 == to && u < free))
            {
                return false;
            }
            // Alongside: beside the other (not beyond its end), running the same way.
            if s > 20.0
                && u > 20.0
                && near.dist < roads[r].width / 2.0 + apart
                && dot(t, near.t).abs() > pmath::cos(MEET)
            {
                let q = point_at(&roads[r].points, near.s, &lengths(&roads[r].points)).p;
                if dot([x - q[0], z - q[1]], near.t).abs() < near.dist * 0.5 {
                    return false;
                }
            }
        }
    }
    true
}

/// Whether no road but `except` (nor one `skip` says, as `clear_of`'s) comes within `ROOM` m of `p` (room for a junction there).
pub fn room_at(
    index: &RoadIndex,
    p: Pt,
    except: &[usize],
    skip: Option<&dyn Fn(usize) -> bool>,
) -> bool {
    for (r, _) in index.around(p[0], p[1], ROOM) {
        if !except.contains(&r) && !skip.is_some_and(|f| f(r)) {
            return false;
        }
    }
    true
}

/// A way for road `from`'s dead end (its last point) to go on: the new points, the road it meets (`to`, at its dead end if `dead`), its cost.
struct Join {
    from: usize,
    to: usize,
    dead: bool,
    pts: Vec<Pt>,
    cost: f64,
}

/// One place a dead end might go on to.
struct Cand {
    t: Pt,
    a: Pt,
    to: usize,
    dead: bool,
    est: f64,
}

/// The best way on from road `i`'s dead end (its last point) to another road, or to another's dead end; None if none fits.
fn join_for(roads: &[RoadPlan], index: &RoadIndex, i: usize, fit: &Fit) -> Option<Join> {
    let r = &roads[i];
    let e = r.points[r.points.len() - 1];
    let d = end_dir(&r.points);
    let mut cands: Vec<Cand> = Vec::new();
    let mut add = |t: Pt, a: Pt, to: usize, dead: bool| {
        let v = unit(t[0] - e[0], t[1] - e[1]);
        let l = pmath::hypot(t[0] - e[0], t[1] - e[1]);
        if l < 8.0 || l > REACH || dot(v, d) < -0.3 {
            return;
        }
        // One bend: the way there between the way out and the way in.
        let (turn, first) = (angle_to(d, a), angle_to(d, v));
        let between =
            sign(first) == sign(turn) || first.abs() < 0.15 || angle_to(v, a).abs() < 0.15;
        cands.push(Cand {
            t,
            a,
            to,
            dead,
            est: l + 12.0 * turn.abs() + (if between { 0.0 } else { 40.0 })
                - (if dead { 20.0 } else { 0.0 }),
        });
    };
    for (q, o) in roads.iter().enumerate() {
        if q == i
            || o.island.as_deref().is_some_and(|s| !s.is_empty())
            || o.kind == Some(RoadKind::Trail)
        {
            continue;
        }
        if o.ends[1] == RoadEnd::Dead {
            let dq = end_dir(&o.points);
            add(o.points[o.points.len() - 1], [-dq[0], -dq[1]], q, true);
        }
        let ls = lengths(&o.points);
        let lq = ls[ls.len() - 1];
        let closed = o.ends[0] == RoadEnd::Loop;
        let mut s = if closed { 0.0 } else { 10.0 };
        while s <= (if closed { lq - 2.0 } else { lq - 10.0 }) {
            let at = point_at(&o.points, s, &ls);
            let (t_pt, t) = (at.p, at.t);
            let n = left_of(t);
            let sgn = if dot([e[0] - t_pt[0], e[1] - t_pt[1]], n) >= 0.0 {
                1.0
            } else {
                -1.0
            };
            // Into the road from this side: square to it, or up to 32° off.
            let a0: Pt = [-n[0] * sgn, -n[1] * sgn];
            for tw in [0.0, 0.55, -0.55] {
                add(t_pt, turned(a0, tw), q, false);
            }
            s += 4.0;
        }
    }
    cands.sort_by(|x, y| {
        x.est
            .partial_cmp(&y.est)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut best: Option<Join> = None;
    let mut valid = 0;
    for c in cands.iter().take(120) {
        if best.as_ref().is_some_and(|b| c.est > b.cost + 40.0) {
            break;
        }
        let pts = connector(e, d, c.t, c.a);
        let b = bends(&pts);
        if b.tight || f64::min(b.left, b.right) > 0.3 {
            continue;
        }
        if !c.dead {
            // Square enough to the road it meets, with room there.
            let tq = point_at(
                &roads[c.to].points,
                index.along(c.to, c.t[0], c.t[1]),
                &lengths(&roads[c.to].points),
            )
            .t;
            if pmath::sin(angle_to(end_dir(&pts), tq)).abs() < pmath::sin(MEET) {
                continue;
            }
            if !room_at(index, c.t, &[c.to, i], None) {
                continue;
            }
        }
        if !clear_of(
            &pts,
            r.width,
            roads,
            index,
            fit,
            i as i64,
            c.to as i64,
            APART,
            None,
        ) {
            continue;
        }
        let ls = lengths(&pts);
        let cost = ls[ls.len() - 1] + 10.0 * (b.left + b.right) - (if c.dead { 20.0 } else { 0.0 });
        if best.as_ref().is_none_or(|bb| cost < bb.cost) {
            best = Some(Join {
                from: i,
                to: c.to,
                dead: c.dead,
                pts,
                cost,
            });
        }
        valid += 1;
        if valid >= 4 {
            break;
        }
    }
    best
}

/// `roads` with join `j` made: the lane goes on to the road it meets, or the two lanes are one.
fn joined(roads: &[RoadPlan], j: &Join) -> Vec<RoadPlan> {
    let r = &roads[j.from];
    let on = &j.pts[1.min(j.pts.len())..];
    if !j.dead {
        return roads
            .iter()
            .enumerate()
            .map(|(k, x)| {
                if k == j.from {
                    let mut n = r.clone();
                    n.points = r.points.iter().chain(on.iter()).copied().collect();
                    n.ends = [r.ends[0], RoadEnd::Join];
                    n
                } else {
                    x.clone()
                }
            })
            .collect();
    }
    let o = &roads[j.to];
    let mut one = r.clone();
    one.width = f64::max(r.width, o.width);
    one.points = r
        .points
        .iter()
        .chain(on[..on.len().saturating_sub(1)].iter())
        .chain(o.points.iter().rev())
        .copied()
        .collect();
    one.ends = [r.ends[0], o.ends[0]];
    let mut out = Vec::new();
    for (k, x) in roads.iter().enumerate() {
        if k == j.to {
            continue;
        }
        out.push(if k == j.from { one.clone() } else { x.clone() });
    }
    out
}

/// Arc length along road `i` of the last place another road's end meets it (0: none past its start).
fn last_join(roads: &[RoadPlan], index: &RoadIndex, i: usize) -> f64 {
    let mut last: f64 = 0.0;
    for (k, o) in roads.iter().enumerate() {
        if k == i {
            continue;
        }
        for p in [o.points[0], o.points[o.points.len() - 1]] {
            if index.distance(
                i,
                p[0],
                p[1],
                Some(f64::max(o.width, roads[i].width) / 2.0 + 1.0),
            ) < f64::INFINITY
            {
                last = f64::max(last, index.along(i, p[0], p[1]));
            }
        }
    }
    last
}

/// Road `r` up to arc length `s`.
fn cut_at(r: &RoadPlan, s: f64) -> Vec<Pt> {
    let ls = lengths(&r.points);
    let mut keep: Vec<Pt> = r
        .points
        .iter()
        .enumerate()
        .filter(|(k, _)| ls[*k] < s - 0.5)
        .map(|(_, p)| *p)
        .collect();
    keep.push(point_at(&r.points, s, &ls).p);
    keep
}

/// The town's lanes joined up: every dead end goes on to the nearest road it fits to (or another
/// dead end, the two lanes made one), by a smooth stretch of road with one bend at most, crossing
/// nothing, meeting the other road at 35° or more and keeping clear of the roads alongside it
/// (`Fit`: inside the box, off the greens). Those it can't stay courts, the shortest `courts` of
/// them (TS default 2; cut to `COURT` m past the last road they meet); the others are taken back to that road.
pub fn connect(laid: &[RoadPlan], fit: &Fit, courts: usize) -> Vec<RoadPlan> {
    // Each lane's dead end at its end.
    let mut roads: Vec<RoadPlan> = laid
        .iter()
        .map(|r| {
            if r.ends[0] == RoadEnd::Dead && r.ends[1] != RoadEnd::Dead {
                let mut n = r.clone();
                n.points.reverse();
                n.ends = [r.ends[1], r.ends[0]];
                n
            } else {
                r.clone()
            }
        })
        .collect();
    let lane = |r: &RoadPlan| r.ends[1] == RoadEnd::Dead && r.kind != Some(RoadKind::Trail);
    for _guard in 0..40 {
        let best = {
            let index = RoadIndex::new(&roads);
            let mut best: Option<Join> = None;
            for (i, r) in roads.iter().enumerate() {
                if !lane(r) {
                    continue;
                }
                let j = join_for(&roads, &index, i, fit);
                if let Some(j) = j
                    && best.as_ref().is_none_or(|b| j.cost < b.cost)
                {
                    best = Some(j);
                }
            }
            best
        };
        let Some(best) = best else { break };
        roads = joined(&roads, &best);
    }
    // The rest: the shortest stay courts, the others go back to the last road they meet.
    for _guard in 0..40 {
        // (Per dead end: its road, the arc length of the last road it meets, the length past it.)
        let mut dead: Vec<(usize, f64, f64)> = {
            let index = RoadIndex::new(&roads);
            roads
                .iter()
                .enumerate()
                .filter(|(_, r)| lane(r))
                .map(|(i, r)| {
                    let from = last_join(&roads, &index, i);
                    let ls = lengths(&r.points);
                    (i, from, ls[r.points.len() - 1] - from)
                })
                .collect()
        };
        dead.sort_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal));
        let long = dead.iter().take(courts).find(|c| c.2 > COURT + 0.5);
        if let Some(&(li, lfrom, _)) = long {
            let pts = cut_at(&roads[li], lfrom + COURT);
            roads[li].points = pts;
            continue;
        }
        let Some(&(ei, efrom, _)) = dead.get(courts) else {
            break;
        };
        if efrom < 0.5 {
            roads.remove(ei);
            continue;
        }
        roads = turn_corner(&roads, ei, efrom);
    }
    roads
}

/// Road `i` cut back to `s`, where another road's end meets it, and the two made one road round
/// the corner (rounded off), so neither ends at the other.
fn turn_corner(roads: &[RoadPlan], i: usize, s: f64) -> Vec<RoadPlan> {
    let r = &roads[i];
    let corner = point_at(&r.points, s, &lengths(&r.points)).p;
    let k = roads.iter().enumerate().position(|(n, o)| {
        n != i
            && [o.points[0], o.points[o.points.len() - 1]].iter().any(|p| {
                pmath::hypot(p[0] - corner[0], p[1] - corner[1])
                    < f64::max(o.width, r.width) / 2.0 + 1.5
            })
    });
    let Some(k) = k else {
        return roads
            .iter()
            .enumerate()
            .map(|(n, x)| {
                if n == i {
                    let mut c = x.clone();
                    c.points = cut_at(x, s);
                    c.ends = [x.ends[0], RoadEnd::Join];
                    c
                } else {
                    x.clone()
                }
            })
            .collect();
    };
    let o = &roads[k];
    let first = o.points[0];
    let o_last = o.points[o.points.len() - 1];
    // The other road leading away from the corner.
    let away = pmath::hypot(first[0] - corner[0], first[1] - corner[1])
        < pmath::hypot(o_last[0] - corner[0], o_last[1] - corner[1]);
    let on: Vec<Pt> = if away {
        o.points.clone()
    } else {
        o.points.iter().rev().copied().collect()
    };
    let on_ends: [RoadEnd; 2] = if away { o.ends } else { [o.ends[1], o.ends[0]] };
    let before = cut_at(r, f64::max(1.0, s - 8.0));
    let ls_on = lengths(&on);
    let after: Vec<Pt> = on
        .iter()
        .enumerate()
        .filter(|(n, _)| ls_on[*n] > 8.0)
        .map(|(_, p)| *p)
        .collect();
    let a = before[before.len() - 1];
    let b = after.first().copied().unwrap_or(on[on.len() - 1]);
    let da = end_dir(&before);
    let b1 = after.get(1).copied().unwrap_or(b);
    let db = unit(b1[0] - b[0], b1[1] - b[1]);
    let round = connector(a, da, b, db);
    let mut one = r.clone();
    one.width = f64::max(r.width, o.width);
    let mid = if round.len() >= 2 {
        &round[1..round.len() - 1]
    } else {
        &round[..0]
    };
    one.points = before
        .iter()
        .chain(mid.iter())
        .chain(after.iter())
        .copied()
        .collect();
    one.ends = [r.ends[0], on_ends[1]];
    let mut out = Vec::new();
    for (n, x) in roads.iter().enumerate() {
        if n == k {
            continue;
        }
        out.push(if n == i { one.clone() } else { x.clone() });
    }
    out
}

/// A cross street from road `from` at `p` (leaving along `dir`) to the first road ahead of it,
/// 30 to `reach` m away (TS default 110), if one fits as `connect`'s lanes do; None if not. (`width`: TS default `LANE_WIDTH`.)
#[allow(clippy::too_many_arguments)]
pub fn cross_street(
    roads: &[RoadPlan],
    index: &RoadIndex,
    from: usize,
    p: Pt,
    dir: Pt,
    fit: &Fit,
    reach: f64,
    width: f64,
) -> Option<RoadPlan> {
    let mut hit: Option<(f64, usize, f64)> = None;
    let mut k = 8.0;
    while k <= reach && hit.is_none() {
        let q: Pt = [p[0] + dir[0] * k, p[1] + dir[1] * k];
        if let Some(near) = index.nearest(q[0], q[1], Some(8.0))
            && near.dist < roads[near.road].width / 2.0
        {
            hit = Some((k, near.road, near.s));
        }
        k += 2.0;
    }
    let (hk, hroad, hs) = hit?;
    if hk < 40.0 || hroad == from {
        return None;
    }
    let to = &roads[hroad];
    if to.island.as_deref().is_some_and(|s| !s.is_empty()) || to.kind == Some(RoadKind::Trail) {
        return None;
    }
    let at = point_at(&to.points, hs, &lengths(&to.points));
    let (t_pt, tq) = (at.p, at.t);
    let n = left_of(tq);
    let sgn = if dot([p[0] - t_pt[0], p[1] - t_pt[1]], n) >= 0.0 {
        1.0
    } else {
        -1.0
    };
    let a = unit(dir[0] - n[0] * sgn, dir[1] - n[1] * sgn);
    let pts = connector(p, dir, t_pt, a);
    let b = bends(&pts);
    if b.tight || f64::min(b.left, b.right) > 0.3 {
        return None;
    }
    let tp = point_at(
        &roads[from].points,
        index.along(from, p[0], p[1]),
        &lengths(&roads[from].points),
    )
    .t;
    if pmath::sin(angle_to(dir, tp)).abs() < pmath::sin(MEET)
        || pmath::sin(angle_to(end_dir(&pts), tq)).abs() < pmath::sin(MEET)
    {
        return None;
    }
    if !room_at(index, p, &[from], None) || !room_at(index, t_pt, &[hroad], None) {
        return None;
    }
    if !clear_of(
        &pts,
        width,
        roads,
        index,
        fit,
        from as i64,
        hroad as i64,
        STREETS_APART,
        None,
    ) {
        return None;
    }
    Some(plan(pts, width, [RoadEnd::Join, RoadEnd::Join]))
}

// ---- the land the roads take ---------------------------------------------------------------

/// What `raster_roads`' `along` gives per road: whether a tile reached at arc length `s` along it counts.
pub type AlongOf<'a> = &'a dyn Fn(&RoadPlan) -> std::boxed::Box<dyn Fn(f64) -> bool>;

/// Tiles of a `w` × `d` area (1, else 0) that roads reach: those whose middle is within `reach(road)`
/// of a road's middle (plus `slack`: within it, any of the tile). `along`: per road, whether a tile
/// reached at arc length `s` along it counts (all of them, none given). `mask`: the tiles set already
/// (set more in it; a fresh one, else).
pub fn raster_roads<'a>(
    roads: impl IntoIterator<Item = &'a RoadPlan>,
    w: usize,
    d: usize,
    reach: &dyn Fn(&RoadPlan) -> f64,
    slack: f64,
    along: Option<AlongOf<'_>>,
    mask: Option<Vec<u8>>,
) -> Vec<u8> {
    let mut mask = mask.unwrap_or_else(|| vec![0u8; w * d]);
    let (wf, df) = (w as f64, d as f64);
    for r in roads {
        let far = reach(r) + slack;
        let counts = along.map(|f| f(r));
        let ls = if along.is_some() {
            Some(lengths(&r.points))
        } else {
            None
        };
        for i in 0..r.points.len().saturating_sub(1) {
            let ([ax, az], [bx, bz]) = (r.points[i], r.points[i + 1]);
            let (dx, dz) = (bx - ax, bz - az);
            let l2 = or_one(dx * dx + dz * dz);
            let (x0, x1) = (
                f64::max(0.0, (f64::min(ax, bx) - far).floor()),
                f64::min(wf - 1.0, (f64::max(ax, bx) + far).ceil()),
            );
            let (z0, z1) = (
                f64::max(0.0, (f64::min(az, bz) - far).floor()),
                f64::min(df - 1.0, (f64::max(az, bz) + far).ceil()),
            );
            let mut z = z0;
            while z <= z1 {
                let mut x = x0;
                while x <= x1 {
                    let at = z as usize * w + x as usize;
                    if mask[at] == 0 {
                        let (px, pz) = (x + 0.5, z + 0.5);
                        let t = ((px - ax) * dx + (pz - az) * dz) / l2;
                        let t = t.clamp(0.0, 1.0);
                        if pmath::hypot(px - (ax + dx * t), pz - (az + dz * t)) < far {
                            let ok = match (&counts, &ls) {
                                (Some(c), Some(ls)) => c(ls[i] + t * (ls[i + 1] - ls[i])),
                                _ => true,
                            };
                            if ok {
                                mask[at] = 1;
                            }
                        }
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
    }
    mask
}

/// How far (m) from a motorway's carriageway's middle nothing else is laid: its embankment and verge (`RoadKindInfo.keep`).
pub const MOTORWAY_KEEP: f64 = ROAD_KIND[RoadKind::Motorway as usize].keep;

/// How far (m) past a road's edge its kind keeps lots, woods and fields off (`RoadKindInfo.keep`), 0 for most (its edge is enough: `road_mask`'s `clear`).
/// (The TS takes `Pick<RoadPlan, 'kind' | 'width'>`.)
pub fn keep_of(kind: Option<RoadKind>, width: f64) -> f64 {
    f64::max(0.0, kind_info(kind).keep - width / 2.0)
}

/// Tiles of a `w` × `d` area within `clear` m (TS default 0.5) of a road's edge (1), else 0: where no lot may lie. A motorway's or a ramp's
/// reach is its kept land's (`keep_of`), deck and all: under an overpass the land is the road's below, not a lot's, and
/// between a motorway's two carriageways nothing is laid.
pub fn road_mask(roads: &[RoadPlan], w: usize, d: usize, clear: f64) -> Vec<u8> {
    // (Any of the tile: a road's edge through its corner too.)
    raster_roads(
        roads,
        w,
        d,
        &|r| r.width / 2.0 + f64::max(clear, keep_of(r.kind, r.width)),
        0.7,
        None,
        None,
    )
}

/// Tiles of a `w` × `d` area (1) nobody on foot may stand on: a road no one walks along (a motorway's carriageway, a
/// ramp: `is_separated`) where it lies on the land, out to its edge and `WALK_OFF_EDGE` past it, but not under its
/// decks (`deck_spans`: the land there the road's below, or anyone's), nor where a ramp meets a road people walk along
/// (the street at its end, and its sidewalks). None where no road keeps walkers off: what the town file's
/// `terrain.blocked` holds.
pub fn walker_blocked(roads: &[RoadPlan], w: usize, d: usize) -> Option<Vec<u8>> {
    let off: Vec<&RoadPlan> = roads
        .iter()
        .filter(|r| r.points.len() >= 2 && is_separated(r.kind))
        .collect();
    if off.is_empty() {
        return None;
    }
    // (Out to its edge and past it, not under its decks.)
    let lay = |list: Vec<&RoadPlan>, mask: Option<Vec<u8>>| -> Vec<u8> {
        raster_roads(
            list,
            w,
            d,
            &|r| r.width / 2.0 + WALK_OFF_EDGE,
            0.0,
            Some(&|r: &RoadPlan| -> std::boxed::Box<dyn Fn(f64) -> bool> {
                let decks = deck_spans(r);
                std::boxed::Box::new(move |s| !in_spans(&decks, s, 0.0))
            }),
            mask,
        )
    };
    // (The ramps first, the roads people walk along cleared from them where they meet; then the motorway, whole.)
    let ramps: Vec<&RoadPlan> = off
        .iter()
        .copied()
        .filter(|r| r.kind != Some(RoadKind::Motorway))
        .collect();
    let has_ramps = !ramps.is_empty();
    let mut mask = lay(ramps, None);
    if has_ramps {
        let walked = raster_roads(
            roads.iter().filter(|r| !is_separated(r.kind)),
            w,
            d,
            &|r| r.width / 2.0,
            0.0,
            None,
            None,
        );
        for i in 0..mask.len() {
            if walked[i] != 0 {
                mask[i] = 0;
            }
        }
    }
    Some(lay(
        off.iter()
            .copied()
            .filter(|r| r.kind == Some(RoadKind::Motorway))
            .collect(),
        Some(mask),
    ))
}

/// Where along each of the roads `own` (indices into `roads`; arc lengths) another road meets it: its joined ends, and
/// where another road's end joins it or another runs by it close enough to touch (within half their widths and 2 m).
/// The other roads are looked along every `step` m (TS default 2; 0: at their points only), those `skip` names left out.
/// A `Map` in the TS: here the entries in insertion order.
pub fn road_meets(
    roads: &[RoadPlan],
    own: impl IntoIterator<Item = usize>,
    step: f64,
    skip: Option<&dyn Fn(usize) -> bool>,
) -> Vec<(usize, Vec<f64>)> {
    let mut meets: Vec<(usize, Vec<f64>)> = Vec::new();
    let mut at: HashMap<usize, usize> = HashMap::new();
    for r in own {
        let ls = lengths(&roads[r].points);
        let ends: Vec<f64> = roads[r]
            .ends
            .iter()
            .enumerate()
            .filter(|(_, e)| **e == RoadEnd::Join)
            .map(|(k, _)| if k != 0 { ls[ls.len() - 1] } else { 0.0 })
            .collect();
        match at.get(&r) {
            Some(&n) => meets[n].1 = ends,
            None => {
                at.insert(r, meets.len());
                meets.push((r, ends));
            }
        }
    }
    let index = RoadIndex::new(roads);
    for (j, o) in roads.iter().enumerate() {
        if skip.is_some_and(|f| f(j)) {
            continue;
        }
        let pts: Vec<Pt> = if step != 0.0 {
            evenly(&o.points, step)
        } else {
            o.points.clone()
        };
        for [x, z] in pts {
            for (r, hit) in index.around(x, z, 10.0) {
                if r != j
                    && let Some(&n) = at.get(&r)
                    && hit.dist <= (o.width + roads[r].width) / 2.0 + 2.0
                {
                    meets[n].1.push(hit.s);
                }
            }
        }
    }
    meets
}

/// Lanes that join a road begin at its kerb, not its middle: a lane's sidewalks then begin at the
/// road's, and it cuts the road's sidewalk only on its own side. (The road it joins: the one whose
/// middle is nearest the lane's end.)
pub fn trim_joins(roads: &[RoadPlan]) -> Vec<RoadPlan> {
    let all = RoadIndex::new(roads);
    roads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut pts = r.points.clone();
            for e in [0usize, 1] {
                if r.ends[e] != RoadEnd::Join {
                    continue;
                }
                let [ex, ez] = if e == 0 { pts[0] } else { pts[pts.len() - 1] };
                let mut parent: Option<usize> = None;
                let mut near = f64::INFINITY;
                for k in 0..roads.len() {
                    let d = if k == i {
                        f64::INFINITY
                    } else {
                        all.distance(k, ex, ez, Some(4.0))
                    };
                    if d < near {
                        parent = Some(k);
                        near = d;
                    }
                }
                let Some(parent) = parent else { continue };
                let kerb = roads[parent].width / 2.0 - SIDEWALK;
                let keep = |p: &Pt| all.distance(parent, p[0], p[1], Some(kerb + 1.0)) >= kerb;
                let kept: Vec<Pt> = if e == 0 {
                    pts[pts.iter().position(keep).unwrap_or(0)..].to_vec()
                } else {
                    pts[..pts.len() - pts.iter().rev().position(keep).unwrap_or(0)].to_vec()
                };
                if kept.len() >= 2 {
                    pts = kept;
                }
            }
            let mut n = r.clone();
            n.points = pts;
            n
        })
        .collect()
}

/// Roads cut to the town's rectangle (`w` × `d`, after it moved by `dx`, `dz`): a road's end
/// outside it now ends at its edge (`out`); one wholly outside it gone (what the others pass over or under, `crosses`,
/// numbered as they now are).
pub fn crop_roads(roads: &[RoadPlan], dx: f64, dz: f64, w: f64, d: f64) -> Vec<RoadPlan> {
    let mut out: Vec<RoadPlan> = Vec::new();
    let mut from: Vec<usize> = Vec::new();
    let within = |p: &Pt| p[0] >= 0.0 && p[1] >= 0.0 && p[0] <= w && p[1] <= d;
    for (ri, r) in roads.iter().enumerate() {
        let pts: Vec<Pt> = r.points.iter().map(|&[x, z]| [x + dx, z + dz]).collect();
        let Some(first) = pts.iter().position(within) else {
            continue;
        };
        let mut last = first;
        while last + 1 < pts.len() && within(&pts[last + 1]) {
            last += 1;
        }
        let mut kept: Vec<Pt> = pts[first..=last].to_vec();
        // Where it crosses the edge, exactly on it.
        let edge = |inner: Pt, outer: Pt| -> Pt {
            let mut t = 1.0;
            for (v, lo, hi, dv) in [
                (inner[0], 0.0, w, outer[0] - inner[0]),
                (inner[1], 0.0, d, outer[1] - inner[1]),
            ] {
                if v + dv * t < lo {
                    t = (lo - v) / dv;
                }
                if v + dv * t > hi {
                    t = (hi - v) / dv;
                }
            }
            [
                inner[0] + (outer[0] - inner[0]) * t,
                inner[1] + (outer[1] - inner[1]) * t,
            ]
        };
        let mut ends = r.ends;
        if first > 0 {
            kept.insert(0, edge(pts[first], pts[first - 1]));
            ends[0] = RoadEnd::Out;
        }
        if last < pts.len() - 1 {
            kept.push(edge(pts[last], pts[last + 1]));
            ends[1] = RoadEnd::Out;
        }
        if kept.len() >= 2 {
            let mut n = r.clone();
            // (A ring cut open has no middle left to stand anything in.)
            if ends != r.ends {
                n.island = None;
            }
            n.points = kept.iter().map(|&[x, z]| [round2(x), round2(z)]).collect();
            n.ends = ends;
            out.push(n);
            from.push(ri);
        }
    }
    with_crosses(out, &from)
}

/// Where a road leads out of town: the point and the way out there (a unit direction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoadOut {
    pub x: f64,
    pub z: f64,
    pub dx: f64,
    pub dz: f64,
}

/// Where the roads lead out of town (their `out` ends), and the way out there (a unit direction).
pub fn road_ends(roads: &[RoadPlan]) -> Vec<RoadOut> {
    let mut out = Vec::new();
    for r in roads {
        for e in [0usize, 1] {
            if r.ends[e] != RoadEnd::Out {
                continue;
            }
            let pts = &r.points;
            let (end, before) = if e == 0 {
                (pts[0], pts[1])
            } else {
                (pts[pts.len() - 1], pts[pts.len() - 2])
            };
            let l = or_one(pmath::hypot(end[0] - before[0], end[1] - before[1]));
            out.push(RoadOut {
                x: end[0],
                z: end[1],
                dx: (end[0] - before[0]) / l,
                dz: (end[1] - before[1]) / l,
            });
        }
    }
    out
}

/// Where residents leave town: the roads' `out` ends, a little inside the town's edge.
pub fn road_exits(roads: &[RoadPlan], w: f64, d: f64) -> Vec<Pt> {
    road_ends(roads)
        .into_iter()
        .map(|RoadOut { x, z, .. }| {
            [
                f64::max(0.5, f64::min(w - 0.5, x)),
                f64::max(0.5, f64::min(d - 0.5, z)),
            ]
        })
        .collect()
}

// not ported: roads.test.ts tests render/shared/roads (its `roads as drawn` cases need other modules); the cases below are this unit's own.
#[cfg(test)]
mod tests {
    use super::*;

    fn line(x0: f64, z0: f64, x1: f64, z1: f64, n: usize) -> Vec<Pt> {
        (0..=n)
            .map(|i| {
                [
                    x0 + ((x1 - x0) * i as f64) / n as f64,
                    z0 + ((z1 - z0) * i as f64) / n as f64,
                ]
            })
            .collect()
    }

    #[test]
    fn through_runs_across_the_box_out_at_both_ends() {
        let mut rand = || 0.5;
        let r = through(
            &mut rand,
            roads_basics::Box { w: 100.0, d: 60.0 },
            ThroughOpts::default(),
        );
        assert_eq!(r.ends, [RoadEnd::Out, RoadEnd::Out]);
        assert_eq!(r.points[0], [-24.0, 30.0]);
        assert_eq!(r.points[r.points.len() - 1], [124.0, 30.0]);
        assert_eq!(r.width, MAIN_WIDTH);
    }

    #[test]
    fn evenly_puts_points_in_long_stretches() {
        assert_eq!(evenly(&[[0.0, 0.0], [10.0, 0.0]], 4.0).len(), 4);
        assert_eq!(evenly(&[], 4.0).len(), 0);
    }

    #[test]
    fn cut_around_leaves_the_pieces_either_side() {
        let road = plan(
            line(0.0, 0.0, 100.0, 0.0, 100),
            6.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        let pieces = cut_around(&road, [50.0, 0.0], 5.0);
        assert_eq!(pieces.len(), 2);
        assert_eq!(pieces[0].points.len(), 47);
        assert_eq!(pieces[0].ends, [RoadEnd::Out, RoadEnd::Join]);
        assert_eq!(pieces[1].points[0], [54.0, 0.0]);
        assert_eq!(pieces[1].ends, [RoadEnd::Join, RoadEnd::Out]);
        assert_eq!(cut_around(&road, [50.0, 40.0], 5.0), vec![road]);
    }

    #[test]
    fn crossing_finds_where_two_roads_meet() {
        let a = plan(
            line(0.0, 50.0, 100.0, 50.0, 100),
            7.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        let b = plan(
            line(50.0, 0.0, 50.0, 100.0, 100),
            7.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        assert_eq!(crossing(&a, &b, 2.0), Some([50.0, 50.0]));
        let c = plan(
            line(0.0, 10.0, 100.0, 10.0, 100),
            7.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        assert_eq!(crossing(&a, &c, 2.0), None);
    }

    #[test]
    fn road_mask_marks_the_tiles_by_the_road() {
        let road = plan(
            line(0.0, 5.0, 20.0, 5.0, 20),
            7.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        let mask = road_mask(&[road], 20, 30, 0.5);
        assert_eq!(mask[5 * 20 + 10], 1);
        assert_eq!(mask[20 * 20 + 10], 0);
        assert_eq!(MOTORWAY_KEEP, 25.0);
        assert!(
            walker_blocked(
                &[plan(
                    line(0.0, 5.0, 20.0, 5.0, 20),
                    7.0,
                    [RoadEnd::Out, RoadEnd::Out]
                )],
                20,
                30
            )
            .is_none()
        );
    }

    #[test]
    fn crop_roads_ends_a_road_at_the_edge() {
        let road = plan(
            line(-10.0, 50.0, 110.0, 50.0, 12),
            7.0,
            [RoadEnd::Dead, RoadEnd::Dead],
        );
        let out = crop_roads(&[road], 0.0, 0.0, 100.0, 100.0);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].ends, [RoadEnd::Out, RoadEnd::Out]);
        assert_eq!(out[0].points[0], [0.0, 50.0]);
        assert_eq!(out[0].points[out[0].points.len() - 1], [100.0, 50.0]);
        let gone = plan(
            line(-50.0, 50.0, -10.0, 50.0, 4),
            7.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        assert!(crop_roads(&[gone], 0.0, 0.0, 100.0, 100.0).is_empty());
    }

    #[test]
    fn road_ends_and_exits_lead_out_of_town() {
        let road = plan(
            line(0.0, 50.0, 100.0, 50.0, 10),
            7.0,
            [RoadEnd::Out, RoadEnd::Dead],
        );
        let ends = road_ends(std::slice::from_ref(&road));
        assert_eq!(
            ends,
            vec![RoadOut {
                x: 0.0,
                z: 50.0,
                dx: -1.0,
                dz: 0.0
            }]
        );
        assert_eq!(road_exits(&[road], 100.0, 100.0), vec![[0.5, 50.0]]);
    }

    #[test]
    fn trim_joins_begins_a_lane_at_the_kerb() {
        let road = plan(
            line(0.0, 50.0, 100.0, 50.0, 100),
            7.0,
            [RoadEnd::Out, RoadEnd::Out],
        );
        let lane_ = plan(
            line(50.0, 50.0, 50.0, 90.0, 40),
            6.0,
            [RoadEnd::Join, RoadEnd::Dead],
        );
        let out = trim_joins(&[road, lane_]);
        let z = out[1].points[0][1];
        assert!((50.0 + 3.5 - SIDEWALK..50.0 + 3.5 - SIDEWALK + 1.0).contains(&z));
    }

    #[test]
    fn bends_of_a_straight_line_are_nil() {
        let b = bends(&line(0.0, 0.0, 60.0, 0.0, 60));
        assert_eq!((b.left, b.right, b.tight), (0.0, 0.0, false));
    }
}
