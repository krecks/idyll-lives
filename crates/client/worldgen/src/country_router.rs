//! The country roads' router: a port of web/src/game/countryRouter.ts (but `Cells`: `country_cells.rs`, W0-038) (G-04).
//!
//! A country road leaves an area by a street's end straight on or by a T square off a street, and is a path over the
//! land's 8 m cells that turns as a road does (`steer`), smoothed into a curve with no hairpins (`COUNTRY_TURN`); one
//! whose path follows a road laid already shares it (`shared`). It draws nothing at random.
//!
//! The TS router keeps the world's road list and reads it afresh each call (the caller adds to it): here the methods
//! that read it take it (`roads`). A `Way`'s port is a copy (`Port::used` as it was when the way was made), and "the
//! way's point is its port's own" (the TS's `w.p === w.port.p`, an identity) is the points being equal.

use client_base::js;
use client_base::pmath;
use client_base::protocol_town::RoadKind;
use client_base::road_kinds::is_separated;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f64::consts::{PI, SQRT_2};

use crate::country_cells::{CELL, Cells};
use crate::land_masks::simplify;
use crate::roads::{
    Nearest, RoadEnd, RoadIndex, RoadPlan, beside_any, curve, dist, evenly, left_of, lengths,
    nearest, point_at, round2, sharpest_turn, tangent,
};
use crate::roads_basics::Pt;
use crate::town_types::Rect;

/// Every road in a big world is this wide at least (m): two cars pass on it in their lanes.
pub const ROAD_WIDTH: f64 = 7.0;
/// Country roads' width (m).
pub const COUNTRY_WIDTH: f64 = ROAD_WIDTH;
/// A T off a street costs this much more than a port to leave by (m).
pub const SIDE_COST: f64 = 30.0;
const VIA_COST: f64 = 40.0;
const RETAKE_COST: f64 = 240.0;
const AHEAD: f64 = PI / 3.0;
const ASIDE: f64 = 30.0;
/// A country road's course, before it is smoothed into a curve, has a point at least this often (m).
pub const CTRL_APART: f64 = 16.0;
const SHARED_REACH: i64 = 2;
const SHARED_RUN: usize = 3;
const SHARED_GAP: usize = 2;
const SHARED_ANGLE: f64 = PI / 4.0;
const ALONGSIDE: f64 = 45.0;
/// A country road tries this many ways for one that doesn't wind round.
pub const TRIES: usize = 4;
const WINDING: f64 = PI;
const WINDING_OVER: f64 = 150.0;
/// A country road turns no sharper than this (radians) over any 40 m of it.
pub const COUNTRY_TURN: f64 = (70.0 * PI) / 180.0;
const TURN_SPARE: f64 = 0.05;
const LONG_LEADS: [f64; 3] = [24.0, 34.0, 44.0];
/// The steepest a country road climbs.
pub const COUNTRY_GRADE: f64 = 0.12;
/// A country road keeps under this grade where it can in a place's world.
pub const ROUTE_GRADE: f64 = 0.1;
const ROUTE_STEEP: f64 = 300.0;
const STEEP_OFF: f64 = 3.0;
/// What `onward` counts against a way on too steep to lay.
pub const STEEP_FAULT: f64 = 1000.0;
const TURN_COST: f64 = 1.0;
const TIGHT_COST: f64 = 2.0;
const DETOUR: f64 = 20.0;
const LOOSE_LIMIT: usize = 200000;
const LOOSE_COST: f64 = 12.0;
/// The world's edges (north, east, south, west): outwards.
pub const FACING: [Pt; 4] = [[0.0, -1.0], [1.0, 0.0], [0.0, 1.0], [-1.0, 0.0]];

/// A binary heap of indices by priority, ties as the TS's (plain moves, the same sift).
#[derive(Default)]
struct Heap {
    items: Vec<usize>,
    keys: Vec<f64>,
}

impl Heap {
    fn push(&mut self, item: usize, key: f64) {
        let (items, keys) = (&mut self.items, &mut self.keys);
        items.push(item);
        keys.push(key);
        let mut i = items.len() - 1;
        while i > 0 {
            let p = (i - 1) >> 1;
            if keys[p] <= key {
                break;
            }
            items[i] = items[p];
            keys[i] = keys[p];
            items[p] = item;
            keys[p] = key;
            i = p;
        }
    }

    fn pop(&mut self) -> usize {
        let (items, keys) = (&mut self.items, &mut self.keys);
        let top = items[0];
        let last_item = items.pop().unwrap_or(top);
        let last_key = keys.pop().unwrap_or(0.0);
        let n = items.len();
        if n > 0 {
            items[0] = last_item;
            keys[0] = last_key;
            let mut i = 0;
            loop {
                let l = i * 2 + 1;
                let r = l + 1;
                let mut m = i;
                if l < n && keys[l] < keys[m] {
                    m = l;
                }
                if r < n && keys[r] < keys[m] {
                    m = r;
                }
                if m == i {
                    break;
                }
                items[i] = items[m];
                keys[i] = keys[m];
                items[m] = last_item;
                keys[m] = last_key;
                i = m;
            }
        }
        top
    }
}

/// What a step from one cell to a neighbour costs more than its cells do.
pub type Rise<'a> = Option<&'a dyn Fn(usize, usize) -> f64>;

/// The cheapest way over a `gw` × `gd` grid (8 neighbours, cost per cell `cost`: infinite where blocked, and `rise`
/// more a step where given) from any of `starts` to a cell `goal` accepts, `h` guessing the rest: the cells, start
/// first. (TS default: `limit` 400000.)
#[allow(clippy::too_many_arguments)]
pub fn astar(
    gw: usize,
    gd: usize,
    cost: &dyn Fn(usize) -> f64,
    starts: &[usize],
    goal: &dyn Fn(usize) -> bool,
    h: &dyn Fn(usize) -> f64,
    limit: usize,
    rise: Rise,
) -> Option<Vec<usize>> {
    // (A Float32Array: each store rounds to f32, each read is the f32 as a double.)
    let mut g = vec![f32::INFINITY; gw * gd];
    let mut from = vec![-1i32; gw * gd];
    let mut open = Heap::default();
    for &s in starts {
        if g[s] == 0.0 {
            continue;
        }
        g[s] = 0.0;
        open.push(s, h(s));
    }
    let mut closed = vec![0u8; gw * gd];
    let (w, d) = (gw as i64, gd as i64);
    let mut steps = 0;
    while !open.items.is_empty() && steps < limit {
        steps += 1;
        let i = open.pop();
        if closed[i] != 0 {
            continue;
        }
        closed[i] = 1;
        if goal(i) {
            let mut path = vec![i];
            while from[path[path.len() - 1]] >= 0 {
                path.push(from[path[path.len() - 1]] as usize);
            }
            path.reverse();
            return Some(path);
        }
        let (x, z) = ((i % gw) as i64, (i / gw) as i64);
        let here = cost(i);
        for dz in -1i64..=1 {
            for dx in -1i64..=1 {
                if dx == 0 && dz == 0 {
                    continue;
                }
                let (nx, nz) = (x + dx, z + dz);
                if nx < 0 || nz < 0 || nx >= w || nz >= d {
                    continue;
                }
                let j = (nz * w + nx) as usize;
                if closed[j] != 0 {
                    continue;
                }
                let c = cost(j);
                if c == f64::INFINITY {
                    continue;
                }
                // (No cutting a blocked corner.)
                if dx != 0
                    && dz != 0
                    && (cost((z * w + nx) as usize) == f64::INFINITY
                        || cost((nz * w + x) as usize) == f64::INFINITY)
                {
                    continue;
                }
                let ng = g[i] as f64
                    + ((here + c) / 2.0) * (if dx != 0 && dz != 0 { SQRT_2 } else { 1.0 })
                    + rise.map_or(0.0, |r| r(i, j));
                if ng < g[j] as f64 {
                    g[j] = ng as f32;
                    from[j] = i as i32;
                    open.push(j, ng + h(j));
                }
            }
        }
    }
    None
}

/// The eight ways a cell steps to its neighbours, in turn round the compass.
const STEPS: [[i64; 2]; 8] = [
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
    [0, -1],
    [1, -1],
];
/// The step nearest heading `d`.
fn octant([x, z]: Pt) -> usize {
    (js::round(pmath::atan2(z, x) / (PI / 4.0)) as i64).rem_euclid(8) as usize
}
/// How nearly step `h` heads along `d` (a unit vector): the cosine between them.
pub fn along(h: usize, d: Pt) -> f64 {
    (STEPS[h][0] as f64 * d[0] + STEPS[h][1] as f64 * d[1])
        / pmath::hypot(STEPS[h][0] as f64, STEPS[h][1] as f64)
}
/// The turns `steer` tries from a state that came as `K`'s ways have it: straight on first.
const TURNS: [&[i64]; 5] = [&[0], &[0], &[0, -1], &[0, 1], &[0, 1, -1]];

/// A start for `steer`: a cell, the way it heads, and what starting there costs already.
#[derive(Clone, Copy, Debug)]
struct Start {
    cell: usize,
    h: usize,
    g: f64,
}

/// The cheapest way over a grid as a road runs (see the TS's `steer`): the cells, start first; which start; the
/// heading it ends on.
#[allow(clippy::too_many_arguments)]
fn steer(
    gw: usize,
    gd: usize,
    cost: &[f32],
    starts: &[Start],
    goal: &dyn Fn(usize, usize) -> f64,
    h: &dyn Fn(usize) -> f64,
    toward: Option<Pt>,
    limit: usize,
    rise: Rise,
) -> Option<(Vec<usize>, usize, usize)> {
    const K: usize = 5;
    let n = gw * gd * 8 * K;
    let mut g = vec![f32::INFINITY; n];
    let mut from = vec![-1i32; n];
    let mut closed = vec![0u8; n];
    let mut open = Heap::default();
    for s in starts {
        let k = (s.cell * 8 + s.h) * K + 4;
        if cost[s.cell] == f32::INFINITY || g[k] as f64 <= s.g {
            continue;
        }
        g[k] = s.g as f32;
        open.push(k, s.g + h(s.cell));
    }
    let (w, d) = (gw as i64, gd as i64);
    // (The best end yet, with what ending there costs.)
    let (mut done_k, mut done_g): (i64, f64) = (-1, f64::INFINITY);
    let mut steps = 0;
    while !open.items.is_empty() && steps < limit {
        steps += 1;
        let k = open.pop();
        if closed[k] != 0 {
            continue;
        }
        closed[k] = 1;
        if g[k] as f64 + h(k / K / 8) >= done_g {
            break;
        }
        let c = k % K;
        let hd = (k / K) % 8;
        let i = k / K / 8;
        let end = goal(i, hd);
        if end >= 0.0 && g[k] as f64 + end < done_g {
            (done_k, done_g) = (k as i64, g[k] as f64 + end);
        }
        let (x, z) = ((i % gw) as i64, (i / gw) as i64);
        for &turn in TURNS[c] {
            let nh = ((hd as i64 + turn + 8) % 8) as usize;
            if toward.is_some_and(|t| along(nh, t) < -0.8) {
                continue;
            }
            let [dx, dz] = STEPS[nh];
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0 || nz < 0 || nx >= w || nz >= d {
                continue;
            }
            let j = (nz * w + nx) as usize;
            if cost[j] == f32::INFINITY {
                continue;
            }
            // (No cutting a blocked corner.)
            if dx != 0
                && dz != 0
                && (cost[(z * w + nx) as usize] == f32::INFINITY
                    || cost[(nz * w + x) as usize] == f32::INFINITY)
            {
                continue;
            }
            let nk = (j * 8 + nh) * K
                + if turn != 0 {
                    usize::from(turn < 0)
                } else if c < 2 {
                    c + 2
                } else {
                    4
                };
            if closed[nk] != 0 {
                continue;
            }
            let ng = g[k] as f64
                + ((cost[i] as f64 + cost[j] as f64) / 2.0)
                    * (if dx != 0 && dz != 0 { SQRT_2 } else { 1.0 })
                + (if turn != 0 {
                    TURN_COST + if c < 4 { TIGHT_COST } else { 0.0 }
                } else {
                    0.0
                })
                + rise.map_or(0.0, |r| r(i, j));
            if ng < g[nk] as f64 {
                g[nk] = ng as f32;
                from[nk] = k as i32;
                open.push(nk, ng + h(j));
            }
        }
    }
    if done_k < 0 {
        return None;
    }
    let mut path = vec![done_k as usize];
    while from[path[path.len() - 1]] >= 0 {
        path.push(from[path[path.len() - 1]] as usize);
    }
    path.reverse();
    let first = path[0];
    let start = starts
        .iter()
        .position(|s| (s.cell * 8 + s.h) * K + 4 == first)
        .expect("a path starts at a start");
    Some((
        path.iter().map(|k| k / K / 8).collect(),
        start,
        (done_k as usize / K) % 8,
    ))
}

/// A polyline relaxed until it turns no sharper than `most` (radians) over any two spans of 20 m, its ends where they
/// were; None if it still turns too sharply. (TS default: `tries` 600.)
fn unkink(pts: &[Pt], most: f64, tries: usize) -> Option<Vec<Pt>> {
    let ls = lengths(pts);
    let l_total = ls[ls.len() - 1];
    let n = f64::max(2.0, (l_total / 2.0).ceil()) as usize;
    let mut line: Vec<Pt> = (0..=n)
        .map(|k| point_at(pts, (l_total * k as f64) / n as f64, &ls).p)
        .collect();
    // (Measured as it will be filed: to the centimetre.)
    let filed =
        |pts: &[Pt]| -> Vec<Pt> { pts.iter().map(|&[x, z]| [round2(x), round2(z)]).collect() };
    for k in 0..tries {
        if k % 20 == 0 {
            let f = filed(&line);
            if sharpest_turn(&f, 20.0).angle <= most {
                return Some(f);
            }
        }
        line = (0..line.len())
            .map(|i| {
                let p = line[i];
                if i == 0 || i == n {
                    p
                } else {
                    [
                        (p[0] * 2.0 + line[i - 1][0] + line[i + 1][0]) / 4.0,
                        (p[1] * 2.0 + line[i - 1][1] + line[i + 1][1]) / 4.0,
                    ]
                }
            })
            .collect();
    }
    let f = filed(&line);
    (sharpest_turn(&f, 20.0).angle <= most).then_some(f)
}

/// The most a polyline's heading (along it 10 m at a time) changes, one way, within `over` m of it (radians).
fn winding(pts: &[Pt], over: f64) -> f64 {
    let ls = lengths(pts);
    let l_total = ls[ls.len() - 1];
    let mut heads: Vec<f64> = Vec::new();
    let mut s = 0.0;
    while s + 10.0 <= l_total {
        let (a, b) = (point_at(pts, s, &ls).p, point_at(pts, s + 10.0, &ls).p);
        let mut h = pmath::atan2(b[1] - a[1], b[0] - a[0]);
        // (Unwrapped: each within half a turn of the last.)
        if let Some(&last) = heads.last() {
            h += js::round((last - h) / (2.0 * PI)) * 2.0 * PI;
        }
        heads.push(h);
        s += 10.0;
    }
    let mut most = 0.0_f64;
    for i in 0..heads.len() {
        let mut j = i + 1;
        while j < heads.len() && (j - i) as f64 <= over / 10.0 {
            most = most.max((heads[j] - heads[i]).abs());
            j += 1;
        }
    }
    most
}

/// How far from a motorway's carriageway or a ramp's middle a country road keeps where the generator gave no gates (m).
const MOTORWAY_OFF: f64 = 16.0;

/// The cells within `MOTORWAY_OFF` m of a motorway's carriageway or a ramp among `roads` (1), else 0.
fn motorway_cells(cells: &Cells, roads: &[RoadPlan]) -> Vec<u8> {
    let mut out = vec![0u8; cells.gw * cells.gd];
    for r in roads.iter().filter(|r| is_separated(r.kind)) {
        for p in evenly(&r.points, 4.0) {
            cells.mark(&mut out, p, MOTORWAY_OFF, None);
        }
    }
    out
}

/// Whether `p` is clear of every area's box by more than `by` m.
pub fn clear_of_boxes(areas: &[Rect], p: Pt, by: f64) -> bool {
    areas.iter().all(|a| {
        p[0] < a.x - by || p[1] < a.z - by || p[0] > a.x + a.w + by || p[1] > a.z + a.d + by
    })
}

/// A road end that led out of an area's box: where, which way out, and whether a country road goes on from it yet.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Port {
    pub road: usize,
    pub end: u8,
    /// Its area's index (-1: none, a bridge's far end).
    pub area: i64,
    pub p: Pt,
    pub dir: Pt,
    pub used: bool,
}

impl Port {
    /// The port as a way to leave by (`{ p, dir, port }`).
    pub fn way(&self) -> Way {
        Way {
            p: self.p,
            dir: self.dir,
            reach: None,
            port: Some(self.clone()),
        }
    }
}

/// Where a country road leaves an area or comes into it: from `p` heading `dir`, straight on for `reach` m before it
/// may turn; the port it goes on from (or off the country road from), if any.
#[derive(Clone, Debug, PartialEq, serde::Deserialize)]
pub struct Way {
    pub p: Pt,
    pub dir: Pt,
    #[serde(default)]
    pub reach: Option<f64>,
    #[serde(default)]
    pub port: Option<Port>,
}

impl Way {
    pub fn at(p: Pt, dir: Pt) -> Way {
        Way {
            p,
            dir,
            reach: None,
            port: None,
        }
    }
}

/// A way found over the grid: its cells, which of the ways it was asked from it leaves by, the heading it ends on,
/// and whether it was steered (else found by A*).
#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub cells: Vec<usize>,
    pub from: usize,
    pub h: Option<usize>,
    pub steered: bool,
}

/// A stretch of a country road's course: its ends, its cells, and whether it is the course's first or last.
#[derive(Clone, Debug, PartialEq)]
pub struct Piece {
    pub a: Way,
    pub cells: Vec<usize>,
    pub b: Option<Way>,
    pub first: bool,
    pub last: bool,
}

/// What a cell the route might end on costs to end there (-1: it may not), heading `h`, more loosely if `loose`.
pub type Goal<'a> = &'a dyn Fn(usize, Option<usize>, bool) -> f64;
/// What a cell costs a country road (infinite: it may not go there).
pub type CostFn<'a> = Box<dyn Fn(usize) -> f64 + 'a>;
/// `cost` and `relaxed`.
pub type Costs<'a> = [CostFn<'a>; 2];

/// The country road on from a port, as it would be laid (`CountryRouter::onward`).
#[derive(Clone, Debug, PartialEq)]
pub struct Made {
    pub road: RoadPlan,
    pub to: Option<Port>,
    pub bad: f64,
    pub cells: Vec<usize>,
    pub b: Option<Way>,
    pub side: i64,
}

/// `Made`, and the way it leaves by.
#[derive(Clone, Debug, PartialEq)]
pub struct Onward {
    pub made: Made,
    pub from: Way,
}

/// The roads a course is laid as, and whether they leave its first end and come to its last.
#[derive(Clone, Debug, PartialEq)]
pub struct Laid {
    pub laid: Vec<RoadPlan>,
    pub first: bool,
    pub last: bool,
}

/// What of a `WorldSpec` the router reads.
#[derive(Clone, Copy, Debug, Default)]
pub struct RouterSpec {
    pub classic: bool,
    pub climb: Option<f64>,
}

/// `{ points, width: COUNTRY_WIDTH, ends, kind: 'country', name }`.
fn country(points: Vec<Pt>, ends: [RoadEnd; 2], name: &str) -> RoadPlan {
    RoadPlan {
        points,
        width: COUNTRY_WIDTH,
        ends,
        name: Some(name.to_string()),
        lots: None,
        island: None,
        kind: Some(RoadKind::Country),
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    }
}

fn len_of(pts: &[Pt]) -> f64 {
    let ls = lengths(pts);
    ls[ls.len() - 1]
}

/// A way's way in, from its `out_cell`: heading back into it, give or take a twelfth of a turn (`loose`: three
/// sixteenths). (The TS's `CountryRouter.into`.)
pub fn way_in(q: &Way) -> impl Fn(Option<usize>, bool) -> bool + use<> {
    let back = [-q.dir[0], -q.dir[1]];
    move |h, loose| h.is_none_or(|h| along(h, back) > if loose { 0.38 } else { 0.85 })
}

/// The country roads' router over `cells`, keeping out of `areas`' boxes but by their ways in and out.
pub struct CountryRouter<'a> {
    pub cells: &'a Cells,
    pub areas: Vec<Rect>,
    /// Per cell, the area (its index + 1) whose box (and 6 m round it) covers it; 0 none.
    pub area_block: Vec<u8>,
    /// The cells along the world's edge (two deep).
    pub rim: Vec<u8>,
    /// The cells that are water or touch it.
    pub wet_near: Vec<u8>,
    /// The cells a country road may not go through.
    pub blocked: Vec<u8>,
    /// The ports left without a way on because every way on was too steep.
    pub steep_on: Vec<Port>,
    climb: f64,
    pub spec: RouterSpec,
}

impl<'a> CountryRouter<'a> {
    /// A router over `cells`, keeping out of `areas`' boxes, as `spec`'s world has it, off the motorway but at its
    /// gates (`blocked`; none: every cell within `MOTORWAY_OFF` m of a motorway or ramp among `roads`).
    pub fn new(
        cells: &'a Cells,
        areas: &[Rect],
        roads: &[RoadPlan],
        spec: RouterSpec,
        blocked: Option<Vec<u8>>,
    ) -> Self {
        let (gw, gd) = (cells.gw, cells.gd);
        let mut area_block = vec![0u8; gw * gd];
        for (a, r) in areas.iter().enumerate() {
            let mut z = ((r.z - 6.0) / CELL).floor();
            while z <= ((r.z + r.d + 6.0) / CELL).floor() {
                let mut x = ((r.x - 6.0) / CELL).floor();
                while x <= ((r.x + r.w + 6.0) / CELL).floor() {
                    if x >= 0.0 && z >= 0.0 && x < gw as f64 && z < gd as f64 {
                        // (A Uint8Array: the index wraps past 255.)
                        area_block[z as usize * gw + x as usize] = (a + 1) as u8;
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
        let mut rim = vec![0u8; gw * gd];
        for (i, r) in rim.iter_mut().enumerate() {
            if i % gw < 2 || i % gw >= gw - 2 || i < gw * 2 || i >= gw * (gd - 2) {
                *r = 1;
            }
        }
        let mut wet_near = vec![0u8; gw * gd];
        let (n, g) = ((gw * gd) as i64, gw as i64);
        for i in 0..n {
            if cells.water[i as usize] != 0 {
                for d in [0, -1, 1, -g, g, -g - 1, -g + 1, g - 1, g + 1] {
                    if i + d >= 0 && i + d < n {
                        wet_near[(i + d) as usize] = 1;
                    }
                }
            }
        }
        let blocked = blocked.unwrap_or_else(|| motorway_cells(cells, roads));
        CountryRouter {
            cells,
            areas: areas.to_vec(),
            area_block,
            rim,
            wet_near,
            blocked,
            steep_on: Vec::new(),
            climb: spec.climb.unwrap_or(0.0),
            spec,
        }
    }

    /// What a step from cell `a` to `b` costs more (a place's land: climbing steeper than `ROUTE_GRADE`).
    fn rise_of(&self, a: usize, b: usize) -> f64 {
        let (cells, gw) = (self.cells, self.cells.gw);
        let g = (cells.height[b] as f64 - cells.height[a] as f64).abs()
            / if a % gw != b % gw && a / gw != b / gw {
                CELL * SQRT_2
            } else {
                CELL
            };
        if g > ROUTE_GRADE {
            (g - ROUTE_GRADE) * ROUTE_STEEP
        } else {
            0.0
        }
    }

    /// What a cell costs a country road (infinite where it may not go: on or by the water, in an area but within 26 m
    /// of `ends`, its ways in and out).
    pub fn cost(&self, ends: &[Pt]) -> impl Fn(usize) -> f64 + '_ {
        let ends = ends.to_vec();
        move |i| {
            let land = self.cells;
            if self.wet_near[i] != 0 || self.blocked[i] != 0 {
                return f64::INFINITY;
            }
            if self.area_block[i] != 0 {
                let c = land.centre(i);
                if !ends.iter().any(|&e| dist(c, e) < 26.0) {
                    return f64::INFINITY;
                }
            }
            1.0 + land.slope(i) * 40.0
                + land.woods[i] as f64 * 0.3
                + (if self.rim[i] != 0 { 12.0 } else { 0.0 })
                + (if self.climb != 0.0 {
                    land.height[i] as f64 * self.climb
                } else {
                    0.0
                })
        }
    }

    /// As `cost`, but along the water's edge too (not over it), and less put off by the slope.
    pub fn relaxed(&self, ends: &[Pt]) -> impl Fn(usize) -> f64 + '_ {
        let strict = self.cost(ends);
        move |i| {
            let land = self.cells;
            if land.water[i] != 0 || self.blocked[i] != 0 {
                f64::INFINITY
            } else if self.wet_near[i] != 0 {
                30.0 + land.slope(i) * 15.0
            } else {
                strict(i).min(1.0 + land.slope(i) * 15.0 + land.woods[i] as f64 * 0.3)
            }
        }
    }

    /// `cost` and `relaxed` for a road whose ways in and out are `ends`.
    pub fn costs(&self, ends: &[Pt]) -> Costs<'_> {
        [Box::new(self.cost(ends)), Box::new(self.relaxed(ends))]
    }

    /// The way a country road goes from any of `from` to a cell `goal` accepts (see the TS's `route`). (TS default:
    /// `costs` `costs(&[])`.)
    pub fn route(
        &self,
        from: &[Way],
        goal: Goal,
        h: &dyn Fn(usize) -> f64,
        toward: Option<Pt>,
        costs: &Costs,
    ) -> Option<Route> {
        let (gw, gd) = (self.cells.gw, self.cells.gd);
        let [cost, fallback] = costs;
        let starts: Vec<Start> = from
            .iter()
            .map(|w| Start {
                cell: self.out_cell(w),
                h: octant(w.dir),
                g: self.way_cost(w),
            })
            .collect();
        let grid: Vec<f32> = (0..gw * gd)
            .map(|i| {
                let c = cost(i);
                (if c < f64::INFINITY {
                    c
                } else {
                    fallback(i) + DETOUR
                }) as f32
            })
            .collect();
        let rise_fn = |a: usize, b: usize| self.rise_of(a, b);
        let rise: Rise = if self.spec.classic {
            None
        } else {
            Some(&rise_fn)
        };
        // (Coming in loosely costs it more.)
        let either = |i: usize, hd: usize| {
            let e = goal(i, Some(hd), false);
            if e >= 0.0 {
                return e;
            }
            let l = goal(i, Some(hd), true);
            if l >= 0.0 { l + LOOSE_COST } else { -1.0 }
        };
        let plain = |i: usize, hd: usize| goal(i, Some(hd), false);
        let found = toward
            .and_then(|t| steer(gw, gd, &grid, &starts, &either, h, Some(t), 400000, rise))
            .or_else(|| steer(gw, gd, &grid, &starts, &plain, h, None, LOOSE_LIMIT, rise));
        if let Some((cells, start, hd)) = found {
            return Some(Route {
                cells,
                from: start,
                h: Some(hd),
                steered: true,
            });
        }
        for c in [cost, fallback] {
            if let Some(cells) = astar(
                gw,
                gd,
                c.as_ref(),
                &[starts[0].cell],
                &|i| goal(i, None, false) >= 0.0,
                h,
                400000,
                rise,
            ) {
                return Some(Route {
                    cells,
                    from: 0,
                    h: None,
                    steered: false,
                });
            }
        }
        None
    }

    /// Leaving by a port taken already: from the port itself (`RETAKE_COST`), or off the road on from it (`VIA_COST`).
    pub fn taken_cost(&self, w: &Way) -> f64 {
        match &w.port {
            Some(port) if port.used => {
                if w.p == port.p {
                    RETAKE_COST
                } else {
                    VIA_COST
                }
            }
            _ => 0.0,
        }
    }

    /// What leaving by a way costs `steer` (in cells) before it is out over the land.
    pub fn way_cost(&self, w: &Way) -> f64 {
        (w.reach.unwrap_or(CELL)
            + (if w.reach.is_some_and(|r| r != 0.0) {
                SIDE_COST
            } else {
                0.0
            })
            + self.taken_cost(w))
            / CELL
    }

    /// The cell a country road's way over the land starts from, leaving by `w`.
    pub fn out_cell(&self, w: &Way) -> usize {
        let r = w.reach.unwrap_or(CELL);
        self.cells
            .cell(w.p[0] + w.dir[0] * r, w.p[1] + w.dir[1] * r)
    }

    /// A country road from `a` along `cells` to `b` (else a dead end): smoothed into a curve, leaving and arriving
    /// straight.
    pub fn road(
        &self,
        a: &Way,
        cells: &[usize],
        b: Option<&Way>,
        ends: [RoadEnd; 2],
        name: &str,
    ) -> RoadPlan {
        let land = self.cells;
        let all = simplify(
            &cells.iter().map(|&i| land.centre(i)).collect::<Vec<_>>(),
            5.0,
        );
        // (`.slice(1, b ? -1 : undefined)`.)
        let mid: &[Pt] = if b.is_some() {
            all.get(1..all.len().saturating_sub(1)).unwrap_or(&[])
        } else {
            all.get(1..).unwrap_or(&[])
        };
        let lead = |q: &Way, k: f64| -> Pt { [q.p[0] + q.dir[0] * k, q.p[1] + q.dir[1] * k] };
        let len = |q: &Way, k: f64| k.max(q.reach.unwrap_or(0.0));
        let before = |q: &Way, p: Pt, near: f64| {
            dist(p, q.p) > near
                && (dist(p, q.p) > 48.0
                    || q.dir[0] * (p[0] - q.p[0]) + q.dir[1] * (p[1] - q.p[1]) > dist(p, q.p) * 0.5)
        };
        // (No lead out over the water.)
        let leads = |q: &Way, k: f64| -> Option<Pt> {
            let l = lead(q, len(q, k));
            (!land.wet(l[0], l[1], 4.0)).then_some(l)
        };
        let make = |k: f64| -> Vec<Pt> {
            let mut ctrl = vec![a.p];
            ctrl.extend(leads(a, k));
            ctrl.extend(mid.iter().copied().filter(|&p| {
                before(a, p, len(a, k) + 8.0) && b.is_none_or(|b| before(b, p, len(b, k) + 8.0))
            }));
            if let Some(b) = b {
                ctrl.extend(leads(b, k));
                ctrl.push(b.p);
            }
            curve(&evenly(&ctrl, CTRL_APART), 1.0, false)
        };
        let wet = |pts: &[Pt]| pts.iter().any(|&[x, z]| land.wet(x, z, 2.0));
        let mut points = make(14.0);
        for k in [7.0, 3.0] {
            if wet(&points) {
                points = make(k);
            }
        }
        for k in LONG_LEADS {
            if sharpest_turn(&points, 20.0).angle <= COUNTRY_TURN - TURN_SPARE {
                break;
            }
            let longer = make(k);
            if !wet(&longer)
                && sharpest_turn(&longer, 20.0).angle < sharpest_turn(&points, 20.0).angle
            {
                points = longer;
            }
        }
        country(points, ends, name)
    }

    /// A country road from `a` along `cells` out of the world over edge `side` (`FACING`), 40 m on past its last cell.
    pub fn to_edge(&self, a: &Way, cells: &[usize], side: usize, name: &str) -> RoadPlan {
        let last = self.cells.centre(cells[cells.len() - 1]);
        let mut road = self.road(a, cells, None, [RoadEnd::Join, RoadEnd::Out], name);
        let mut ctrl = simplify(&road.points, 0.3);
        ctrl.push([
            last[0] + FACING[side][0] * 40.0,
            last[1] + FACING[side][1] * 40.0,
        ]);
        road.points = curve(&evenly(&ctrl, CTRL_APART), 1.0, false);
        road
    }

    /// A country road's course from `a` along `cells` to `b` (None: on out of the world), in pieces where it runs
    /// along a road laid already (see the TS's `shared`).
    pub fn shared(
        &self,
        roads: &[RoadPlan],
        a: &Way,
        cells: &[usize],
        b: Option<&Way>,
    ) -> Vec<Piece> {
        let land = self.cells;
        let (big_w, big_d, gw, gd) = (land.w, land.d, land.gw as i64, land.gd as i64);
        let at_port =
            |w: &Way| -> Option<usize> { w.port.as_ref().filter(|p| w.p == p.p).map(|p| p.road) };
        let own = [at_port(a), b.and_then(at_port)];
        let mut by: HashMap<usize, Vec<usize>> = HashMap::new();
        for (i, r) in roads.iter().enumerate() {
            if r.kind == Some(RoadKind::Trail) || is_separated(r.kind) || own.contains(&Some(i)) {
                continue;
            }
            // (Each cell it passes over once; off the world, none.)
            let mut under: HashSet<i64> = HashSet::new();
            for &[x, z] in &r.points {
                if !(x < 0.0 || z < 0.0 || x >= big_w || z >= big_d) {
                    under.insert((z / CELL).floor() as i64 * gw + (x / CELL).floor() as i64);
                }
            }
            for u in under {
                let (cx, cz) = (u % gw, u / gw);
                for dz in -SHARED_REACH..=SHARED_REACH {
                    for dx in -SHARED_REACH..=SHARED_REACH {
                        if cx + dx < 0 || cz + dz < 0 || cx + dx >= gw || cz + dz >= gd {
                            continue;
                        }
                        let list = by.entry(((cz + dz) * gw + cx + dx) as usize).or_default();
                        // (The roads come in order: the last is the only one it could be already.)
                        if list.last() != Some(&i) {
                            list.push(i);
                        }
                    }
                }
            }
        }
        let n = cells.len();
        let centre = |i: usize| land.centre(cells[i]);
        // Per cell, those it runs along there (within `SHARED_ANGLE` of their way: not crossing them).
        let on: Vec<Vec<usize>> = (0..n)
            .map(|i| {
                let (p, q) = (centre(i.saturating_sub(1)), centre((n - 1).min(i + 1)));
                let l = dist(p, q);
                let l = if l == 0.0 { 1.0 } else { l };
                let c0 = centre(i);
                by.get(&cells[i]).map_or_else(Vec::new, |list| {
                    list.iter()
                        .copied()
                        .filter(|&road| {
                            let pts = &roads[road].points;
                            let t =
                                point_at(pts, nearest(pts, c0[0], c0[1], None).s, &lengths(pts)).t;
                            (((q[0] - p[0]) * t[0] + (q[1] - p[1]) * t[1]) / l).abs()
                                >= pmath::cos(SHARED_ANGLE)
                        })
                        .collect()
                })
            })
            .collect();
        struct Run {
            from: usize,
            to: usize,
            roads: Vec<usize>,
        }
        let mut runs: Vec<Run> = Vec::new();
        let mut i = 0;
        while i < n {
            if on[i].is_empty() {
                i += 1;
                continue;
            }
            let mut j = i;
            let mut k = i + 1;
            while k < n && k <= j + SHARED_GAP + 1 {
                if !on[k].is_empty() {
                    j = k;
                }
                k += 1;
            }
            if j - i + 1 >= SHARED_RUN {
                // (A Set of them in the order first met.)
                let mut set: Vec<usize> = Vec::new();
                for x in on[i..=j].iter().flatten() {
                    if !set.contains(x) {
                        set.push(*x);
                    }
                }
                runs.push(Run {
                    from: i,
                    to: j,
                    roads: set,
                });
            }
            i = j + 1;
        }
        let whole = || {
            vec![Piece {
                a: a.clone(),
                cells: cells.to_vec(),
                b: b.cloned(),
                first: true,
                last: true,
            }]
        };
        if runs.is_empty() {
            return whole();
        }
        // A T on the nearest of `list` to `c`, facing `side` (a point; else it).
        let tee = |list: &[usize], c: Pt, side: Option<Pt>| -> Way {
            let mut best: Option<(usize, Nearest)> = None;
            for &r in list {
                let at = nearest(&roads[r].points, c[0], c[1], None);
                if best.is_none_or(|(_, b)| at.dist < b.dist) {
                    best = Some((r, at));
                }
            }
            let (road, at) = best.expect("a T on a road");
            let pts = &roads[road].points;
            let pa = point_at(pts, at.s, &lengths(pts));
            let nrm = left_of(pa.t);
            let k = match side {
                Some(s) if nrm[0] * (s[0] - pa.p[0]) + nrm[1] * (s[1] - pa.p[1]) >= 0.0 => 1.0,
                Some(_) => -1.0,
                None => at.side as f64,
            };
            Way::at(pa.p, [nrm[0] * k, nrm[1] * k])
        };
        let ahead = |from: usize, to: usize| centre(to.min(from + SHARED_RUN));
        let behind =
            |from: usize, to: i64| centre((from as i64).max(to - SHARED_RUN as i64) as usize);
        // Where the course's end `w` lies by a road it runs along in `run`, near enough along it: a T on it by `w`.
        let shortcut = |w: Option<&Way>, run: &Run, into: bool| -> Option<Way> {
            let w = w?;
            let fits: Vec<usize> = run
                .roads
                .iter()
                .copied()
                .filter(|&r| {
                    let pts = &roads[r].points;
                    let ls = lengths(pts);
                    let m = nearest(pts, w.p[0], w.p[1], Some(&ls));
                    if m.dist > SHARED_REACH as f64 * CELL {
                        return false;
                    }
                    let mut at = if into { run.from } else { run.to };
                    while !on[at].contains(&r) {
                        if into {
                            at += 1;
                        } else {
                            at -= 1;
                        }
                    }
                    let mut way = dist(w.p, centre(if into { 0 } else { n - 1 }));
                    let (i0, i1) = if into { (0, at) } else { (at, n - 1) };
                    for i in i0..i1 {
                        way += dist(centre(i), centre(i + 1));
                    }
                    let c = centre(at);
                    (m.s - nearest(pts, c[0], c[1], Some(&ls)).s).abs() <= way + CELL
                })
                .collect();
            (!fits.is_empty()).then(|| tee(&fits, w.p, None))
        };
        // (From a port alongside one only if the port is near it.)
        if runs[0].from == 0 && at_port(a).is_some() && shortcut(Some(a), &runs[0], true).is_none()
        {
            runs.remove(0);
        }
        if runs.is_empty() {
            return whole();
        }
        let end = &runs[runs.len() - 1];
        let (onto, off) = (shortcut(Some(a), &runs[0], true), shortcut(b, end, false));
        let piece =
            |from: usize, to: usize, pa: Way, pb: Option<Way>, first: bool, last: bool| Piece {
                a: pa,
                cells: cells[from..=to].to_vec(),
                b: pb,
                first,
                last,
            };
        let mut out: Vec<Piece> = Vec::new();
        let place = !self.spec.classic;
        // (Where `list` comes nearest end `w`, a T to go straight to `w` from; None if on the street `w` is on.)
        let nearest_t = |list: &[usize], w: &Way| -> Option<Way> {
            let at = tee(list, w.p, Some(w.p));
            let street = at_port(w).or_else(|| {
                roads.iter().enumerate().position(|(i, r)| {
                    !list.contains(&i)
                        && r.kind != Some(RoadKind::Trail)
                        && nearest(&r.points, w.p[0], w.p[1], None).dist < 1.0
                })
            });
            match street {
                Some(st)
                    if nearest(&roads[st].points, at.p[0], at.p[1], None).dist
                        <= roads[st].width / 2.0 + 1.0 =>
                {
                    None
                }
                _ => Some(at),
            }
        };
        if let Some(onto) = onto {
            out.push(Piece {
                a: a.clone(),
                cells: vec![],
                b: Some(onto),
                first: true,
                last: false,
            });
        } else if place && runs[0].from == 0 {
            if let Some(at) = nearest_t(&runs[0].roads, a) {
                out.push(Piece {
                    a: a.clone(),
                    cells: vec![],
                    b: Some(at),
                    first: true,
                    last: false,
                });
            }
        } else if runs[0].from >= 1 {
            let f = runs[0].from;
            let t = tee(&runs[0].roads, centre(f - 1), Some(behind(0, f as i64 - 1)));
            out.push(piece(0, f - 1, a.clone(), Some(t), true, false));
        }
        for k in 0..runs.len() - 1 {
            let (r, nx) = (&runs[k], &runs[k + 1]);
            // (Not off a road and back onto it: it goes on along it.)
            if r.roads.iter().any(|x| nx.roads.contains(x)) {
                continue;
            }
            if nx.from > r.to + 1 {
                let pa = tee(
                    &r.roads,
                    centre(r.to + 1),
                    Some(ahead(r.to + 1, nx.from - 1)),
                );
                let pb = tee(
                    &nx.roads,
                    centre(nx.from - 1),
                    Some(behind(r.to + 1, nx.from as i64 - 1)),
                );
                out.push(piece(r.to + 1, nx.from - 1, pa, Some(pb), false, false));
            }
        }
        if let Some(off) = off {
            out.push(Piece {
                a: off,
                cells: vec![],
                b: b.cloned(),
                first: false,
                last: true,
            });
        } else if let (true, true, Some(bw)) = (place, end.to == n - 1, b) {
            if let Some(at) = nearest_t(&end.roads, bw) {
                out.push(Piece {
                    a: at,
                    cells: vec![],
                    b: b.cloned(),
                    first: false,
                    last: true,
                });
            }
        } else if end.to < n - 1 {
            let pa = tee(
                &end.roads,
                centre(end.to + 1),
                Some(ahead(end.to + 1, n - 1)),
            );
            out.push(piece(end.to + 1, n - 1, pa, b.cloned(), false, true));
        }
        out
    }

    /// A piece of a country road (`shared`): straight onto the road beside it if it has no cells, out of the world
    /// over edge `side` if it is the last and goes out. (TS default: `side` -1.)
    pub fn piece(&self, part: &Piece, side: i64) -> RoadPlan {
        if part.cells.is_empty() {
            let b = part.b.as_ref().expect("a piece with no cells has an end");
            country(
                curve(&evenly(&[part.a.p, b.p], CTRL_APART), 1.0, false),
                [RoadEnd::Join, RoadEnd::Join],
                "",
            )
        } else if part.last && side >= 0 {
            self.to_edge(&part.a, &part.cells, side as usize, "")
        } else {
            self.road(
                &part.a,
                &part.cells,
                part.b.as_ref(),
                [RoadEnd::Join, RoadEnd::Join],
                "",
            )
        }
    }

    /// Whether `roads` and `extra` (not trails, not the motorway), joined as the simulation joins them, join `p` to `q`.
    pub fn joins(&self, roads: &[RoadPlan], extra: &[RoadPlan], p: Pt, q: Pt) -> bool {
        let all: Vec<RoadPlan> = roads
            .iter()
            .chain(extra)
            .filter(|r| r.kind != Some(RoadKind::Trail) && !is_separated(r.kind))
            .cloned()
            .collect();
        let index = RoadIndex::new(&all);
        let mut parent: Vec<usize> = (0..all.len()).collect();
        fn find(parent: &mut [usize], i: usize) -> usize {
            if parent[i] == i {
                return i;
            }
            let r = find(parent, parent[i]);
            parent[i] = r;
            r
        }
        for (i, r) in all.iter().enumerate() {
            for [x, z] in [r.points[0], r.points[r.points.len() - 1]] {
                for (j, hit) in index.around(x, z, 12.0) {
                    if j != i && hit.dist <= r.width.max(all[j].width) / 2.0 + 1.0 {
                        let fi = find(&mut parent, i);
                        let fj = find(&mut parent, j);
                        parent[fi] = fj;
                    }
                }
            }
        }
        let mut at = |[x, z]: Pt| -> Vec<usize> {
            index
                .around(x, z, 1.0)
                .into_iter()
                .map(|(j, _)| find(&mut parent, j))
                .collect()
        };
        let from = at(p);
        at(q).iter().any(|r| from.contains(r))
    }

    /// A country road (`whole`, laid from `a` along `cells` to `b`, or out of the world over edge `side`) as it goes
    /// down: in pieces where it runs along a road laid already, if they still join its ends and none is worse; else
    /// whole (not yet `settle`d). (TS default: `side` -1.)
    pub fn course(
        &self,
        roads: &[RoadPlan],
        whole: RoadPlan,
        a: &Way,
        cells: Option<&[usize]>,
        b: Option<&Way>,
        side: i64,
    ) -> Laid {
        let parts = cells.map(|c| self.shared(roads, a, c, b));
        let Some(parts) = parts.filter(|p| !(p.len() == 1 && p[0].first && p[0].last)) else {
            return Laid {
                laid: vec![whole],
                first: true,
                last: true,
            };
        };
        // (Not a stub where a port touches the road beside it already.)
        let laid: Vec<RoadPlan> = parts
            .iter()
            .map(|part| self.settle(self.piece(part, side)))
            .filter(|r| len_of(&r.points) > COUNTRY_WIDTH / 2.0 + 1.0)
            .collect();
        let worst = laid.iter().map(|r| self.fault(r)).fold(0, i32::max);
        let settled = self.settle(whole.clone());
        let own = self.fault(&settled);
        let beside =
            worst == 1 && own == 0 && !self.spec.classic && self.alongside(roads, &settled);
        if worst > own + i32::from(beside)
            || !self.joins(
                roads,
                &laid,
                whole.points[0],
                whole.points[whole.points.len() - 1],
            )
        {
            return Laid {
                laid: vec![whole],
                first: true,
                last: true,
            };
        }
        Laid {
            laid,
            first: parts.first().is_some_and(|p| p.first),
            last: parts.last().is_some_and(|p| p.last),
        }
    }

    /// Whether `road` would run alongside `roads` (not trails) a few metres off for more than `ALONGSIDE` m.
    pub fn alongside(&self, roads: &[RoadPlan], road: &RoadPlan) -> bool {
        beside_any(road, roads, 0.1) > ALONGSIDE
    }

    /// Where a country road leaves port `q` towards `toward`: the port itself; one another country road leaves
    /// already, off that road 30 m out from it, square to it.
    pub fn via(&self, roads: &[RoadPlan], q: &Port, toward: Pt) -> Way {
        let own = q.way();
        if !q.used {
            return own;
        }
        // (Not its own road: a bridge's far end is a port.)
        let found = roads.iter().enumerate().find(|(i, o)| {
            *i != q.road
                && o.kind == Some(RoadKind::Country)
                && [o.points[0], o.points[o.points.len() - 1]]
                    .iter()
                    .any(|&e| dist(e, q.p) < 1.0)
        });
        let Some((_, r)) = found else {
            return own;
        };
        let ls = lengths(&r.points);
        let l_total = ls[ls.len() - 1];
        if l_total < 70.0 {
            return own;
        }
        let s = if dist(r.points[0], q.p) < 1.0 {
            30.0
        } else {
            l_total - 30.0
        };
        let pa = point_at(&r.points, s, &ls);
        let nrm = left_of(pa.t);
        let k = if nrm[0] * (toward[0] - pa.p[0]) + nrm[1] * (toward[1] - pa.p[1]) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        Way {
            p: pa.p,
            dir: [nrm[0] * k, nrm[1] * k],
            reach: None,
            port: Some(q.clone()),
        }
    }

    /// What is wrong with a country road's course, worst first: 3 over the water, 2 sharper than `COUNTRY_TURN`, 1
    /// winding round (a loop), else 0.
    pub fn fault(&self, road: &RoadPlan) -> i32 {
        let land = self.cells;
        if road.points.iter().any(|&[x, z]| land.wet(x, z, 1.0)) {
            3
        } else if sharpest_turn(&road.points, 20.0).angle > COUNTRY_TURN - TURN_SPARE {
            2
        } else if winding(&road.points, WINDING_OVER) > WINDING {
            1
        } else {
            0
        }
    }

    /// A country road that turns too sharply (`fault` 2) relaxed till it doesn't, if that keeps it off the water.
    pub fn settle(&self, road: RoadPlan) -> RoadPlan {
        if self.fault(&road) != 2 {
            return road;
        }
        let land = self.cells;
        match unkink(&road.points, COUNTRY_TURN - TURN_SPARE, 600) {
            Some(points) if !points.iter().any(|&[x, z]| land.wet(x, z, 1.0)) => {
                RoadPlan { points, ..road }
            }
            _ => road,
        }
    }

    /// Whether a place's country road along `pts` would have to stand off its land by more than `STEEP_OFF` m to keep
    /// within `COUNTRY_GRADE`. Never in a classic world.
    pub fn too_steep(&self, pts: &[Pt]) -> bool {
        if self.spec.classic || pts.len() < 2 {
            return false;
        }
        let land = self.cells;
        let line = evenly(pts, CELL / 2.0);
        let ls = lengths(&line);
        let mut up: Vec<f64> = line.iter().map(|&[x, z]| land.at(x, z)).collect();
        let mut down = up.clone();
        let n = line.len() as i64;
        for (a, b) in [(1i64, 0i64), (-1, n - 1)] {
            let mut i = b + a;
            while i >= 0 && i < n {
                let (iu, pu) = (i as usize, (i - a) as usize);
                let g = COUNTRY_GRADE * (ls[iu] - ls[pu]).abs();
                up[iu] = up[iu].min(up[pu] + g);
                down[iu] = down[iu].max(down[pu] - g);
                i += a;
            }
        }
        up.iter().zip(&down).any(|(u, d)| (d - u) / 2.0 > STEEP_OFF)
    }

    /// Which edge of the world cell `i` is on (`FACING`), -1 none.
    pub fn edge_of(&self, i: usize) -> i64 {
        let (gw, gd) = (self.cells.gw, self.cells.gd);
        [
            i / gw == 0,
            i % gw == gw - 1,
            i / gw == gd - 1,
            i.is_multiple_of(gw),
        ]
        .iter()
        .position(|&b| b)
        .map_or(-1, |p| p as i64)
    }

    /// The country road on from port `q` (see the TS's `onward`); None if there is none, or if every way on was too
    /// steep (the port is then in `steep_on`).
    pub fn onward(&mut self, roads: &[RoadPlan], q: &Port, others: &[Port]) -> Option<Onward> {
        let made = self.onward_made(roads, q, others);
        if made.as_ref().is_some_and(|m| m.bad >= STEEP_FAULT) {
            self.steep_on.push(q.clone());
            return None;
        }
        made.map(|made| Onward {
            made,
            from: q.way(),
        })
    }

    fn onward_made(&self, roads: &[RoadPlan], q: &Port, others: &[Port]) -> Option<Made> {
        let land = self.cells;
        let (gw, gd) = (land.gw as i64, land.gd as i64);
        // Country roads' cells out in the country, and which way the road runs there.
        let mut country: HashMap<usize, (usize, Pt)> = HashMap::new();
        for (i, r) in roads.iter().enumerate() {
            if r.kind == Some(RoadKind::Country) && i != q.road {
                for (j, &p) in r.points.iter().enumerate() {
                    if clear_of_boxes(&self.areas, p, 30.0) {
                        country.insert(land.cell(p[0], p[1]), (i, tangent(&r.points, j, 1)));
                    }
                }
            }
        }
        let mut port_at: HashMap<usize, &Port> = HashMap::new();
        for x in others {
            port_at.insert(
                land.cell(x.p[0] + x.dir[0] * CELL, x.p[1] + x.dir[1] * CELL),
                x,
            );
        }
        let meets = |i: usize, h: Option<usize>| -> bool {
            if let Some(on) = country.get(&i) {
                return h.is_none_or(|h| along(h, on.1).abs() < 0.75);
            }
            if let Some(port) = port_at.get(&i) {
                return way_in(&port.way())(h, false);
            }
            let side = self.edge_of(i);
            side >= 0 && h.is_none_or(|h| along(h, FACING[side as usize]) > 0.9)
        };
        let in_front = |p: Pt| {
            q.dir[0] * (p[0] - q.p[0]) + q.dir[1] * (p[1] - q.p[1])
                >= dist(p, q.p) * pmath::cos(AHEAD)
        };
        let banned = RefCell::new(HashSet::<usize>::new());
        let goal = |i: usize, h: Option<usize>, _loose: bool| -> f64 {
            if banned.borrow().contains(&i) || !meets(i, h) {
                -1.0
            } else if in_front(land.centre(i)) {
                0.0
            } else {
                ASIDE
            }
        };
        // (Into the other areas only by their ports.)
        let cost = |strict: bool| -> CostFn {
            let c: CostFn = if strict {
                Box::new(self.cost(&[q.p]))
            } else {
                Box::new(self.relaxed(&[q.p]))
            };
            Box::new(move |i| {
                if self.area_block[i] != 0
                    && others.iter().any(|x| dist(land.centre(i), x.p) < 26.0)
                {
                    1.0
                } else {
                    c(i)
                }
            })
        };
        let costs: Costs = [cost(true), cost(false)];
        let from = q.way();
        let qw = Way::at(q.p, q.dir);
        let mut made: Option<Made> = None;
        let mut tries = 0;
        while tries < TRIES && made.as_ref().is_none_or(|m| m.bad > 0.0) {
            tries += 1;
            let Some(cells) = self
                .route(std::slice::from_ref(&from), &goal, &|_| 0.0, None, &costs)
                .map(|r| r.cells)
            else {
                break;
            };
            let Some(&end) = cells.last() else {
                break;
            };
            let to = port_at.get(&end).map(|p| (*p).clone());
            let other = country.get(&end).map(|o| o.0);
            // (Its course and where it ends: a port, a T, out of the world over edge `side`.)
            let (road, course, b, side) = if let Some(to) = &to {
                let bw = to.way();
                (
                    self.road(&qw, &cells, Some(&bw), [RoadEnd::Join, RoadEnd::Join], ""),
                    cells.clone(),
                    Some(bw),
                    -1,
                )
            } else if let Some(other) = other {
                // Into the other road square to it, ending on its middle (met from the side the way comes from).
                let c = if cells.len() >= 3 {
                    land.centre(cells[cells.len() - 3])
                } else {
                    q.p
                };
                let pts = &roads[other].points;
                let ls = lengths(pts);
                let at = nearest(pts, c[0], c[1], None);
                let pa = point_at(pts, at.s, &ls);
                let nrm = left_of(pa.t);
                let bw = Way::at(pa.p, [nrm[0] * at.side as f64, nrm[1] * at.side as f64]);
                let course = cells[..cells.len() - 1].to_vec();
                (
                    self.road(&qw, &course, Some(&bw), [RoadEnd::Join, RoadEnd::Join], ""),
                    course,
                    Some(bw),
                    -1,
                )
            } else {
                let side = self.edge_of(end);
                (
                    self.to_edge(&qw, &cells, side as usize, ""),
                    cells.clone(),
                    None,
                    side,
                )
            };
            let bad = self.fault(&road) as f64
                + if self.too_steep(&road.points) {
                    STEEP_FAULT
                } else {
                    0.0
                };
            if made.as_ref().is_none_or(|m| bad < m.bad) {
                made = Some(Made {
                    road,
                    to,
                    bad,
                    cells: course,
                    b,
                    side,
                });
            }
            // (Not there again.)
            let (ex, ez) = (end as i64 % gw, end as i64 / gw);
            let mut ban = banned.borrow_mut();
            for dz in -3..=3 {
                for dx in -3..=3 {
                    if ex + dx >= 0 && ez + dz >= 0 && ex + dx < gw && ez + dz < gd {
                        ban.insert(((ez + dz) * gw + ex + dx) as usize);
                    }
                }
            }
        }
        made
    }

    /// The roads the country road on from a port is laid as (`course`, each `settle`d), and whether the first leaves
    /// the port and the last comes to where it goes.
    pub fn lay_onward(&self, roads: &[RoadPlan], on: &Onward) -> Laid {
        let Laid { laid, first, last } = self.course(
            roads,
            on.made.road.clone(),
            &on.from,
            Some(&on.made.cells),
            on.made.b.as_ref(),
            on.made.side,
        );
        Laid {
            laid: laid.into_iter().map(|r| self.settle(r)).collect(),
            first,
            last,
        }
    }
}

#[cfg(test)]
pub(crate) mod golden {
    //! Every call the TS generator made to the country router while it laid four real worlds (`goldens/routes.json`,
    //! from `goldens/g04.ts`: the slow tests' Oakview and Elder Green, a place's country and mountain worlds), made
    //! again here with what it was given: each answer to the bit.
    use super::*;
    use serde_json::Value;
    use std::sync::OnceLock;

    pub(crate) fn worlds() -> &'static Value {
        static W: OnceLock<Value> = OnceLock::new();
        W.get_or_init(|| serde_json::from_str(include_str!("../goldens/routes.json")).unwrap())
    }
    pub(crate) fn num(v: &Value) -> f64 {
        match v {
            Value::String(s) => s.parse().unwrap_or(f64::NAN),
            v => v.as_f64().unwrap(),
        }
    }
    pub(crate) fn of<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }
    /// A mask from the lengths of its runs, the first of 0s.
    pub(crate) fn unrle(v: &Value) -> Vec<u8> {
        let mut out = Vec::new();
        for (k, n) in v.as_array().unwrap().iter().enumerate() {
            out.extend(std::iter::repeat_n(
                (k % 2) as u8,
                n.as_u64().unwrap() as usize,
            ));
        }
        out
    }
    pub(crate) fn cells_of(world: &Value) -> Vec<Cells> {
        world["cells"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| {
                let mut cells = Cells::new(num(&c["w"]), num(&c["d"]));
                cells.height = c["height"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|h| num(h) as f32)
                    .collect();
                (cells.water, cells.woods) = (unrle(&c["water"]), unrle(&c["woods"]));
                cells
            })
            .collect()
    }
    pub(crate) fn roads_of(world: &Value) -> Vec<RoadPlan> {
        of(&world["roads"])
    }
    pub(crate) fn picked(roads: &[RoadPlan], ids: &Value) -> Vec<RoadPlan> {
        ids.as_array()
            .unwrap()
            .iter()
            .map(|i| roads[i.as_u64().unwrap() as usize].clone())
            .collect()
    }
    fn way(v: &Value) -> Option<Way> {
        (!v.is_null()).then(|| of(v))
    }
    fn ends(v: &Value) -> [RoadEnd; 2] {
        of(v)
    }
    fn cells_list(v: &Value) -> Vec<usize> {
        of(v)
    }
    fn laid(v: &Value) -> Laid {
        Laid {
            laid: of(&v["laid"]),
            first: v["first"].as_bool().unwrap(),
            last: v["last"].as_bool().unwrap(),
        }
    }
    fn made(v: &Value) -> Made {
        Made {
            road: of(&v["road"]),
            to: (!v["to"].is_null()).then(|| of(&v["to"])),
            bad: num(&v["bad"]),
            cells: of(&v["cells"]),
            b: way(&v["b"]),
            side: v["side"].as_i64().unwrap(),
        }
    }

    #[test]
    fn the_routers_calls_match_the_goldens() {
        let mut wrong: Vec<String> = Vec::new();
        let mut count = 0;
        let mut took = std::time::Duration::ZERO;
        for world in worlds().as_array().unwrap() {
            let name = world["name"].as_str().unwrap();
            let cells = cells_of(world);
            let roads = roads_of(world);
            for (ri, rec) in world["routers"].as_array().unwrap().iter().enumerate() {
                let c = &cells[rec["cells"].as_u64().unwrap() as usize];
                let areas: Vec<Rect> = of(&rec["areas"]);
                let spec = RouterSpec {
                    classic: rec["spec"]["classic"].as_bool().unwrap(),
                    climb: rec["spec"].get("climb").map(num),
                };
                let blocked = unrle(&rec["blocked"]);
                let mut router = CountryRouter::new(c, &areas, &[], spec, Some(blocked));
                for (ci, call) in rec["calls"].as_array().unwrap().iter().enumerate() {
                    count += 1;
                    let rs = picked(&roads, &call["roads"]);
                    let out = &call["out"];
                    let m = call["m"].as_str().unwrap();
                    // (Timed with what the TS's own call would do; the golden's decoding too, a little.)
                    let t0 = std::time::Instant::now();
                    let ok = match m {
                        "road" => {
                            router.road(
                                &way(&call["a"]).unwrap(),
                                &cells_list(&call["cells"]),
                                way(&call["b"]).as_ref(),
                                ends(&call["ends"]),
                                call["name"].as_str().unwrap(),
                            ) == of::<RoadPlan>(out)
                        }
                        "toEdge" => {
                            router.to_edge(
                                &way(&call["a"]).unwrap(),
                                &cells_list(&call["cells"]),
                                call["side"].as_u64().unwrap() as usize,
                                call["name"].as_str().unwrap(),
                            ) == of::<RoadPlan>(out)
                        }
                        "course" => {
                            let cl: Option<Vec<usize>> =
                                (!call["cells"].is_null()).then(|| cells_list(&call["cells"]));
                            router.course(
                                &rs,
                                of(&call["whole"]),
                                &way(&call["a"]).unwrap(),
                                cl.as_deref(),
                                way(&call["b"]).as_ref(),
                                call["side"].as_i64().unwrap(),
                            ) == laid(out)
                        }
                        "settle" => router.settle(of(&call["road"])) == of::<RoadPlan>(out),
                        "fault" => router.fault(&of(&call["road"])) as f64 == num(out),
                        "tooSteep" => {
                            router.too_steep(&of::<Vec<Pt>>(&call["pts"])) == out.as_bool().unwrap()
                        }
                        "via" => {
                            router.via(&rs, &of(&call["q"]), of(&call["toward"])) == of::<Way>(out)
                        }
                        "onward" => {
                            let q: Port = of(&call["q"]);
                            let got = router.onward(&rs, &q, &of::<Vec<Port>>(&call["others"]));
                            let want = (!out["made"].is_null()).then(|| Onward {
                                made: made(&out["made"]),
                                from: of(&out["from"]),
                            });
                            got == want
                                && router.steep_on.contains(&q) == out["steep"].as_bool().unwrap()
                        }
                        "layOnward" => {
                            let on = Onward {
                                made: made(&call["on"]["made"]),
                                from: of(&call["on"]["from"]),
                            };
                            router.lay_onward(&rs, &on) == laid(out)
                        }
                        "route" => {
                            let mut goals: HashMap<(usize, i64, bool), f64> = HashMap::new();
                            for g in call["goals"].as_array().unwrap().chunks(4) {
                                goals.insert(
                                    (
                                        g[0].as_u64().unwrap() as usize,
                                        g[1].as_i64().unwrap(),
                                        g[2].as_u64().unwrap() == 1,
                                    ),
                                    num(&g[3]),
                                );
                            }
                            let guesses: HashMap<usize, f64> = call["guesses"]
                                .as_array()
                                .unwrap()
                                .chunks(2)
                                .map(|g| (g[0].as_u64().unwrap() as usize, num(&g[1])))
                                .collect();
                            let missed = RefCell::new(0);
                            let goal = |i: usize, h: Option<usize>, loose: bool| {
                                *goals
                                    .get(&(i, h.map_or(-1, |h| h as i64), loose))
                                    .unwrap_or(&-1.0)
                            };
                            let guess = |i: usize| {
                                guesses.get(&i).copied().unwrap_or_else(|| {
                                    *missed.borrow_mut() += 1;
                                    0.0
                                })
                            };
                            let costs = router.costs(&of::<Vec<Pt>>(&call["ends"]));
                            let toward: Option<Pt> =
                                (!call["toward"].is_null()).then(|| of(&call["toward"]));
                            let got = router.route(
                                &of::<Vec<Way>>(&call["from"]),
                                &goal,
                                &guess,
                                toward,
                                &costs,
                            );
                            let want = (!out.is_null()).then(|| Route {
                                cells: of(&out["cells"]),
                                from: out["from"].as_u64().unwrap() as usize,
                                h: out["h"].as_u64().map(|h| h as usize),
                                steered: out["steered"].as_bool().unwrap(),
                            });
                            *missed.borrow() == 0 && got == want
                        }
                        m => panic!("no call {m}"),
                    };
                    took += t0.elapsed();
                    if !ok {
                        wrong.push(format!("{name}: router {ri} call {ci} ({m})"));
                    }
                }
            }
        }
        eprintln!("the router's {count} calls: {took:?}");
        assert!(count > 250, "{count} calls");
        assert!(
            wrong.is_empty(),
            "{} of {count} calls differ: {:?}",
            wrong.len(),
            &wrong[..wrong.len().min(12)]
        );
    }
}
