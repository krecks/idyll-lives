//! Step 2's street edits: a port of web/src/game/edit/streets.ts. A street, lane, avenue, country road or footpath
//! drawn on the town, one-way or not (snapped to the roads it starts and ends at, joining them in a T, bridged over
//! water), a road's kind or way changed, a road removed with what stands on it (the motorway whole), a road, place,
//! village or the town renamed. Each keeps the generator's own rules. See the TS's note.
#![allow(clippy::needless_range_loop)]
// (`!(a <= b)` as the TS writes it: true where `a` is NaN.)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::collections::{BTreeSet, HashSet};
use std::f64::consts::PI;

use client_base::content_index::Content;
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{RoadEnd, RoadKind, RoadPlan};
use client_base::road_kinds::{is_separated, oneway_of, road_kind};

use super::ground::{open_without_bays, whole_parks};
use super::lots::{fill_street, removal_refused, remove_lots};
use super::villages::without_empty_areas;
use super::{Edited, Made, Names, made, names_in, off_rect, r2, spec_for, stream};
use crate::bridges::BRIDGE_IN;
use crate::bridges::{DRAWN_SPAN, WaterWay, cross_water, wet_spans, with_bridge, without_deck};
use crate::built_surface::{SurfaceWorld, surface_plots};
use crate::country_router::{CTRL_APART, ROAD_WIDTH};
use crate::land_masks::{rle, simplify, unrle};
use crate::oneway::{Before, CutOffAsk, cut_off_roads, newly_cut_off};
use crate::parking::{bay_rect, car_park_rect};
use crate::roads::{
    APART, Box as RoadBox, COURT, Fit, MEET, Pt, ROOM, RoadIndex, SIDEWALK, bends, clear_of,
    connector, crop_roads, curve, end_dir, evenly, inside, left_of, lengths, nearest, point_at,
    room_at, trim_joins, with_crosses,
};
use crate::town_types::{NeighbourhoodDraft, Rect, SlotKind, Templates, plot_rect};
use crate::world::{avenue_name, street_names};

/// A street being drawn (see the TS's `StreetStroke`).
#[derive(Clone, Debug, PartialEq)]
pub struct StreetStroke {
    pub points: Vec<Pt>,
    pub kind: RoadKind,
    pub asked: bool,
    /// A one-way street: +1 the way it is drawn, -1 against it; None: both ways.
    pub oneway: Option<i8>,
    pub clear: bool,
    pub fill: bool,
    pub seed: f64,
}

/// What a name is given to: a road, a place, a village (an area), or the town.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Named {
    Road(usize),
    Place(usize),
    Area(usize),
    Town,
}

/// An end of a drawn street snaps to a road, or a dead end, this near (m).
pub const SNAP: f64 = 10.0;
const PULL_IN: f64 = 2.0;
const SQUARE: f64 = (15.0 * PI) / 180.0;
/// A footpath keeps this far from a road alongside it (m).
pub const TRAIL_APART: f64 = 6.0;
const NEAR_AREA: f64 = 30.0;
const SIMPLIFY: f64 = 5.0;
const APPROACH: f64 = 16.0;
const STRAIGHT_IN: usize = 4;
const SHORTEST: f64 = 16.0;
const CORRIDOR: f64 = 1.5;
const NEAR_END: f64 = 6.0;
const SLIDES: [f64; 4] = [4.0, 8.0, 12.0, 16.0];
/// Wet stretches of a line closer than this (m) are crossed on one bridge.
pub const ONE_CROSSING: f64 = 56.0;
const TRAIL_END: f64 = 6.0;

fn dot(a: Pt, b: Pt) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
fn unit(x: f64, z: f64) -> Pt {
    let l = pmath::hypot(x, z);
    let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
    [x / l, z / l]
}
fn length_of(pts: &[Pt]) -> f64 {
    let ls = lengths(pts);
    ls[ls.len() - 1]
}
fn reversed(pts: &[Pt]) -> Vec<Pt> {
    pts.iter().rev().copied().collect()
}
fn n(v: f64) -> String {
    js::number_to_string(v)
}
fn first(r: &RoadPlan) -> Pt {
    r.points[0]
}
fn last(r: &RoadPlan) -> Pt {
    r.points[r.points.len() - 1]
}

/// An open polyline with its corners cut (Chaikin, `times` over; its ends where they were).
fn rounded(pts: &[Pt], times: usize) -> Vec<Pt> {
    let mut out = pts.to_vec();
    let mut k = 0;
    while k < times && out.len() > 2 {
        let mut next = vec![out[0]];
        for i in 0..out.len() - 1 {
            let (a, b) = (out[i], out[i + 1]);
            if i > 0 {
                next.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
            }
            if i + 2 < out.len() {
                next.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
            }
        }
        next.push(out[out.len() - 1]);
        out = next;
        k += 1;
    }
    out
}

/// Each road's network (None: in `without`): roads joined as the sim joins them.
fn networks(roads: &[RoadPlan], without: &BTreeSet<usize>) -> Vec<Option<usize>> {
    let mut parent: Vec<usize> = (0..roads.len()).collect();
    fn find(p: &mut Vec<usize>, i: usize) -> usize {
        if p[i] == i {
            return i;
        }
        let r = find(p, p[i]);
        p[i] = r;
        r
    }
    let index = RoadIndex::new(roads);
    let widest = roads.iter().fold(0.0f64, |a, r| a.max(r.width));
    for (i, r) in roads.iter().enumerate() {
        if without.contains(&i) {
            continue;
        }
        for end in [first(r), last(r)] {
            for (j, m) in index.around(end[0], end[1], widest / 2.0 + 1.0) {
                if j != i
                    && !without.contains(&j)
                    && m.dist <= roads[j].width.max(r.width) / 2.0 + 1.0
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    (0..roads.len())
        .map(|i| (!without.contains(&i)).then(|| find(&mut parent, i)))
        .collect()
}

/// Whether the roads but those `without` are one network with a road out of the world on it.
fn one_network(roads: &[RoadPlan], without: &BTreeSet<usize>) -> bool {
    let nets: BTreeSet<usize> = networks(roads, without).into_iter().flatten().collect();
    nets.len() == 1
        && roads
            .iter()
            .enumerate()
            .any(|(i, r)| !without.contains(&i) && r.ends.contains(&RoadEnd::Out))
}

/// How far a point is from a polygon (0 inside it).
fn off_poly(poly: &[Pt], x: f64, z: f64) -> f64 {
    if inside(poly, x, z) {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    let mut j = poly.len() - 1;
    for i in 0..poly.len() {
        let ([ax, az], [bx, bz]) = (poly[j], poly[i]);
        let (dx, dz) = (bx - ax, bz - az);
        let l2 = dx * dx + dz * dz;
        let l2 = if l2 == 0.0 { 1.0 } else { l2 };
        let f = (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0);
        best = best.min(pmath::hypot(x - ax - dx * f, z - az - dz * f));
        j = i;
    }
    best
}

/// `count` street names nobody in town has, from the place's own names, drawn from `rand`.
fn fresh_names(
    draft: &NeighbourhoodDraft,
    content: &Content,
    rand: &mut dyn FnMut() -> f64,
    count: usize,
    taken: &mut Names,
    area: Option<&str>,
) -> Vec<String> {
    if count == 0 {
        return Vec::new();
    }
    let names = if draft.world.is_some() {
        spec_for(draft).names
    } else {
        String::new()
    };
    let out = street_names(content, &names, rand, count, &taken.0, area);
    for x in &out {
        taken.add(x);
    }
    out
}

/// A bridge's name after the street it carries, nobody's in town.
fn bridge_name(street: &str, taken: &mut Names) -> String {
    let word = street.split(' ').next().unwrap_or("");
    let tries = [
        format!("{word} Bridge"),
        format!("{street} Bridge"),
        format!("{word} Old Bridge"),
    ];
    let mut pick = tries.into_iter().find(|x| !taken.has(x));
    let mut k = 2;
    while pick.is_none() {
        let x = format!("{word} Bridge {k}");
        if !taken.has(&x) {
            pick = Some(x);
        }
        k += 1;
    }
    let pick = pick.unwrap();
    taken.add(&pick);
    pick
}

/// How a drawn street ends.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum End {
    Free,
    Out,
    Join(usize),
    Extend(usize, usize),
}

fn end_kind(e: End) -> RoadEnd {
    match e {
        End::Free => RoadEnd::Dead,
        End::Out => RoadEnd::Out,
        _ => RoadEnd::Join,
    }
}

fn road_of(e: End) -> Option<usize> {
    match e {
        End::Join(r) | End::Extend(r, _) => Some(r),
        _ => None,
    }
}

/// What the Street tool's magnet pulls the pointer to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Magnet {
    pub at: Pt,
    /// -1: the world's edge.
    pub road: i64,
    pub kind: MagnetKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MagnetKind {
    Road,
    Dead,
    Edge,
}

/// Whether `draft` has no road a car drives.
pub fn streets_bare(draft: &NeighbourhoodDraft) -> bool {
    !draft.roads.iter().any(|r| r.kind != Some(RoadKind::Trail))
}

/// What a street drawn along `line` is made, of the kind asked: its kind and its area.
pub fn made_kind(
    draft: &NeighbourhoodDraft,
    line: &[Pt],
    kind: RoadKind,
    asked: bool,
) -> (RoadKind, Option<f64>) {
    if kind == RoadKind::Trail {
        return (RoadKind::Trail, None);
    }
    let area = area_of(draft, line);
    if area >= 0 {
        let k = if matches!(kind, RoadKind::Lane | RoadKind::Avenue) {
            kind
        } else {
            RoadKind::Street
        };
        return (k, Some(area as f64));
    }
    if asked && town_kind(kind) {
        (kind, None)
    } else {
        (RoadKind::Country, None)
    }
}

/// The kinds a street of a town or a village is.
fn town_kind(k: RoadKind) -> bool {
    matches!(k, RoadKind::Street | RoadKind::Lane | RoadKind::Avenue)
}

/// Why a street drawn into the motorway is refused.
pub const CROSS_MOTORWAY: &str = "can't cross the motorway";

/// The town's roads as a drawn street meets them.
pub struct Meeting<'a> {
    pub roads: &'a [RoadPlan],
    pub trail: bool,
    pub width: f64,
    pub index: RoadIndex<'a>,
    widest: f64,
}

impl<'a> Meeting<'a> {
    pub fn new(roads: &'a [RoadPlan], trail: bool, width: f64) -> Self {
        Meeting {
            roads,
            trail,
            width,
            index: RoadIndex::new(roads),
            widest: roads.iter().fold(0.0f64, |a, r| a.max(r.width)),
        }
    }

    pub fn joinable(&self, r: usize) -> bool {
        let road = &self.roads[r];
        road.island.is_none()
            && !is_separated(road.kind)
            && (self.trail || road.kind != Some(RoadKind::Trail))
    }

    /// Whether the street runs across road `r` rather than meeting it: a footpath, for a street.
    pub fn crossable(&self, r: usize) -> bool {
        !self.trail && self.roads[r].kind == Some(RoadKind::Trail)
    }

    /// How near a road's middle the street's middle comes where it touches it (m).
    pub fn touch(&self, r: usize) -> f64 {
        self.roads[r].width / 2.0 + self.width / 2.0 + 1.0
    }

    /// Where the pointer at `p` is pulled to (the Street tool's magnet), within `reach` m (see the TS).
    pub fn magnet(
        &self,
        p: Pt,
        reach: f64,
        w: f64,
        d: f64,
        keep: &dyn Fn(Pt, i64) -> bool,
    ) -> Option<Magnet> {
        if self.snap(p) != End::Free {
            return None;
        }
        let mut best: Option<Magnet> = None;
        let mut near = f64::INFINITY;
        let mut take = |at: Pt, road: i64, kind: MagnetKind, dd: f64| {
            if dd < near && keep(at, road) {
                best = Some(Magnet { at, road, kind });
                near = dd;
            }
        };
        for (r, m) in self.index.around(p[0], p[1], reach) {
            let road = &self.roads[r];
            if !self.joinable(r)
                || road
                    .bridge
                    .is_some_and(|b| m.s > b[0] - BRIDGE_IN && m.s < b[1] + BRIDGE_IN)
            {
                continue;
            }
            let q = point_at(&road.points, m.s, &lengths(&road.points)).p;
            let off = road.width / 2.0 + PULL_IN;
            let k = if m.dist > off { off / m.dist } else { 1.0 };
            take(
                [q[0] + (p[0] - q[0]) * k, q[1] + (p[1] - q[1]) * k],
                r as i64,
                MagnetKind::Road,
                m.dist,
            );
        }
        for (r, road) in self.roads.iter().enumerate() {
            if !self.joinable(r)
                || road.bridge.is_some()
                || (road.kind == Some(RoadKind::Trail)) != self.trail
            {
                continue;
            }
            for e in 0..2 {
                if road.ends[e] != RoadEnd::Dead {
                    continue;
                }
                let q = if e == 1 { last(road) } else { first(road) };
                let dd = pmath::hypot(q[0] - p[0], q[1] - p[1]);
                if dd <= reach {
                    take(q, r as i64, MagnetKind::Dead, dd - SNAP);
                }
            }
        }
        let edges: [(f64, Pt); 4] = [
            (p[0], [0.0, p[1]]),
            (w - p[0], [w, p[1]]),
            (p[1], [p[0], 0.0]),
            (d - p[1], [p[0], d]),
        ];
        for (dd, at) in edges {
            if dd >= 0.0 && dd <= reach {
                take(
                    [at[0].clamp(0.0, w), at[1].clamp(0.0, d)],
                    -1,
                    MagnetKind::Edge,
                    dd,
                );
            }
        }
        best
    }

    /// What the end `p` of a line snaps to: a dead end of a road of its own kind within `SNAP` m, else a road it may
    /// join within `SNAP` m of its edge, else nothing.
    pub fn snap(&self, p: Pt) -> End {
        let mut dead: Option<End> = None;
        let mut near = f64::INFINITY;
        for (k, r) in self.roads.iter().enumerate() {
            if !self.joinable(k)
                || r.bridge.is_some()
                || (r.kind == Some(RoadKind::Trail)) != self.trail
            {
                continue;
            }
            for e in 0..2 {
                if r.ends[e] != RoadEnd::Dead {
                    continue;
                }
                let q = if e == 1 { last(r) } else { first(r) };
                let dd = pmath::hypot(q[0] - p[0], q[1] - p[1]);
                if dd <= SNAP && dd < near {
                    dead = Some(End::Extend(k, e));
                    near = dd;
                }
            }
        }
        if let Some(dead) = dead {
            return dead;
        }
        let mut best = End::Free;
        for (r, m) in self.index.around(p[0], p[1], SNAP + self.widest / 2.0) {
            let edge = m.dist - self.roads[r].width / 2.0;
            if edge <= SNAP && edge < near && self.joinable(r) {
                best = End::Join(r);
                near = edge;
            }
        }
        best
    }

    /// The first point of `line` (its index) that touches a road, not counting road `from` near the line's start nor a
    /// road it crosses; and that road.
    pub fn contact(&self, line: &[Pt], from: i64) -> Option<(usize, usize)> {
        let ls = lengths(line);
        let free = if from < 0 {
            0.0
        } else {
            self.touch(from as usize) * 1.8 + 1.0 + SNAP
        };
        for (i, p) in line.iter().enumerate() {
            for (r, m) in self
                .index
                .around(p[0], p[1], self.widest / 2.0 + self.width / 2.0 + 1.0)
            {
                if m.dist >= self.touch(r)
                    || (r as i64 == from && ls[i] < free)
                    || self.crossable(r)
                {
                    continue;
                }
                return Some((i, r));
            }
        }
        None
    }

    fn skip_fn(&self) -> impl Fn(usize) -> bool + '_ {
        |r| self.crossable(r)
    }

    /// `line` with its last stretch turned to meet road `r` in a T, and the junction; or why not.
    pub fn join_to(&self, line: &[Pt], r: usize) -> Result<(Vec<Pt>, Pt), String> {
        let o = &self.roads[r];
        let name = o.name.as_deref().unwrap_or("the road");
        let lo = lengths(&o.points);
        let lo_total = lo[lo.len() - 1];
        let e = line[line.len() - 1];
        let mut s_t = self.index.along(r, e[0], e[1]);
        if o.ends[0] != RoadEnd::Loop {
            if lo_total < NEAR_END * 2.0 {
                return Err(format!("it meets {name} too near its end"));
            }
            s_t = NEAR_END.max((lo_total - NEAR_END).min(s_t));
        }
        let on_deck = |s: f64| {
            o.bridge
                .is_some_and(|b| s > b[0] - BRIDGE_IN && s < b[1] + BRIDGE_IN)
        };
        if on_deck(s_t) {
            return Err(format!("it meets {name} on its bridge"));
        }
        let skip = self.skip_fn();
        let first = self.meet_at(line, r, s_t, APPROACH, &lo);
        if room_at(&self.index, first.1, &[r], Some(&skip)) {
            return Ok(first);
        }
        let looped = o.ends[0] == RoadEnd::Loop;
        let slid: Vec<f64> = SLIDES
            .iter()
            .flat_map(|&d| [s_t - d, s_t + d])
            .map(|s| {
                if looped {
                    ((s % lo_total) + lo_total) % lo_total
                } else {
                    s
                }
            })
            .filter(|&s| (looped || (s >= NEAR_END && s <= lo_total - NEAR_END)) && !on_deck(s))
            .collect();
        for s in slid {
            let shift = (s - s_t).abs();
            let tried = self.meet_at(line, r, s, APPROACH + shift, &lo);
            let k = (2.0 * (APPROACH + shift)).trunc() as usize;
            let tail = &tried.0[tried.0.len().saturating_sub(k)..];
            if room_at(&self.index, tried.1, &[r], Some(&skip)) && !bends(tail).tight {
                return Ok(tried);
            }
        }
        Ok(first)
    }

    /// `line` turned to meet road `r` at `s_t` m along it over its last `approach` m (see the TS's `meetAt`).
    fn meet_at(&self, line: &[Pt], r: usize, s_t: f64, approach: f64, lo: &[f64]) -> (Vec<Pt>, Pt) {
        let o = &self.roads[r];
        let pa = point_at(&o.points, s_t, lo);
        let (t, tq) = (pa.p, pa.t);
        let ls = lengths(line);
        let l = ls[ls.len() - 1];
        let rr = approach.min(l * if approach > APPROACH { 0.6 } else { 0.4 });
        let back = point_at(line, l - rr, &ls);
        let nn = left_of(tq);
        let sgn = if dot([back.p[0] - t[0], back.p[1] - t[1]], nn) >= 0.0 {
            1.0
        } else {
            -1.0
        };
        let into: Pt = [-nn[0] * sgn, -nn[1] * sgn];
        let v = end_dir(line);
        let al = dot(v, tq);
        let meet = pmath::atan2(dot(v, into).max(0.0), al.abs());
        let mut a = into;
        if meet < PI / 2.0 - SQUARE {
            let k = meet.max(MEET);
            let way = if al > 0.0 {
                1.0
            } else if al < 0.0 {
                -1.0
            } else {
                1.0
            };
            a = unit(
                into[0] * pmath::sin(k) + tq[0] * way * pmath::cos(k),
                into[1] * pmath::sin(k) + tq[1] * way * pmath::cos(k),
            );
        }
        // (Its last `STRAIGHT_IN` m straight along that way.)
        let near: Pt = [
            t[0] - a[0] * STRAIGHT_IN as f64,
            t[1] - a[1] * STRAIGHT_IN as f64,
        ];
        let mut pts: Vec<Pt> = line
            .iter()
            .enumerate()
            .filter(|(i, _)| ls[*i] < l - rr - 0.01)
            .map(|(_, p)| *p)
            .collect();
        pts.extend(connector(back.p, back.t, near, a));
        for k in 0..STRAIGHT_IN {
            pts.push([
                near[0] + a[0] * (k + 1) as f64,
                near[1] + a[1] * (k + 1) as f64,
            ]);
        }
        (pts, t)
    }

    /// Road `r` with its dead end `end` last, its ends, and `line` (beginning by it) turned to carry on its way.
    pub fn extend(&self, line: &[Pt], r: usize, end: usize) -> (Vec<Pt>, [RoadEnd; 2], Vec<Pt>) {
        let o = &self.roads[r];
        let road = if end == 1 {
            o.points.clone()
        } else {
            reversed(&o.points)
        };
        let ends = if end == 1 {
            o.ends
        } else {
            [o.ends[1], o.ends[0]]
        };
        let e = road[road.len() - 1];
        let ls = lengths(line);
        let rr = APPROACH.min(ls[ls.len() - 1] * 0.4);
        let fwd = point_at(line, rr, &ls);
        let mut ext = connector(e, end_dir(&road), fwd.p, fwd.t);
        ext.extend(
            line.iter()
                .enumerate()
                .filter(|(i, _)| ls[*i] > rr + 0.01)
                .map(|(_, p)| *p),
        );
        (road, ends, ext)
    }
}

/// `line` with an end just short of the world's edge carried on past it.
fn to_edge(line: &[Pt], w: f64, d: f64) -> Vec<Pt> {
    let mut out = line.to_vec();
    for e in 0..2 {
        let pts = if e == 1 { out.clone() } else { reversed(&out) };
        let p = pts[pts.len() - 1];
        if p[0] < 0.0 || p[1] < 0.0 || p[0] > w || p[1] > d {
            continue;
        }
        let dd = end_dir(&pts);
        let hx = if dd[0] > 0.0 {
            (w - p[0]) / dd[0]
        } else if dd[0] < 0.0 {
            -p[0] / dd[0]
        } else {
            f64::INFINITY
        };
        let hz = if dd[1] > 0.0 {
            (d - p[1]) / dd[1]
        } else if dd[1] < 0.0 {
            -p[1] / dd[1]
        } else {
            f64::INFINITY
        };
        let hit = hx.min(hz);
        if hit > SNAP {
            continue;
        }
        let past: Pt = [p[0] + dd[0] * (hit + 2.0), p[1] + dd[1] * (hit + 2.0)];
        if e == 1 {
            out.push(past);
        } else {
            out.insert(0, past);
        }
    }
    out
}

/// The area whose box (and `NEAR_AREA` m round it) most of `line` runs in; -1: none.
pub fn area_of(draft: &NeighbourhoodDraft, line: &[Pt]) -> i64 {
    let (mut best, mut most) = (-1i64, 0usize);
    for (k, a) in draft
        .open
        .as_ref()
        .map(|o| o.areas.as_slice())
        .unwrap_or(&[])
        .iter()
        .enumerate()
    {
        let r = super::rect(a.x, a.z, a.w, a.d);
        let cnt = line
            .iter()
            .filter(|&&p| off_rect(&r, p) <= NEAR_AREA)
            .count();
        if cnt > most {
            best = k as i64;
            most = cnt;
        }
    }
    if most * 2 >= line.len() { best } else { -1 }
}

/// The lots (slot indices) under `roads` (within their width and `CORRIDOR` m), and the parking bays of every car park
/// whose asphalt or one of whose bays is under them.
fn in_the_way(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    roads: &[RoadPlan],
) -> (Vec<usize>, Vec<usize>) {
    let pts: Vec<(Pt, f64)> = roads
        .iter()
        .flat_map(|r| {
            evenly(&r.points, 1.0)
                .into_iter()
                .map(move |p| (p, r.width / 2.0 + CORRIDOR))
        })
        .collect();
    let reach = pts.iter().fold(0.0f64, |a, q| a.max(q.1));
    let lo = |i: usize| pts.iter().fold(f64::INFINITY, |a, q| a.min(q.0[i]));
    let hi = |i: usize| pts.iter().fold(f64::NEG_INFINITY, |a, q| a.max(q.0[i]));
    let bx = [lo(0) - reach, lo(1) - reach, hi(0) + reach, hi(1) + reach];
    let near = |r: &Rect| r.x <= bx[2] && r.x + r.w >= bx[0] && r.z <= bx[3] && r.z + r.d >= bx[1];
    let under = |r: &Rect, off: &dyn Fn(f64, f64) -> f64| {
        near(r) && pts.iter().any(|(p, half)| off(p[0], p[1]) < *half)
    };
    let lots: Vec<usize> = draft
        .slots
        .iter()
        .filter(|s| {
            let r = plot_rect(t, s);
            under(&r, &|x, z| off_rect(&r, [x, z]))
        })
        .map(|s| s.index as usize)
        .collect();
    let Some(open) = draft.open.as_ref() else {
        return (lots, Vec::new());
    };
    let parks: BTreeSet<usize> = open
        .car_parks
        .iter()
        .flatten()
        .enumerate()
        .filter(|(_, p)| under(&car_park_rect(p), &|x, z| off_poly(&p.poly, x, z)))
        .map(|(k, _)| k)
        .collect();
    let bays: Vec<usize> = open
        .parking
        .iter()
        .enumerate()
        .filter(|(_, q)| {
            if q.park.is_some_and(|p| parks.contains(&(p as usize))) {
                return true;
            }
            let r = bay_rect(q.x, q.z, q.yaw);
            under(&r, &|x, z| off_rect(&r, [x, z]))
        })
        .map(|(i, _)| i)
        .collect();
    (lots, whole_parks(&open.parking, bays))
}

/// How far each dead end (not a trail's) of roads `which` reaches past the last road meeting it (m), the longest.
fn longest_court(roads: &[RoadPlan], which: &[usize]) -> Option<(usize, f64)> {
    let mut worst: Option<(usize, f64)> = None;
    for &i in which {
        let r = &roads[i];
        if r.kind == Some(RoadKind::Trail) || !r.ends.contains(&RoadEnd::Dead) {
            continue;
        }
        let mut met: Vec<f64> = Vec::new();
        let l = length_of(&r.points);
        for (j, o) in roads.iter().enumerate() {
            if j == i {
                continue;
            }
            for end in [first(o), last(o)] {
                let near = nearest(&r.points, end[0], end[1], None);
                if near.dist <= o.width.max(r.width) / 2.0 + 1.0 {
                    met.push(near.s);
                }
            }
            for (e, p) in [first(r), last(r)].iter().enumerate() {
                if nearest(&o.points, p[0], p[1], None).dist <= o.width.max(r.width) / 2.0 + 1.0 {
                    met.push(if e == 1 { l } else { 0.0 });
                }
            }
        }
        for e in 0..2 {
            if r.ends[e] != RoadEnd::Dead {
                continue;
            }
            let stub = l - met
                .iter()
                .map(|&s| if e == 1 { s } else { l - s })
                .fold(0.0f64, f64::max);
            if worst.is_none_or(|w| stub > w.1) {
                worst = Some((i, stub));
            }
        }
    }
    worst
}

/// A drawn street's line, cut to the world, with its ends.
#[derive(Clone, Debug, PartialEq)]
pub struct StreetLine {
    pub points: Vec<Pt>,
    pub ends: [RoadEnd; 2],
}

/// The line `points` make for a road `width` wide on a `w` × `d` m world, or why there is none.
pub fn street_line(points: &[Pt], w: f64, d: f64, width: f64) -> Result<StreetLine, String> {
    let raw: Vec<Pt> = points
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            p[0].is_finite()
                && p[1].is_finite()
                && (*i == 0 || pmath::hypot(p[0] - points[i - 1][0], p[1] - points[i - 1][1]) > 0.5)
        })
        .map(|(_, p)| *p)
        .collect();
    if raw.len() < 2 {
        return Err("a street is drawn with two points or more".into());
    }
    let line = to_edge(
        &curve(
            &evenly(&rounded(&simplify(&raw, SIMPLIFY), 3), CTRL_APART),
            1.0,
            false,
        ),
        w,
        d,
    );
    let road = RoadPlan {
        points: line,
        width,
        ends: [RoadEnd::Dead, RoadEnd::Dead],
        ..blank_road()
    };
    let cut = crop_roads(&[road], 0.0, 0.0, w, d);
    if cut.len() != 1 {
        return Err(if cut.is_empty() {
            "it is off the world".into()
        } else {
            "it leaves the world other than by its end".into()
        });
    }
    if length_of(&cut[0].points) < SHORTEST {
        return Err(format!("it is too short ({} m at least)", n(SHORTEST)));
    }
    Ok(StreetLine {
        points: cut[0].points.clone(),
        ends: cut[0].ends,
    })
}

/// A road with nothing set but its line.
pub(crate) fn blank_road() -> RoadPlan {
    RoadPlan {
        points: Vec::new(),
        width: 0.0,
        ends: [RoadEnd::Dead, RoadEnd::Dead],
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

/// How a drawn street's line meets the town's roads (`street_course`).
#[derive(Clone, Debug, PartialEq)]
pub struct StreetCourse {
    pub start: End,
    pub end: End,
    pub junctions: Vec<(Pt, usize)>,
    pub part: Vec<Pt>,
    pub head: Vec<Pt>,
    pub foot: Vec<Pt>,
    pub ends: [RoadEnd; 2],
}

/// Where a drawn street's line meets the town's roads (see the TS's `streetCourse`); or why not.
pub fn street_course(meet: &Meeting, shaped: &StreetLine) -> Result<StreetCourse, String> {
    let roads = meet.roads;
    let named = |r: usize| roads[r].name.clone().unwrap_or_else(|| "a road".into());
    let mut line = shaped.points.clone();
    // ---- its ends: where it starts, the first road it reaches, where it ends ----
    let mut start = if shaped.ends[0] == RoadEnd::Out {
        End::Out
    } else {
        meet.snap(line[0])
    };
    let hit = meet.contact(&line, road_of(start).map_or(-1, |r| r as i64));
    let mut end = match hit {
        Some((i, road)) => {
            if is_separated(roads[road].kind) {
                return Err(CROSS_MOTORWAY.into());
            }
            if !meet.joinable(road) {
                return Err("it runs into the roundabout".into());
            }
            line.truncate(i + 1);
            match meet.snap(line[line.len() - 1]) {
                End::Free => End::Join(road),
                s => s,
            }
        }
        None => {
            if shaped.ends[1] == RoadEnd::Out {
                End::Out
            } else {
                meet.snap(line[line.len() - 1])
            }
        }
    };
    if length_of(&line) < SHORTEST {
        return Err(format!("it is too short ({} m at least)", n(SHORTEST)));
    }
    // (A dead end it carries on is its start.)
    if matches!(end, End::Extend(..)) && !matches!(start, End::Extend(..)) {
        std::mem::swap(&mut start, &mut end);
        line = reversed(&line);
    }
    if let End::Extend(base, _) = start
        && road_of(end) == Some(base)
    {
        return Err(format!("it would join {} to itself", named(base)));
    }
    // ---- the ends shaped: T-joins turned to meet their road, a dead end's way carried on ----
    let mut junctions = Vec::new();
    for (e, j) in [start, end].into_iter().enumerate() {
        let End::Join(r) = j else { continue };
        let towards = if e == 1 {
            line.clone()
        } else {
            reversed(&line)
        };
        let (pts, at) = meet.join_to(&towards, r)?;
        line = if e == 1 { pts } else { reversed(&pts) };
        junctions.push((at, r));
    }
    let mut part = line.clone();
    let mut head = Vec::new();
    let mut foot = Vec::new();
    let mut ends = [end_kind(start), end_kind(end)];
    if let End::Extend(sr, se) = start {
        let (road, xe, ext) = meet.extend(&line, sr, se);
        part = ext;
        head = road;
        ends = [xe[0], end_kind(end)];
        if let End::Extend(er, ee) = end {
            let (road2, ye, ext2) = meet.extend(&reversed(&part), er, ee);
            part = reversed(&ext2);
            foot = reversed(&road2);
            ends = [xe[0], ye[0]];
        }
    }
    Ok(StreetCourse {
        start,
        end,
        junctions,
        part,
        head,
        foot,
        ends,
    })
}

/// The width of a drawn road of `kind` (m).
pub fn street_width(kind: RoadKind) -> f64 {
    road_kind(kind).width
}

/// Why a one-way street is refused where it would leave somewhere a car can't get back from.
pub const CUT_OFF: &str = "some homes could no longer be reached by car";
/// Why a one-way street is refused with a dead end.
pub const ONE_WAY_ENDS: &str = "a one-way street ends on a road at both ends";

/// Whether road `points` runs the way the player drew `drawn` (+1) or against it (-1).
fn drawn_way(drawn: &[Pt], points: &[Pt]) -> i8 {
    let ls = lengths(points);
    let (a, b) = (drawn[0], drawn[drawn.len() - 1]);
    if nearest(points, a[0], a[1], Some(&ls)).s <= nearest(points, b[0], b[1], Some(&ls)).s {
        1
    } else {
        -1
    }
}

fn cut_off_before(roads: &[RoadPlan]) -> Vec<usize> {
    cut_off_roads(roads, CutOffAsk::default())
}

/// `draft` with the street `stroke` draws (see the TS's `drawStreet`).
pub fn draw_street(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    stroke: &StreetStroke,
) -> Edited {
    let (w, d) = (draft.width, draft.depth);
    let trail = stroke.kind == RoadKind::Trail;
    let width = street_width(stroke.kind);
    let roads = &draft.roads;
    let meet = Meeting::new(roads, trail, width);
    let named = |r: usize| roads[r].name.clone().unwrap_or_else(|| "a road".into());

    let shaped = street_line(&stroke.points, w, d, width)?;
    let course = street_course(&meet, &shaped)?;
    let StreetCourse {
        start,
        end,
        junctions,
        part,
        head,
        foot,
        ends,
    } = course;
    let base = match start {
        End::Extend(r, _) => Some(r),
        _ => None,
    };
    let mut made_pts: Vec<Pt> = head.clone();
    made_pts.extend(part.iter().skip(if head.is_empty() { 0 } else { 1 }));
    made_pts.extend(foot.iter().skip(1));

    // ---- the generator's rules ----
    let from_road = road_of(start).map_or(-1, |r| r as i64);
    let to_road = road_of(end).map_or(-1, |r| r as i64);
    let mut around: Vec<Pt> =
        head[head.len().saturating_sub(20)..head.len().saturating_sub(1)].to_vec();
    around.extend(&part);
    around.extend(foot.iter().skip(1).take(19));
    if bends(&around).tight {
        return Err("it bends tighter than 9 m".into());
    }
    let skip = |r: usize| meet.crossable(r);
    for &(at, road) in &junctions {
        if !room_at(&meet.index, at, &[road], Some(&skip)) {
            return Err(format!(
                "it meets {} within {} m of another junction",
                named(road),
                n(ROOM)
            ));
        }
    }
    if junctions.len() == 2
        && pmath::hypot(
            junctions[0].0[0] - junctions[1].0[0],
            junctions[0].0[1] - junctions[1].0[1],
        ) < ROOM
    {
        return Err(format!(
            "its two junctions are within {} m of each other",
            n(ROOM)
        ));
    }
    let fit = Fit {
        box_: RoadBox { w, d },
        margin: Some(-0.5),
        greens: Some(draft.greens.clone()),
    };
    let apart = if trail { TRAIL_APART } else { APART };
    if !clear_of(
        &part,
        width,
        roads,
        &meet.index,
        &fit,
        from_road,
        to_road,
        apart,
        Some(&skip),
    ) {
        let ls = lengths(&part);
        let l = ls[ls.len() - 1];
        if part.iter().enumerate().any(|(i, &[x, z])| {
            ls[i] > 4.0 && l - ls[i] > 4.0 && draft.greens.iter().any(|g| inside(g, x, z))
        }) {
            return Err("it runs across a green".into());
        }
        if !clear_of(
            &part,
            width,
            roads,
            &meet.index,
            &fit,
            from_road,
            to_road,
            0.0,
            Some(&skip),
        ) {
            return Err("it runs into another road".into());
        }
        return Err(format!(
            "it runs closer than {} m alongside another road",
            n(apart)
        ));
    }

    // ---- the road it makes: its kind, its area and its name ----
    let was = base.map(|b| &roads[b]);
    let merged = match (start, end) {
        (End::Extend(..), End::Extend(r, _)) => Some(r),
        _ => None,
    };
    let (kind, area) = match was {
        Some(was) => (was.kind.unwrap_or(RoadKind::Street), was.area),
        None => made_kind(draft, &part, stroke.kind, stroke.asked),
    };
    let mut taken = names_in(draft);
    let mut rand = stream(stroke.seed);
    let area_name = area.and_then(|a| {
        draft
            .open
            .as_ref()
            .and_then(|o| o.areas.get(a as usize))
            .map(|a| a.name.clone())
    });
    let new_name = |taken: &mut Names, rand: &mut dyn FnMut() -> f64| {
        let x = fresh_names(draft, content, rand, 1, taken, area_name.as_deref())[0].clone();
        if kind != RoadKind::Avenue {
            return x;
        }
        let a = avenue_name(&x, &|y| taken.has(y));
        taken.add(&a);
        a
    };
    let name = match was.and_then(|w| w.name.clone()) {
        Some(n) => n,
        None => new_name(&mut taken, &mut rand),
    };
    // (One-way the way it is drawn: its points may run the other way, from a dead end it carries on.)
    let one_way: Option<i8> = if was.is_some() || trail {
        None
    } else {
        stroke
            .oneway
            .filter(|&o| o != 0)
            .map(|o| o * drawn_way(&stroke.points, &made_pts))
    };
    let mut road = was.cloned().unwrap_or_else(blank_road);
    road.points = made_pts.clone();
    road.width = was.map_or(street_width(kind), |w| w.width);
    road.ends = ends;
    road.kind = Some(kind);
    road.area = area;
    road.name = Some(name.clone());
    if one_way.is_some() {
        road.oneway = one_way;
    }
    if oneway_of(road.kind, road.oneway) != 0 && ends.contains(&RoadEnd::Dead) {
        return Err(ONE_WAY_ENDS.into());
    }
    // (Where it begins at a road's kerb, not its middle; the roads it is made of left out.)
    let mut list: Vec<RoadPlan> = roads
        .iter()
        .enumerate()
        .filter(|(i, _)| Some(*i) != base && Some(*i) != merged)
        .map(|(_, r)| r.clone())
        .collect();
    list.push(road.clone());
    let trimmed = trim_joins(&list);
    let laid = RoadPlan {
        points: trimmed[trimmed.len() - 1]
            .points
            .iter()
            .map(|&[x, z]| [r2(x), r2(z)])
            .collect(),
        ..road
    };
    let at = base.unwrap_or(roads.len());
    let mut next: Vec<RoadPlan> = roads.clone();
    if base.is_some() {
        next[at] = laid.clone();
    } else {
        next.push(laid.clone());
    }

    // What is in its way (before the water).
    let probe = RoadPlan {
        points: if base.is_some() {
            part.clone()
        } else {
            laid.points.clone()
        },
        ..laid.clone()
    };
    let (way_lots, way_parking) = in_the_way(draft, t, &[probe]);
    if !stroke.clear && !way_lots.is_empty() {
        let k = way_lots.len();
        return Err(format!(
            "{k} lot{} in its way",
            if k > 1 { "s are" } else { " is" }
        ));
    }
    let gone: BTreeSet<usize> = way_lots.iter().copied().collect();
    let plots: Vec<Rect> = draft
        .slots
        .iter()
        .filter(|s| !gone.contains(&(s.index as usize)))
        .map(|s| plot_rect(t, s))
        .collect();

    // ---- the water: a bridge over each crossing, the last first ----
    let open = draft.open.as_ref();
    let mut walk: Option<Vec<u8>> = None;
    let mut pieces = vec![at];
    if let Some(open) = open {
        let wet = unrle(&open.water, (w * d) as usize);
        let spans = wet_spans(&laid.points, &wet, w, d);
        if !spans.is_empty() && trail {
            return Err("a footpath does not cross the water".into());
        }
        let others: Vec<RoadPlan> = roads
            .iter()
            .enumerate()
            .filter(|(i, _)| Some(*i) != base && Some(*i) != merged && !meet.crossable(*i))
            .map(|(_, r)| r.clone())
            .collect();
        for span in crossings_of(&spans).into_iter().rev() {
            let r = next[at].clone();
            let way = WaterWay {
                wet: &wet,
                w,
                d,
                roads: &others,
                plots: &plots,
                land: open.land.as_ref(),
                most: DRAWN_SPAN,
            };
            let crossed = cross_water(&r.points, r.ends, span, &way)?;
            let after = crossed
                .after
                .as_ref()
                .map(|_| new_name(&mut taken, &mut rand));
            let had = next.len();
            let bridge = bridge_name(&name, &mut taken);
            let (roads2, walk2) = with_bridge(
                &next,
                at,
                span,
                walk.as_deref().unwrap_or(&wet),
                w,
                d,
                (Some(&bridge), after.as_deref()),
                Some(&crossed.fit),
            );
            next = roads2;
            walk = Some(walk2);
            pieces.extend(had..next.len());
        }
        // Nothing of it over the water but its decks, and onto and off them no tighter than it may bend.
        for &i in &pieces {
            if next[i].bridge.is_some() {
                continue;
            }
            if !wet_spans(&next[i].points, &wet, w, d).is_empty() {
                return Err("it runs over the water where it would not be a bridge".into());
            }
            if pieces.len() > 1 && bends(&next[i].points).tight {
                return Err("it would turn onto its bridge tighter than 9 m".into());
            }
        }
    }
    // (Its bridges one-way with it.)
    if let Some(ow) = one_way {
        for &i in &pieces {
            next[i].oneway = Some(ow);
        }
    }
    if let Some(m) = merged {
        let keep: Vec<usize> = (0..next.len()).filter(|&i| i != m).collect();
        next = with_crosses(
            next.iter()
                .enumerate()
                .filter(|(i, _)| *i != m)
                .map(|(_, r)| r.clone())
                .collect(),
            &keep,
        );
    }
    let fresh: Vec<usize> = pieces
        .iter()
        .map(|&i| {
            if merged.is_some_and(|m| i > m) {
                i - 1
            } else {
                i
            }
        })
        .collect();

    // ---- a country road's dead end past a court: a street of no area ----
    for &i in &fresh {
        let r = &next[i];
        if r.kind != Some(RoadKind::Country) || r.bridge.is_some() {
            continue;
        }
        if longest_court(&next, &[i]).is_some_and(|c| c.1 > COURT + 0.5) {
            next[i].area = None;
            next[i].kind = Some(RoadKind::Street);
        }
    }
    if !one_network(&next, &BTreeSet::new()) {
        return Err("it joins none of the roads".into());
    }
    if fresh
        .iter()
        .any(|&i| oneway_of(next[i].kind, next[i].oneway) != 0)
    {
        let now = |i: usize| match merged {
            None => i,
            Some(m) if i == m => {
                let b = base.unwrap();
                if b > m { b - 1 } else { b }
            }
            Some(m) if i > m => i - 1,
            _ => i,
        };
        let before: HashSet<usize> = cut_off_before(roads).into_iter().map(now).collect();
        if !newly_cut_off(Before::CutOff(&before), &next, false).is_empty() {
            return Err(CUT_OFF.into());
        }
    }

    // ---- the footpaths it crosses, cut to meet it in a T either side ----
    if !trail {
        let kept: Vec<Rect> = draft
            .slots
            .iter()
            .filter(|s| !gone.contains(&(s.index as usize)) && s.kind == SlotKind::Outdoor)
            .map(|s| plot_rect(t, s))
            .collect();
        next = cut_trails(&next, &fresh, &kept, &mut taken);
    }

    // ---- the town with it ----
    let mut drawn = NeighbourhoodDraft {
        roads: next,
        ..draft.clone()
    };
    if let Some(open) = open {
        let mut o = open_without_bays(open, way_parking);
        if let Some(walk) = &walk {
            o.water = rle(walk);
        }
        drawn.open = Some(o);
    }
    drawn = remove_lots(&drawn, &gone);
    if stroke.fill && !trail {
        for (k, &i) in fresh.iter().enumerate() {
            let r = &drawn.roads[i];
            if r.bridge.is_some() || r.area.is_none() {
                continue;
            }
            let seed = (js::to_uint32(stroke.seed + k as f64 * 0x9e37_79b1_u32 as f64)) as f64;
            if let Ok(filled) = fill_street(&drawn, t, content, i, seed) {
                drawn = filled.draft;
            }
        }
    }
    let mut out = Made::of(drawn, way_lots);
    out.made = Some(fresh);
    Ok(out)
}

/// The kinds a road may be made on its card: the car roads the Street tool draws.
pub const CHANGE_KINDS: [RoadKind; 4] = [
    RoadKind::Street,
    RoadKind::Lane,
    RoadKind::Avenue,
    RoadKind::Country,
];

/// `draft` with road `road` made a `kind`, one-way (`oneway`: +1, -1, 0 both ways; None: as it is) (see the TS's
/// `changeKind`).
pub fn change_kind(
    draft: &NeighbourhoodDraft,
    t: &Templates,
    road: usize,
    kind: RoadKind,
    oneway: Option<i8>,
    clear: bool,
) -> Edited {
    let roads = &draft.roads;
    let Some(r) = roads.get(road) else {
        return Err("there is no such road".into());
    };
    if is_separated(r.kind) {
        return Err("the motorway stays as it is: rename it or remove it".into());
    }
    if !CHANGE_KINDS.contains(&kind) && kind != RoadKind::Trail {
        return Err("only the world lays a motorway".into());
    }
    let was = r.kind.unwrap_or(RoadKind::Street);
    let had_way = r.oneway.unwrap_or(0);
    let way = oneway.unwrap_or(had_way);
    if (was == RoadKind::Trail) != (kind == RoadKind::Trail) {
        return Err(if was == RoadKind::Trail {
            "a footpath stays a footpath: draw a street instead".into()
        } else {
            "a road stays a road: draw a footpath instead".into()
        });
    }
    if kind == RoadKind::Trail && way != 0 {
        return Err("a footpath has no one way".into());
    }
    if kind == was && way == had_way {
        return made(draft.clone());
    }
    if r.bridge.is_some() && kind != was {
        return Err("a bridge stays as it is built".into());
    }
    // (Its bridges and the street beyond them, each piece one way with it.)
    let pieces = if way == had_way {
        Vec::new()
    } else {
        street_pieces(roads, road)
    };
    if way != 0
        && std::iter::once(r)
            .chain(pieces.iter().map(|p| &roads[p.0]))
            .any(|o| o.ends.contains(&RoadEnd::Dead))
    {
        return Err(ONE_WAY_ENDS.into());
    }
    let width = if r.bridge.is_some() {
        r.width
    } else {
        street_width(kind)
    };
    let wider = width > r.width + 0.01;
    let name = r.name.clone().unwrap_or_else(|| "it".into());
    if wider && r.crosses.as_ref().is_some_and(|c| !c.is_empty()) {
        return Err(format!(
            "{name} passes under the motorway, where it can't be made wider"
        ));
    }

    // ---- the roads meeting it or crossing it, and room to be wider ----
    let single = [r.clone()];
    let own = RoadIndex::new(&single);
    let mut meets: BTreeSet<usize> = (0..roads.len())
        .filter(|&j| {
            j != road
                && roads[j].points.iter().any(|&[x, z]| {
                    own.distance(0, x, z, Some(r.width / 2.0 + 1.0)) <= r.width / 2.0 + 1.0
                })
        })
        .collect();
    let all = RoadIndex::new(roads);
    for (e, p) in [first(r), last(r)].iter().enumerate() {
        if r.ends[e] != RoadEnd::Join {
            continue;
        }
        if let Some(near) = all.nearest(p[0], p[1], Some(ROAD_WIDTH)) {
            meets.insert(near.road);
        }
    }
    if wider {
        let fit = Fit {
            box_: RoadBox {
                w: draft.width,
                d: draft.depth,
            },
            margin: Some(-0.5),
            greens: Some(draft.greens.clone()),
        };
        let skip = |j: usize| j == road || meets.contains(&j);
        if !clear_of(
            &r.points,
            width,
            roads,
            &all,
            &fit,
            -1,
            -1,
            width / 2.0 + 1.0,
            Some(&skip),
        ) {
            return Err(format!(
                "there is no room for {name} to be {} m wide: another road or a green is too near",
                n(width)
            ));
        }
    }
    let area = if town_kind(kind) {
        r.area
            .map_or_else(|| area_of(draft, &r.points), |a| a as i64)
    } else {
        -1
    };
    let made_road = RoadPlan {
        kind: Some(kind),
        width,
        area: (area >= 0).then_some(area as f64),
        oneway: (way != 0).then_some(way),
        ..r.clone()
    };
    let mut next: Vec<RoadPlan> = roads
        .iter()
        .enumerate()
        .map(|(j, o)| {
            if j == road {
                made_road.clone()
            } else if meets.contains(&j) {
                at_kerb(o, &made_road)
            } else {
                o.clone()
            }
        })
        .collect();
    for &(j, al) in &pieces {
        next[j].oneway = (way != 0).then_some(way * al);
    }
    if kind == RoadKind::Country
        && r.ends.contains(&RoadEnd::Dead)
        && let Some((_, stub)) = longest_court(&next, &[road])
        && stub > COURT + 0.5
    {
        return Err(format!(
            "a country road's dead end reaches {} m at most, and {name} ends {} m past the last road it meets",
            n(COURT),
            n(js::round(stub))
        ));
    }
    if way != had_way {
        let before: HashSet<usize> = cut_off_before(roads).into_iter().collect();
        if !newly_cut_off(Before::CutOff(&before), &next, false).is_empty() {
            return Err(CUT_OFF.into());
        }
    }

    // ---- what is in the way of it wider ----
    let (lots, parking) = if wider {
        in_the_way(draft, t, &[made_road])
    } else {
        (Vec::new(), Vec::new())
    };
    if !clear && !lots.is_empty() {
        let k = lots.len();
        return Err(format!(
            "{k} lot{} in its way",
            if k > 1 { "s are" } else { " is" }
        ));
    }
    let gone: BTreeSet<usize> = lots.iter().copied().collect();
    if !gone.is_empty()
        && let Some(kept) = removal_refused(draft, &gone)
    {
        return Err(format!(
            "{}: it would be in the way",
            kept.trim_end_matches('.')
        ));
    }
    let mut d2 = NeighbourhoodDraft {
        roads: next,
        ..draft.clone()
    };
    if let Some(open) = draft.open.as_ref()
        && !parking.is_empty()
    {
        d2.open = Some(open_without_bays(open, parking));
    }
    Ok(Made::of(remove_lots(&d2, &gone), lots))
}

/// The other pieces of the street road `road` is a piece of (across its bridges), each with whether its points run the
/// way `road`'s do (+1) or against them (-1).
pub fn street_pieces(roads: &[RoadPlan], road: usize) -> Vec<(usize, i8)> {
    let mut out: Vec<(usize, i8)> = Vec::new();
    let mut seen: BTreeSet<usize> = BTreeSet::from([road]);
    let end_of = |o: &RoadPlan, e: usize| if e == 1 { last(o) } else { first(o) };
    let mut walk: Vec<(usize, i8)> = vec![(road, 1)];
    while let Some((nr, al)) = walk.pop() {
        let a = &roads[nr];
        for e in 0..2 {
            if a.ends[e] != RoadEnd::Join {
                continue;
            }
            let p = end_of(a, e);
            for (j, o) in roads.iter().enumerate() {
                if seen.contains(&j)
                    || !(a.bridge.is_some() || o.bridge.is_some())
                    || is_separated(o.kind)
                    || o.kind == Some(RoadKind::Trail)
                {
                    continue;
                }
                let Some(f) = (0..2).find(|&f| {
                    o.ends[f] == RoadEnd::Join
                        && pmath::hypot(end_of(o, f)[0] - p[0], end_of(o, f)[1] - p[1]) < 1.0
                }) else {
                    continue;
                };
                let piece = (j, if e != f { al } else { -al });
                seen.insert(j);
                out.push(piece);
                walk.push(piece);
            }
        }
    }
    out
}

/// Road `o` with each end that joins road `to` in a T begun at its kerb again.
fn at_kerb(o: &RoadPlan, to: &RoadPlan) -> RoadPlan {
    let single = [to.clone()];
    let index = RoadIndex::new(&single);
    let dist = |[x, z]: Pt| index.distance(0, x, z, Some(to.width + ROAD_WIDTH));
    let kerb = if o.kind == Some(RoadKind::Trail) {
        to.width / 2.0 - TRAIL_IN
    } else {
        to.width / 2.0 - SIDEWALK
    };
    let lt = length_of(&to.points);
    let mut pts = o.points.clone();
    let mut changed = false;
    let mut shift = 0.0;
    for e in 0..2 {
        if o.ends[e] != RoadEnd::Join {
            continue;
        }
        let mut line = if e == 1 { pts.clone() } else { reversed(&pts) };
        let end = line[line.len() - 1];
        let s = index.along(0, end[0], end[1]);
        if !(dist(end) <= to.width / 2.0 + ROAD_WIDTH)
            || (to.ends[0] != RoadEnd::Loop && (s < 1.0 || s > lt - 1.0))
        {
            continue;
        }
        let dd = end_dir(&line);
        let mut near = dist(end);
        let mut k = 1;
        while k <= 60 && near > 0.1 {
            let q: Pt = [
                end[0] + dd[0] * k as f64 * 0.5,
                end[1] + dd[1] * k as f64 * 0.5,
            ];
            let nq = dist(q);
            if !(nq < near) {
                break;
            }
            line.push(q);
            near = nq;
            k += 1;
        }
        while line.len() > 2 && dist(line[line.len() - 2]) < kerb {
            line.pop();
        }
        if dist(line[line.len() - 1]) < kerb - 0.01 {
            let (a, b) = (line[line.len() - 2], line[line.len() - 1]);
            let (da, db) = (dist(a), dist(b));
            let f = if da > db {
                (da - kerb) / (da - db)
            } else {
                1.0
            };
            let li = line.len() - 1;
            line[li] = [a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f];
        }
        let rounded: Vec<Pt> = line.iter().map(|&[x, z]| [r2(x), r2(z)]).collect();
        if e == 0 {
            shift = length_of(&rounded) - length_of(&pts);
        }
        pts = if e == 1 { rounded } else { reversed(&rounded) };
        changed = true;
    }
    if !changed {
        return o.clone();
    }
    if shift == 0.0 {
        return RoadPlan {
            points: pts,
            ..o.clone()
        };
    }
    let by = |[a, b]: [f64; 2]| [a + shift, b + shift];
    RoadPlan {
        points: pts,
        bridge: o.bridge.map(by),
        bridges: o
            .bridges
            .as_ref()
            .map(|v| v.iter().map(|&x| by(x)).collect()),
        raised: o
            .raised
            .as_ref()
            .map(|v| v.iter().map(|&x| by(x)).collect()),
        crosses: o.crosses.as_ref().map(|v| {
            v.iter()
                .map(|c| client_base::protocol_town::RoadCrossing {
                    road: c.road,
                    s: c.s + shift,
                })
                .collect()
        }),
        ..o.clone()
    }
}

/// A line's wet stretches as the crossings bridged: those closer than `ONE_CROSSING` m one.
pub fn crossings_of(spans: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = Vec::new();
    for s in spans {
        match out.last_mut() {
            Some(last) if s[0] - last[1] < ONE_CROSSING => last[1] = s[1],
            _ => out.push(*s),
        }
    }
    out
}

const TRAIL_IN: f64 = 0.5;
const TRAIL_LEAST: f64 = 4.0;
const TRAIL_STEP: f64 = 0.25;

/// `roads` with each footpath that the roads `made` run over cut there (see the TS's `cutTrails`).
pub fn cut_trails(
    roads: &[RoadPlan],
    made: &[usize],
    outdoor: &[Rect],
    taken: &mut Names,
) -> Vec<RoadPlan> {
    let streets: Vec<RoadPlan> = made
        .iter()
        .map(|&i| roads[i].clone())
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .collect();
    if streets.is_empty() {
        return roads.to_vec();
    }
    let index = RoadIndex::new(&streets);
    let reach = streets
        .iter()
        .fold(f64::NEG_INFINITY, |a, r| a.max(r.width))
        / 2.0;
    let mut out = roads.to_vec();
    for (j, r) in roads.iter().enumerate() {
        if r.kind != Some(RoadKind::Trail) || made.contains(&j) || r.points.len() < 2 {
            continue;
        }
        let ls = lengths(&r.points);
        let l = ls[ls.len() - 1];
        // Where along it a street runs over it, and whether on a deck.
        struct Run {
            from: f64,
            to: f64,
            deck: bool,
            closest: f64,
        }
        let mut runs: Vec<Run> = Vec::new();
        let mut s = 0.0;
        while s <= l + 1e-6 {
            let p = point_at(&r.points, s.min(l), &ls).p;
            let mut hit: Option<(f64, bool)> = None;
            for (k, m) in index.around(p[0], p[1], reach) {
                let st = &streets[k];
                if m.dist >= st.width / 2.0 - TRAIL_IN || hit.is_some_and(|h| h.0 <= m.dist) {
                    continue;
                }
                hit = Some((
                    m.dist,
                    st.bridge.is_some_and(|b| m.s >= b[0] && m.s <= b[1]),
                ));
            }
            if let Some((hd, deck)) = hit {
                match runs.last_mut() {
                    Some(last) if s - last.to <= TRAIL_STEP * 1.5 => {
                        last.to = s;
                        if hd < last.closest {
                            last.closest = hd;
                            last.deck = deck;
                        }
                    }
                    _ => runs.push(Run {
                        from: s,
                        to: s,
                        deck,
                        closest: hd,
                    }),
                }
            }
            s += TRAIL_STEP;
        }
        let cuts: Vec<&Run> = runs.iter().filter(|c| !c.deck).collect();
        if cuts.is_empty() {
            continue;
        }
        let end = last(r);
        let at_place = outdoor.iter().any(|q| off_rect(q, end) <= TRAIL_END);
        let mut bounds: Vec<[f64; 2]> = Vec::new();
        let mut from = 0.0;
        for c in &cuts {
            bounds.push([from, (c.from - TRAIL_STEP).max(0.0)]);
            from = l.min(c.to + TRAIL_STEP);
        }
        bounds.push([from, l]);
        let nb = bounds.len();
        let pieces: Vec<(f64, f64, usize)> = bounds
            .iter()
            .enumerate()
            .map(|(k, &[a, b])| (a, b, k))
            .filter(|&(a, b, _)| b - a >= TRAIL_LEAST || (b >= l - 1e-6 && b > a && at_place))
            .collect();
        if pieces.is_empty() {
            continue;
        }
        let cut: Vec<RoadPlan> = pieces
            .iter()
            .map(|&(a, b, k)| RoadPlan {
                points: trail_between(&r.points, a, b, &ls),
                ends: [
                    if k == 0 { r.ends[0] } else { RoadEnd::Join },
                    if k == nb - 1 {
                        r.ends[1]
                    } else {
                        RoadEnd::Join
                    },
                ],
                ..r.clone()
            })
            .collect();
        let last_at = cut.len() - 1;
        out[j] = cut[last_at].clone();
        let mut k = 2;
        let base = r.name.clone().unwrap_or_else(|| "Footpath".into());
        for (pi, piece) in cut.into_iter().enumerate() {
            if pi == last_at {
                continue;
            }
            while taken.has(&format!("{base} {k}")) {
                k += 1;
            }
            let name = format!("{base} {k}");
            taken.add(&name);
            out.push(RoadPlan {
                name: Some(name),
                ..piece
            });
        }
    }
    out
}

/// The points of a footpath between arc lengths `a` and `b`, rounded as a drawn road's are.
fn trail_between(pts: &[Pt], a: f64, b: f64, ls: &[f64]) -> Vec<Pt> {
    let mut out = vec![point_at(pts, a, ls).p];
    for i in 0..pts.len() {
        if ls[i] > a + 0.01 && ls[i] < b - 0.01 {
            out.push(pts[i]);
        }
    }
    out.push(point_at(pts, b, ls).p);
    out.into_iter().map(|[x, z]| [r2(x), r2(z)]).collect()
}

/// What removing a road takes with it (`what_goes`).
#[derive(Clone, Debug, PartialEq)]
pub struct Goes {
    pub roads: Vec<usize>,
    pub bridges: Vec<usize>,
    pub streets: Vec<usize>,
    pub lots: Vec<usize>,
    pub parking: Vec<usize>,
}

/// What removing road `road` from `draft` takes with it, or why it may not go (see the TS's `whatGoes`).
pub fn what_goes(draft: &NeighbourhoodDraft, t: &Templates, road: i64) -> Result<Goes, String> {
    let roads = &draft.roads;
    if road < 0 || road as usize >= roads.len() {
        return Err("there is no such road".into());
    }
    let road = road as usize;
    // (The motorway goes whole.)
    let start = motorway_of(roads, road);
    let named = if start.len() > 1 {
        "the motorway".to_string()
    } else {
        roads[road].name.clone().unwrap_or_else(|| "it".into())
    };
    let start_set: BTreeSet<usize> = start.iter().copied().collect();
    let nets = networks(roads, &start_set);
    let leaves: BTreeSet<usize> = (0..roads.len())
        .filter_map(|i| nets[i].filter(|_| roads[i].ends.contains(&RoadEnd::Out)))
        .collect();
    if leaves.is_empty() {
        return Err(format!(
            "without {named} no road would lead out of the world"
        ));
    }
    if leaves.len() > 1 {
        return Err(format!("without {named} the roads would be cut in two"));
    }
    let mut gone: BTreeSet<usize> = start_set.clone();
    gone.extend((0..roads.len()).filter(|&i| nets[i].is_some_and(|n| !leaves.contains(&n))));
    // A bridge it leaves ending in a dead end goes too, and so on.
    let mut bridges: Vec<usize> = Vec::new();
    let mut left = without_roads(roads, &gone);
    loop {
        let dangling: Vec<usize> = left
            .ended
            .iter()
            .filter(|&&i| {
                left.roads[i].bridge.is_some() && left.roads[i].ends.contains(&RoadEnd::Dead)
            })
            .map(|&i| left.from[i])
            .collect();
        if dangling.is_empty() {
            break;
        }
        for i in dangling {
            gone.insert(i);
            bridges.push(i);
        }
        left = without_roads(roads, &gone);
    }
    let bridge_ends: Vec<Pt> = bridges
        .iter()
        .flat_map(|&i| [first(&roads[i]), last(&roads[i])])
        .collect();
    let at_bridge = |r: &RoadPlan| {
        r.ends.iter().enumerate().any(|(k, &e)| {
            let p = if k == 1 { last(r) } else { first(r) };
            e == RoadEnd::Dead
                && bridge_ends
                    .iter()
                    .any(|&[x, z]| pmath::hypot(x - p[0], z - p[1]) <= r.width / 2.0 + 1.0)
        })
    };
    let mut streets: Vec<usize> = Vec::new();
    for &i in &left.ended {
        let r = &left.roads[i];
        if r.kind != Some(RoadKind::Country) || r.bridge.is_some() {
            continue;
        }
        let Some((_, stub)) = longest_court(&left.roads, &[i]) else {
            continue;
        };
        if stub <= COURT + 0.5 {
            continue;
        }
        if !at_bridge(r) {
            return Err(format!(
                "without {named}, {} would end {} m past the last road it meets (a dead end reaches {} m at most)",
                r.name.as_deref().unwrap_or("a road"),
                n(js::round(stub)),
                n(COURT)
            ));
        }
        streets.push(left.from[i]);
    }
    let open = draft.open.as_ref();
    let rects: Vec<Rect> = draft.slots.iter().map(|s| plot_rect(t, s)).collect();
    let facing: Vec<f64> = draft.slots.iter().map(|s| s.facing as u8 as f64).collect();
    let entries = surface_plots(&SurfaceWorld {
        plots: rects.iter().map(|r| [r.x, r.z, r.w, r.d]).collect(),
        roads,
        paths: &[],
        facing: Some(&facing),
        slope: None,
        junctions: &[],
    });
    let trail_ends: Vec<Pt> = gone
        .iter()
        .filter(|&&i| roads[i].kind == Some(RoadKind::Trail))
        .flat_map(|&i| [first(&roads[i]), last(&roads[i])])
        .collect();
    let lots: Vec<usize> = draft
        .slots
        .iter()
        .enumerate()
        .filter(|(k, s)| {
            entries[*k].entry.is_some_and(|e| gone.contains(&e.road))
                || (s.kind == SlotKind::Outdoor
                    && trail_ends
                        .iter()
                        .any(|&p| off_rect(&rects[*k], p) < TRAIL_END))
        })
        .map(|(_, s)| s.index as usize)
        .collect();
    if let Some(kept) = removal_refused(draft, &lots.iter().copied().collect()) {
        return Err(format!(
            "{}: without {named} it would go",
            kept.trim_end_matches('.')
        ));
    }
    let index = RoadIndex::new(roads);
    let parking = open.map_or(Vec::new(), |o| {
        let bays: Vec<usize> = o
            .parking
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                index
                    .nearest(p.x, p.z, Some(ROAD_WIDTH / 2.0 + 6.0))
                    .is_some_and(|nr| gone.contains(&nr.road))
            })
            .map(|(i, _)| i)
            .collect();
        whole_parks(&o.parking, bays)
    });
    bridges.sort();
    streets.sort();
    Ok(Goes {
        roads: gone.into_iter().collect(),
        bridges,
        streets,
        lots,
        parking,
    })
}

/// The roads that go with road `road`: the motorway whole if it is one of them, else the road alone.
pub fn motorway_of(roads: &[RoadPlan], road: usize) -> Vec<usize> {
    if roads.get(road).is_some_and(|r| is_separated(r.kind)) {
        (0..roads.len())
            .filter(|&i| is_separated(roads[i].kind))
            .collect()
    } else {
        vec![road]
    }
}

/// `without_roads`' answer.
struct Without {
    roads: Vec<RoadPlan>,
    ended: Vec<usize>,
    from: Vec<usize>,
}

/// `roads` without those in `gone`; a join left with nothing to join is a dead end.
fn without_roads(roads: &[RoadPlan], gone: &BTreeSet<usize>) -> Without {
    let from: Vec<usize> = (0..roads.len()).filter(|i| !gone.contains(i)).collect();
    let flat: BTreeSet<usize> = from
        .iter()
        .copied()
        .filter(|&i| {
            roads[i].crosses.as_ref().is_some_and(|c| {
                c.iter().any(|c| {
                    gone.contains(&(c.road as usize)) && is_separated(roads[c.road as usize].kind)
                })
            })
        })
        .collect();
    let kept = with_crosses(
        from.iter()
            .map(|&i| {
                if flat.contains(&i) {
                    RoadPlan {
                        raised: None,
                        ..roads[i].clone()
                    }
                } else {
                    roads[i].clone()
                }
            })
            .collect(),
        &from,
    );
    let mut ended = Vec::new();
    let left: Vec<RoadPlan> = kept
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let mut ends = r.ends;
            for (k, e) in ends.iter_mut().enumerate() {
                if *e != RoadEnd::Join {
                    continue;
                }
                let p = if k == 1 { last(r) } else { first(r) };
                if !kept.iter().enumerate().any(|(j, o)| {
                    j != i
                        && nearest(&o.points, p[0], p[1], None).dist
                            <= o.width.max(r.width) / 2.0 + 1.0
                }) {
                    *e = RoadEnd::Dead;
                }
            }
            if ends == r.ends {
                return r.clone();
            }
            ended.push(i);
            RoadPlan { ends, ..r.clone() }
        })
        .collect();
    Without {
        roads: left,
        ended,
        from,
    }
}

/// `draft` without road `road`, its lots and parking, and any road it leaves joined to nothing (see the TS's
/// `removeRoad`).
pub fn remove_road(draft: &NeighbourhoodDraft, t: &Templates, road: i64) -> Edited {
    let goes = what_goes(draft, t, road)?;
    let made_set: BTreeSet<usize> = goes.streets.iter().copied().collect();
    let gone: BTreeSet<usize> = goes.roads.iter().copied().collect();
    let Without {
        roads: left, from, ..
    } = without_roads(&draft.roads, &gone);
    let roads: Vec<RoadPlan> = left
        .into_iter()
        .enumerate()
        .map(|(i, r)| {
            if made_set.contains(&from[i]) {
                RoadPlan {
                    area: None,
                    kind: Some(RoadKind::Street),
                    ..r
                }
            } else {
                r
            }
        })
        .collect();
    let mut next = NeighbourhoodDraft {
        roads,
        ..draft.clone()
    };
    if let Some(open) = draft.open.as_ref() {
        let (w, d) = (draft.width, draft.depth);
        let mut water = open.water.clone();
        let bridges: Vec<usize> = goes
            .roads
            .iter()
            .copied()
            .filter(|&i| draft.roads[i].bridge.is_some())
            .collect();
        if !bridges.is_empty() {
            let lakes: Vec<&Vec<Pt>> = open
                .zones
                .iter()
                .filter(|z| z.kind == client_base::protocol_town::ZoneKind::Water)
                .map(|z| &z.poly)
                .collect();
            let wet_at = |x: f64, z: f64| lakes.iter().any(|poly| inside(poly, x, z));
            let mut walk = unrle(&water, (w * d) as usize);
            for i in bridges {
                walk = without_deck(&draft.roads[i], &walk, &wet_at, w, d);
            }
            water = rle(&walk);
        }
        let mut o = open_without_bays(open, goes.parking.iter().copied());
        o.water = water;
        next.open = Some(o);
    }
    let lots: BTreeSet<usize> = goes.lots.iter().copied().collect();
    Ok(Made::of(
        without_empty_areas(&remove_lots(&next, &lots)),
        goes.lots,
    ))
}

/// The motorway's own name, as its card shows it; empty if `roads` has no motorway.
pub fn motorway_name(roads: &[RoadPlan]) -> String {
    let names: Vec<Vec<&str>> = roads
        .iter()
        .filter(|r| r.kind == Some(RoadKind::Motorway))
        .filter_map(|r| r.name.as_deref())
        .map(|x| x.split(' ').collect())
        .collect();
    if names.is_empty() {
        return String::new();
    }
    if names.len() == 1 {
        let whole = names[0].join(" ");
        for way in ["North", "South", "East", "West"] {
            if let Some(rest) = whole.strip_suffix(&format!(" {way}bound")) {
                return rest.to_string();
            }
        }
        return whole;
    }
    let mut k = 0;
    while k < names[0].len() && names.iter().all(|w| w.get(k) == Some(&names[0][k])) {
        k += 1;
    }
    names[0][..k].join(" ")
}

/// `roads` with the motorway called `wanted`.
fn motorway_renamed(roads: &[RoadPlan], old: &str, wanted: &str) -> Vec<RoadPlan> {
    roads
        .iter()
        .map(|r| {
            let Some(name) = r
                .name
                .as_deref()
                .filter(|_| is_separated(r.kind) && !old.is_empty())
            else {
                return r.clone();
            };
            if name == old {
                return RoadPlan {
                    name: Some(wanted.into()),
                    ..r.clone()
                };
            }
            match name.strip_prefix(&format!("{old} ")) {
                Some(rest) => RoadPlan {
                    name: Some(format!("{wanted} {rest}")),
                    ..r.clone()
                },
                None => r.clone(),
            }
        })
        .collect()
}

/// `draft` with `what` called `name` (spaces tidied) (see the TS's `rename`).
pub fn rename(draft: &NeighbourhoodDraft, what: Named, name: &str) -> Edited {
    let wanted = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if wanted.is_empty() {
        return Err("a name needs a letter or two".into());
    }
    if wanted.encode_utf16().count() > 40 {
        return Err("a name is 40 letters at most".into());
    }
    let open = draft.open.as_ref();
    let areas = open.map(|o| o.areas.as_slice()).unwrap_or(&[]);
    let places = open.and_then(|o| o.places.as_deref()).unwrap_or(&[]);
    let town = matches!(what, Named::Town | Named::Area(0));
    let old: Option<String> = if town {
        Some(draft.name.clone())
    } else {
        match what {
            Named::Road(r) => draft.roads.get(r).and_then(|x| x.name.clone()),
            Named::Place(p) => places.get(p).map(|x| x.name.clone()),
            Named::Area(a) => areas.get(a).map(|x| x.name.clone()),
            Named::Town => None,
        }
    };
    if old.is_none() && !matches!(what, Named::Road(r) if r < draft.roads.len()) {
        return Err("there is nothing there to name".into());
    }
    let was = match what {
        Named::Road(r) if is_separated(draft.roads[r].kind) => motorway_name(&draft.roads),
        _ => String::new(),
    };
    if !was.is_empty() {
        if wanted == was {
            return made(draft.clone());
        }
        let roads = motorway_renamed(&draft.roads, &was, &wanted);
        let mut others = Names::default();
        others.add(&draft.name);
        for r in draft.roads.iter().filter(|r| !is_separated(r.kind)) {
            others.add(r.name.as_deref().unwrap_or(""));
        }
        for p in places {
            others.add(&p.name);
        }
        for a in areas {
            others.add(&a.name);
        }
        let mut list = vec![wanted.clone()];
        list.extend(
            roads
                .iter()
                .filter(|r| is_separated(r.kind))
                .map(|r| r.name.clone().unwrap_or_default()),
        );
        if let Some(clash) = list.iter().find(|x| others.has(x)) {
            return Err(format!("{clash} is taken"));
        }
        return made(NeighbourhoodDraft {
            roads,
            ..draft.clone()
        });
    }
    if old.as_deref() == Some(wanted.as_str()) {
        return made(draft.clone());
    }
    if names_in(draft).has(&wanted) {
        return Err(format!("{wanted} is taken"));
    }
    if let Named::Road(road) = what {
        let mut next = draft.clone();
        next.roads[road].name = Some(wanted.clone());
        if let Some(old) = old.filter(|o| !o.is_empty()) {
            let tail = format!(" {old}");
            for s in next.slots.iter_mut() {
                if let Some(head) = s.name.strip_suffix(&tail)
                    && !head.is_empty()
                    && head.bytes().all(|b| b.is_ascii_digit())
                {
                    s.name = format!("{head} {wanted}");
                }
            }
        }
        return made(next);
    }
    let Some(open) = open else {
        return made(NeighbourhoodDraft {
            name: wanted,
            ..draft.clone()
        });
    };
    if let Named::Place(p) = what {
        let place = &places[p];
        let mut next = draft.clone();
        for s in next.slots.iter_mut() {
            if s.index == place.plot && Some(&s.name) == old.as_ref() {
                s.name = wanted.clone();
            }
        }
        let o = next.open.as_mut().unwrap();
        o.places.as_mut().unwrap()[p].name = wanted;
        return made(next);
    }
    let k = match what {
        Named::Area(a) if !town => a,
        _ => 0,
    };
    let mut o = open.clone();
    o.areas[k].name = wanted.clone();
    let mut next = NeighbourhoodDraft {
        open: Some(o),
        ..draft.clone()
    };
    if town {
        next.name = wanted;
    }
    made(next)
}
