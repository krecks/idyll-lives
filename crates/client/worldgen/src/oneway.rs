//! One-way pairs and strong connection: a port of web/src/game/oneway.ts (W0-037).
//!
//! Whether one-way roads leave every car road reachable: from anywhere a car drives, a car can get anywhere else and
//! back. The generator's one-way pairs and the editor's one-way streets are kept only where this holds.
//!
//! The roads as a car sees them: a stop at each road's ends and wherever another road's end meets it (as the sim joins
//! them: an end within half the wider road's width and a metre of the other's middle; a motorway only by its ramps'
//! ends; and where two cross on the level, not over or under each other: `crosses`, a deck), a stretch between each
//! two stops, driven both ways or, on a one-way road (`oneway_of`), its one way. A ring's ends are one stop. Every way
//! out of the world is one place, the world beyond it: a car leaves by one and comes back by another (the motorway's
//! carriageways only reach the town so).
//!
//! The generator gives a few pairs of streets in a town's or a city's dense middle opposite ways (`one_way_pairs`), each
//! pair only if this still holds; the town's check (`townCheck.ts`), the editor's Street tool and its problems ask the
//! same.

use std::collections::{HashMap, HashSet};

use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{RoadCrossing, RoadKind};
use client_base::road_kinds::{ROAD_KIND, is_separated, kind_info, oneway_of};

use crate::roads_basics::{Box, Pt, RoadEnd, RoadPlan, SIDEWALK, lengths, point_at};
use crate::roads_index::{Around, RoadIndex, deck_spans, in_spans, passes_over};
use crate::roads_query::nearest;
use crate::roads_shapes::{Fit, clear_of};

/// Two car roads cross on the level where a point of one comes this near the other's middle (m; their points about a metre apart).
const CROSS: f64 = 0.75;

/// Whether from every car road a car can reach every other and come back (see the top of this file; `within`, as `cut_off_roads`).
pub fn strongly_connected(roads: &[RoadPlan], within: bool) -> bool {
    cut_off_roads(
        roads,
        CutOffAsk {
            within,
            index: None,
        },
    )
    .is_empty()
}

/// What `cut_off_roads` asks: `within`, by the roads alone (see there); `index`, the roads' own (`RoadIndex`) if made already.
#[derive(Clone, Copy, Default)]
pub struct CutOffAsk<'a, 'b> {
    pub within: bool,
    pub index: Option<&'a RoadIndex<'b>>,
}

/// The car roads (indices) a car can't both reach from the world beyond its ways out and get back from (with no way
/// out, from the first car road): some stretch of each one-way-only, or off on its own. `within`: by the roads alone,
/// no way round through the world beyond (a trip in town keeps to its roads: the simulation's own check, sim-core
/// `Graph::strongly_connected`), from the first road a car comes onto the roads by; the motorway and its ramps not
/// asked about (no car comes onto the roads there), only driven along.
pub fn cut_off_roads(roads: &[RoadPlan], ask: CutOffAsk) -> Vec<usize> {
    match network_of(roads, ask.within, ask.index) {
        Some(net) => cut_off(&net, roads, &|r| oneway_of(r.kind, r.oneway)),
        None => Vec::new(),
    }
}

/// What `cut_off_roads` gives as if every road were driven both ways: what is cut off by no one-way road.
pub fn cut_off_any_way(roads: &[RoadPlan], ask: CutOffAsk) -> Vec<usize> {
    match network_of(roads, ask.within, ask.index) {
        Some(net) => cut_off(&net, roads, &|_| 0),
        None => Vec::new(),
    }
}

/// What the one-way roads alone cut off (`cut_off_roads`, less what is cut off whichever way the roads go: `cut_off_any_way`), the roads as a car sees them made once.
pub fn one_way_cut(roads: &[RoadPlan], ask: CutOffAsk) -> Vec<usize> {
    let Some(net) = network_of(roads, ask.within, ask.index) else {
        return Vec::new();
    };
    let anyway: HashSet<usize> = cut_off(&net, roads, &|_| 0).into_iter().collect();
    cut_off(&net, roads, &|r| oneway_of(r.kind, r.oneway))
        .into_iter()
        .filter(|i| !anyway.contains(i))
        .collect()
}

/// What `newly_cut_off` is given as the roads before: their cut off given as a set, else the roads (the cut off worked out).
pub enum Before<'a> {
    Roads(&'a [RoadPlan]),
    CutOff(&'a HashSet<usize>),
}

/// What `after` cuts off (`cut_off_roads`) that `before` doesn't (its cut off given, else worked out): by index, as `after` numbers its roads.
pub fn newly_cut_off(before: Before, after: &[RoadPlan], within: bool) -> Vec<usize> {
    let ask = CutOffAsk {
        within,
        index: None,
    };
    let worked;
    let had = match before {
        Before::CutOff(set) => set,
        Before::Roads(roads) => {
            worked = cut_off_roads(roads, ask)
                .into_iter()
                .collect::<HashSet<usize>>();
            &worked
        }
    };
    cut_off_roads(after, ask)
        .into_iter()
        .filter(|i| !had.contains(i))
        .collect()
}

/// The roads (indices, with where each comes nearest) end `e` of road `i` meets as the simulation joins them: an end
/// within half the wider road's width and a metre of the other's middle. Looked for within `reach` m (`index` over
/// `roads`).
pub fn end_meets(
    roads: &[RoadPlan],
    index: &RoadIndex,
    i: usize,
    e: usize,
    reach: f64,
) -> Vec<(usize, Around)> {
    let r = &roads[i];
    let [x, z] = if e == 1 {
        r.points[r.points.len() - 1]
    } else {
        r.points[0]
    };
    index
        .around(x, z, reach)
        .into_iter()
        .filter(|(j, m)| *j != i && m.dist <= f64::max(r.width, roads[*j].width) / 2.0 + 1.0)
        .collect()
}

/// The roads as a car sees them (see the top of this file), before which way each is driven: the car roads, each one's stops and the stops made one place.
struct Network {
    within: bool,
    /// The car roads (indices), and per road its stops (arc lengths) and their ids (`root`: the place each is; 0, the world beyond).
    cars: Vec<usize>,
    stops: Vec<Vec<f64>>,
    ids: Vec<Vec<usize>>,
    /// Per id, the place it is (`find`).
    root: Vec<usize>,
}

impl Network {
    fn find(&self, id: usize) -> usize {
        self.root[id]
    }
}

/// Each road's stops and the stops one place (union-find over the ids). Node 0: the world beyond.
struct Stops {
    stops: Vec<Vec<f64>>,
    ids: Vec<Vec<usize>>,
    parent: Vec<usize>,
}

impl Stops {
    fn find(&mut self, a: usize) -> usize {
        let mut r = a;
        while self.parent[r] != r {
            r = self.parent[r];
        }
        let mut c = a;
        while self.parent[c] != r {
            let n = self.parent[c];
            self.parent[c] = r;
            c = n;
        }
        r
    }

    fn join(&mut self, a: usize, b: usize) {
        let (ra, rb) = (self.find(a), self.find(b));
        self.parent[ra] = rb;
    }

    fn stop_at(&mut self, i: usize, s: f64) -> usize {
        if let Some(k) = self.stops[i].iter().position(|q| (q - s).abs() < 0.5) {
            return self.ids[i][k];
        }
        self.stops[i].push(s);
        let id = self.parent.len();
        self.parent.push(id);
        self.ids[i].push(id);
        id
    }
}

#[derive(Clone, Copy)]
struct Hit {
    j: usize,
    s: f64,
    t: f64,
    dist: f64,
}

/// `roads` as a car sees them (`Network`; `within`: no way out joined to the world beyond, as `cut_off_roads`; `given`, their index if made); None with no car road.
fn network_of(roads: &[RoadPlan], within: bool, given: Option<&RoadIndex>) -> Option<Network> {
    let cars: Vec<usize> = roads
        .iter()
        .enumerate()
        .filter(|(_, r)| kind_info(r.kind).lanes_each_way > 0.0 && r.points.len() >= 2)
        .map(|(i, _)| i)
        .collect();
    if cars.is_empty() {
        return None;
    }
    let is_car: HashSet<usize> = cars.iter().copied().collect();
    let own;
    let index = match given {
        Some(g) => g,
        None => {
            own = RoadIndex::new(roads);
            &own
        }
    };
    let widest = cars.iter().fold(0.0_f64, |m, &i| m.max(roads[i].width));
    let lens: Vec<Vec<f64>> = roads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if is_car.contains(&i) {
                lengths(&r.points)
            } else {
                Vec::new()
            }
        })
        .collect();
    let decks: Vec<Vec<[f64; 2]>> = roads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if is_car.contains(&i) {
                deck_spans(r)
            } else {
                Vec::new()
            }
        })
        .collect();
    // Each road's stops (arc lengths), and the stops one place (union-find over `node` ids). Node 0: the world beyond.
    let mut st = Stops {
        stops: roads.iter().map(|_| Vec::new()).collect(),
        ids: roads.iter().map(|_| Vec::new()).collect(),
        parent: vec![0],
    };
    // (A motorway meets only its ramps: what passes under or beside it joins it nowhere.)
    let meets = |a: &RoadPlan, b: &RoadPlan| {
        if a.kind == Some(RoadKind::Motorway) {
            b.kind == Some(RoadKind::Ramp)
        } else if b.kind == Some(RoadKind::Motorway) {
            a.kind == Some(RoadKind::Ramp)
        } else {
            true
        }
    };
    for &i in &cars {
        let r = &roads[i];
        let big_l = lens[i][lens[i].len() - 1];
        let ends = [st.stop_at(i, 0.0), st.stop_at(i, big_l)];
        if r.ends[0] == RoadEnd::Loop || r.ends[1] == RoadEnd::Loop {
            st.join(ends[0], ends[1]);
        }
        for e in 0..2usize {
            if r.ends[e] == RoadEnd::Out && !within {
                st.join(ends[e], 0);
            }
            let [x, z] = if e == 1 {
                r.points[r.points.len() - 1]
            } else {
                r.points[0]
            };
            for (j, _) in end_meets(roads, index, i, e, widest / 2.0 + 1.0) {
                if !is_car.contains(&j) || !meets(r, &roads[j]) {
                    continue;
                }
                let at = st.stop_at(j, nearest(&roads[j].points, x, z, Some(&lens[j])).s);
                st.join(ends[e], at);
            }
        }
        // (Where it crosses another car road on the level: a crossroads, at the point of it nearest the other's middle;
        // not where either passes over or under the other, `crosses`, or is on a deck.)
        let mut run: Option<Hit> = None;
        for (k, &[x, z]) in r.points.iter().enumerate() {
            let mut hit: Option<Hit> = None;
            for (j, m) in index.around(x, z, CROSS) {
                if j <= i
                    || !is_car.contains(&j)
                    || m.dist > CROSS
                    || !meets(r, &roads[j])
                    || passes_over(roads, i, j)
                    || in_spans(&decks[i], lens[i][k], 0.0)
                    || in_spans(&decks[j], m.s, 0.0)
                {
                    continue;
                }
                if hit.is_none_or(|h| m.dist < h.dist) {
                    hit = Some(Hit {
                        j,
                        s: lens[i][k],
                        t: m.s,
                        dist: m.dist,
                    });
                }
            }
            if let Some(ru) = run
                && hit.is_none_or(|h| h.j != ru.j)
            {
                let (a, b) = (st.stop_at(i, ru.s), st.stop_at(ru.j, ru.t));
                st.join(a, b);
                run = None;
            }
            if let Some(h) = hit
                && run.is_none_or(|ru| h.dist < ru.dist)
            {
                run = Some(h);
            }
        }
        if let Some(ru) = run {
            let (a, b) = (st.stop_at(i, ru.s), st.stop_at(ru.j, ru.t));
            st.join(a, b);
        }
    }
    let root = (0..st.parent.len()).map(|a| st.find(a)).collect();
    Some(Network {
        within,
        cars,
        stops: st.stops,
        ids: st.ids,
        root,
    })
}

/// What network `net` (of `roads`) cuts off (`cut_off_roads`), each car road driven the way `way` says (+1 along its points, -1 against them, 0 both).
fn cut_off(net: &Network, roads: &[RoadPlan], way: &dyn Fn(&RoadPlan) -> i8) -> Vec<usize> {
    let Network {
        within,
        cars,
        stops,
        ids,
        ..
    } = net;
    // The stretches between each road's stops, each way it is driven.
    let n = net.root.len();
    let mut next: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut back: Vec<Vec<usize>> = vec![Vec::new(); n];
    let mut edge = |a: usize, b: usize| {
        let (a, b) = (net.find(a), net.find(b));
        if a == b {
            return;
        }
        next[a].push(b);
        back[b].push(a);
    };
    for &i in cars {
        let w = way(&roads[i]);
        let mut order: Vec<(f64, usize)> = stops[i]
            .iter()
            .enumerate()
            .map(|(k, &s)| (s, ids[i][k]))
            .collect();
        order.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
        for k in 0..order.len().saturating_sub(1) {
            if w >= 0 {
                edge(order[k].1, order[k + 1].1);
            }
            if w <= 0 {
                edge(order[k + 1].1, order[k].1);
            }
        }
    }
    // (Within: the motorway and its ramps aren't asked about.)
    let asked: Vec<usize> = if *within {
        cars.iter()
            .copied()
            .filter(|&i| !is_separated(roads[i].kind))
            .collect()
    } else {
        cars.clone()
    };
    if asked.is_empty() {
        return Vec::new();
    }
    let out = !*within && cars.iter().any(|&i| roads[i].ends.contains(&RoadEnd::Out));
    let root = net.find(if out { 0 } else { ids[asked[0]][0] });
    let reach = |from: usize, ways: &Vec<Vec<usize>>| {
        let mut seen: HashSet<usize> = HashSet::from([from]);
        let mut todo = vec![from];
        while let Some(a) = todo.pop() {
            for &b in &ways[a] {
                if seen.insert(b) {
                    todo.push(b);
                }
            }
        }
        seen
    };
    let (ahead, behind) = (reach(root, &next), reach(root, &back));
    asked
        .into_iter()
        .filter(|&i| {
            ids[i]
                .iter()
                .any(|&id| !ahead.contains(&net.find(id)) || !behind.contains(&net.find(id)))
        })
        .collect()
}

/// One-way pairs: their streets this far apart (m, middle to middle) along where they run side by side, ...
const PAIR_APART: [f64; 2] = [30.0, 80.0];
/// ... side by side for this share of the shorter at least, and this long (m), ...
const PAIR_ALONG: f64 = 0.6;
const PAIR_LEAST: f64 = 40.0;
/// ... within this of each other's way (radians), ...
const PAIR_TURN: f64 = (25.0 * std::f64::consts::PI) / 180.0;
/// ... both reaching within this (m) of the town's dense middle (its high street's), ...
const PAIR_REACH: f64 = 120.0;
/// ... neither shorter than this (m).
const PAIR_SHORTEST: f64 = 50.0;

/// Whether road `r` may be made one-way: a town's street or lane, both its ends joined (no dead end, no way out, not a ring or a roundabout), on land (no bridge), long enough.
fn one_wayable(r: &RoadPlan) -> bool {
    let kind = r.kind.unwrap_or(RoadKind::Street);
    if kind != RoadKind::Street && kind != RoadKind::Lane {
        return false;
    }
    if r.ends[0] != RoadEnd::Join
        || r.ends[1] != RoadEnd::Join
        || r.island.as_deref().is_some_and(|s| !s.is_empty())
        || r.bridge.is_some()
        || r.bridges.as_ref().is_some_and(|b| !b.is_empty())
        || oneway_of(r.kind, r.oneway) != 0
    {
        return false;
    }
    let (a, b) = (r.points[0], r.points[r.points.len() - 1]);
    if pmath::hypot(a[0] - b[0], a[1] - b[1]) < 0.5 {
        return false;
    }
    lengths(&r.points).last().copied().unwrap() >= PAIR_SHORTEST
}

/// How roads `a` and `b` run side by side: the length (m along `a`) where they are `PAIR_APART` apart and run the same way or opposite (`same`: the same way, by the most).
fn alongside(a: &RoadPlan, b: &RoadPlan) -> (f64, bool) {
    let ls = lengths(&a.points);
    let big_l = ls[ls.len() - 1];
    let lb = lengths(&b.points);
    let (mut along, mut dots) = (0.0, 0.0);
    let step = 4.0;
    let mut s = 0.0;
    while s < big_l {
        let here = point_at(&a.points, s, &ls);
        let (p, t) = (here.p, here.t);
        let near = nearest(&b.points, p[0], p[1], Some(&lb));
        if near.dist < PAIR_APART[0] || near.dist > PAIR_APART[1] {
            s += step;
            continue;
        }
        let tb = point_at(&b.points, near.s, &lb).t;
        let dot = t[0] * tb[0] + t[1] * tb[1];
        if dot.abs() < pmath::cos(PAIR_TURN) {
            s += step;
            continue;
        }
        along += step;
        dots += dot;
        s += step;
    }
    (along, dots >= 0.0)
}

/// `roads` with road `i` made wider than its `was` m: each road joining it in a T begun at its new kerb again (as `roads.ts`
/// `trimJoins` begins one; what it keeps by arc length, its decks and crossings, moved with its start); None where it is
/// no longer clear of the roads but those meeting or crossing it (`clear_of`, its new kerbs only, as `edit/streets.ts`
/// `changeKind` asks).
#[allow(clippy::neg_cmp_op_on_partial_ord)]
fn widened_on(roads: &[RoadPlan], i: usize, was: f64) -> Option<Vec<RoadPlan>> {
    let r = &roads[i];
    let own = RoadIndex::new(std::slice::from_ref(r));
    let all = RoadIndex::new(roads);
    let big_l = lengths(&r.points).last().copied().unwrap();
    let reach = was / 2.0 + 1.0;
    let mut meets: HashSet<usize> = roads
        .iter()
        .enumerate()
        .filter(|(j, o)| {
            *j != i
                && o.points
                    .iter()
                    .any(|&[x, z]| own.distance(0, x, z, Some(reach)) <= reach)
        })
        .map(|(j, _)| j)
        .collect();
    for [x, z] in [r.points[0], r.points[r.points.len() - 1]] {
        for (j, _) in all.around(x, z, ROAD_KIND[RoadKind::Street as usize].width) {
            meets.insert(j);
        }
    }
    let anywhere = Fit {
        box_: Box {
            w: f64::INFINITY,
            d: f64::INFINITY,
        },
        margin: Some(f64::NEG_INFINITY),
        greens: None,
    };
    let skip = |j: usize| j == i || meets.contains(&j);
    if !clear_of(
        &r.points,
        r.width,
        roads,
        &all,
        &anywhere,
        -1,
        -1,
        r.width / 2.0 + 1.0,
        Some(&skip),
    ) {
        return None;
    }
    let kerb = r.width / 2.0 - SIDEWALK;
    let off = |[x, z]: Pt| own.distance(0, x, z, Some(kerb + 1.0));
    Some(
        roads
            .iter()
            .enumerate()
            .map(|(j, o)| {
                if j == i || !meets.contains(&j) {
                    return o.clone();
                }
                let mut pts = o.points.clone();
                let mut changed = false;
                let mut shift = 0.0;
                #[allow(clippy::needless_range_loop)] // `e` also picks the end below
                for e in 0..2usize {
                    let end = if e == 1 { pts[pts.len() - 1] } else { pts[0] };
                    // (A T: by its middle, not end to end with it, and short of its new kerb.)
                    let s = own.along(0, end[0], end[1]);
                    if o.ends[e] != RoadEnd::Join
                        || !(off(end) < kerb)
                        || s < 1.0
                        || s > big_l - 1.0
                    {
                        continue;
                    }
                    let line: Vec<Pt> = if e == 1 {
                        pts.iter().rev().copied().collect()
                    } else {
                        pts.clone()
                    };
                    let Some(k) = line.iter().position(|&p| !(off(p) < kerb)) else {
                        continue;
                    };
                    if line.len() - k < 2 {
                        continue;
                    }
                    let mut kept: Vec<Pt> = line[k..].to_vec();
                    if e == 0 {
                        shift = lengths(&kept).last().copied().unwrap()
                            - lengths(&pts).last().copied().unwrap();
                    }
                    if e == 1 {
                        kept.reverse();
                    }
                    pts = kept;
                    changed = true;
                }
                if !changed {
                    return o.clone();
                }
                let by = |[a, b]: [f64; 2]| [a + shift, b + shift];
                let moved = shift != 0.0 && !shift.is_nan();
                let mut n = o.clone();
                n.points = pts;
                if moved {
                    n.bridge = o.bridge.map(by);
                    n.bridges = o
                        .bridges
                        .as_ref()
                        .map(|v| v.iter().copied().map(by).collect());
                    n.raised = o
                        .raised
                        .as_ref()
                        .map(|v| v.iter().copied().map(by).collect());
                    n.crosses = o.crosses.as_ref().map(|v| {
                        v.iter()
                            .map(|c| RoadCrossing {
                                s: c.s + shift,
                                ..c.clone()
                            })
                            .collect()
                    });
                }
                n
            })
            .collect(),
    )
}

/// What one set of widths of roads costs to look at: the roads as a car sees them, made once for each set tried.
type Nets = HashMap<String, Option<Network>>;

/// A few pairs of streets in a town's dense middle (round `middle`) made one-way, each the other's way back: of the
/// roads `own` (the main town's), streets and lanes both of whose ends join another road (`one_wayable`), side by side
/// `PAIR_APART` m apart for most of the shorter, nearest the middle first; each pair (a lane of it made a street, as
/// wide, the roads joining it begun at its new kerb: only where it is still clear of the rest, `widened_on`) only if it cuts nothing off (`cut_off_roads` `within`: every car road still driven to and back by the roads alone), first
/// with the first of the two one-way along its points, else the other way round. `most` pairs at most. The roads with the
/// pairs made (the same roads if none), and the pairs (road indices).
pub fn one_way_pairs(
    roads: &[RoadPlan],
    own: &[usize],
    middle: Pt,
    most: f64,
) -> (Vec<RoadPlan>, Vec<[usize; 2]>) {
    let mut pairs: Vec<[usize; 2]> = Vec::new();
    let mut out: Vec<RoadPlan> = roads.to_vec();
    if most <= 0.0 {
        return (out, pairs);
    }
    let near = |r: &RoadPlan| nearest(&r.points, middle[0], middle[1], None).dist;
    let ok: Vec<usize> = own
        .iter()
        .copied()
        .filter(|&i| one_wayable(&roads[i]) && near(&roads[i]) <= PAIR_REACH)
        .collect();
    struct Cand {
        a: usize,
        b: usize,
        same: bool,
        score: f64,
    }
    let mut cands: Vec<Cand> = Vec::new();
    for (k, &a) in ok.iter().enumerate() {
        for &b in &ok[k + 1..] {
            let (ra, rb) = (&roads[a], &roads[b]);
            let shorter = f64::min(
                lengths(&ra.points).last().copied().unwrap(),
                lengths(&rb.points).last().copied().unwrap(),
            );
            let (along, same) = alongside(ra, rb);
            if along < f64::max(PAIR_LEAST, shorter * PAIR_ALONG) {
                continue;
            }
            cands.push(Cand {
                a,
                b,
                same,
                score: near(ra) + near(rb),
            });
        }
    }
    cands.sort_by(|x, y| {
        x.score
            .partial_cmp(&y.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(x.a.cmp(&y.a))
            .then(x.b.cmp(&y.b))
    });
    let mut used: HashSet<usize> = HashSet::new();
    // (By the town's roads alone, as the simulation routes a trip in town: `within`. The roads as a car sees them hang
    // on their widths alone, not on which way each is driven: made once for each set of widths tried.)
    let mut nets: Nets = HashMap::new();
    let mut cut_off_in = |tried: &[RoadPlan]| -> Vec<usize> {
        let key = tried
            .iter()
            .map(|r| js::number_to_string(r.width))
            .collect::<Vec<_>>()
            .join(",");
        let net = nets
            .entry(key)
            .or_insert_with(|| network_of(tried, true, None));
        match net {
            Some(net) => cut_off(net, tried, &|r| oneway_of(r.kind, r.oneway)),
            None => Vec::new(),
        }
    };
    // (What is cut off already, whatever the pairs: nothing, in a town of one network.)
    let had: HashSet<usize> = cut_off_in(roads).into_iter().collect();
    for c in &cands {
        if pairs.len() as f64 >= most {
            break;
        }
        if used.contains(&c.a) || used.contains(&c.b) {
            continue;
        }
        let street = |r: &RoadPlan| {
            let mut n = r.clone();
            n.kind = Some(RoadKind::Street);
            n.width = f64::max(r.width, ROAD_KIND[RoadKind::Street as usize].width);
            n
        };
        // (A lane of it made as wide as a street: the roads joining it begin at its new kerb, and it is clear of the rest.)
        let mut widened: Option<Vec<RoadPlan>> = Some(
            out.iter()
                .enumerate()
                .map(|(i, r)| {
                    if i == c.a || i == c.b {
                        street(r)
                    } else {
                        r.clone()
                    }
                })
                .collect(),
        );
        for i in [c.a, c.b] {
            if let Some(w) = &widened
                && w[i].width > out[i].width
            {
                widened = widened_on(w, i, out[i].width);
            }
        }
        let Some(widened) = widened else {
            continue;
        };
        for way in [1i8, -1] {
            let tried: Vec<RoadPlan> = widened
                .iter()
                .enumerate()
                .map(|(i, r)| {
                    let mut n = r.clone();
                    if i == c.a {
                        n.oneway = Some(way);
                    } else if i == c.b {
                        n.oneway = Some(if c.same { -way } else { way });
                    }
                    n
                })
                .collect();
            if cut_off_in(&tried).iter().any(|i| !had.contains(i)) {
                continue;
            }
            out = tried;
            pairs.push([c.a, c.b]);
            used.insert(c.a);
            used.insert(c.b);
            break;
        }
    }
    (out, pairs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::road_hierarchy_fixture::{LOOP, road_hierarchy};

    const JOIN: [RoadEnd; 2] = [RoadEnd::Join, RoadEnd::Join];
    const OUT_OUT: [RoadEnd; 2] = [RoadEnd::Out, RoadEnd::Out];

    fn line(a: Pt, b: Pt) -> Vec<Pt> {
        let n = f64::max(1.0, libm::hypot(a[0] - b[0], a[1] - b[1]).ceil());
        (0..=(n as usize))
            .map(|i| {
                let i = i as f64;
                [
                    a[0] + ((b[0] - a[0]) * i) / n,
                    a[1] + ((b[1] - a[1]) * i) / n,
                ]
            })
            .collect()
    }

    fn street_with(a: Pt, b: Pt, ends: [RoadEnd; 2], oneway: Option<i8>) -> RoadPlan {
        RoadPlan {
            points: line(a, b),
            width: 7.0,
            ends,
            name: None,
            lots: None,
            island: None,
            kind: Some(RoadKind::Street),
            area: None,
            bridge: None,
            bridges: None,
            oneway,
            raised: None,
            crosses: None,
        }
    }

    fn street(a: Pt, b: Pt) -> RoadPlan {
        street_with(a, b, JOIN, None)
    }

    fn lane(a: Pt, b: Pt) -> RoadPlan {
        let mut r = street(a, b);
        r.kind = Some(RoadKind::Lane);
        r.width = 6.0;
        r
    }

    fn ask(within: bool) -> CutOffAsk<'static, 'static> {
        CutOffAsk {
            within,
            index: None,
        }
    }

    /// A ladder: two long streets 50 m apart (z = 0 and z = 50) from x = 0 to 200, out of town at their west ends, and
    /// three rungs across between them (x = 40, 100, 160).
    fn ladder() -> Vec<RoadPlan> {
        vec![
            street_with(
                [0.0, 0.0],
                [200.0, 0.0],
                [RoadEnd::Out, RoadEnd::Join],
                None,
            ),
            street_with(
                [0.0, 50.0],
                [200.0, 50.0],
                [RoadEnd::Out, RoadEnd::Join],
                None,
            ),
            street([40.0, 0.0], [40.0, 50.0]),
            street([100.0, 0.0], [100.0, 50.0]),
            street([160.0, 0.0], [160.0, 50.0]),
            // (The streets' east ends joined round the end.)
            street([200.0, 0.0], [200.0, 50.0]),
        ]
    }

    #[test]
    fn the_fixture_the_one_way_loop_and_the_motorway_keep_every_place_reachable() {
        let roads = road_hierarchy().roads;
        assert!(strongly_connected(&roads, false));
        assert_eq!(cut_off_roads(&roads, ask(false)), Vec::<usize>::new());
        // (By the roads alone too, as the simulation's own check has it: the motorway driven along, not asked about.)
        assert_eq!(cut_off_roads(&roads, ask(true)), Vec::<usize>::new());
    }

    #[test]
    fn the_fixtures_loop_with_a_side_turned_round_a_corner_cars_come_to_and_cant_leave() {
        let roads = road_hierarchy().roads;
        let turned: Vec<RoadPlan> = roads
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut r = r.clone();
                if i == LOOP[3] {
                    r.oneway = Some(1);
                }
                r
            })
            .collect();
        assert!(!strongly_connected(&turned, false));
        // (The loop's roads are what is cut off; the rest of the town is not.)
        let cut = cut_off_roads(&turned, ask(false));
        assert!(!cut.is_empty());
        assert!(cut.iter().all(|r| LOOP.contains(r)));
        // Two-way again: all well.
        let again: Vec<RoadPlan> = roads
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut r = r.clone();
                if i == LOOP[3] {
                    r.oneway = None;
                }
                r
            })
            .collect();
        assert!(strongly_connected(&again, false));
    }

    #[test]
    fn without_a_one_way_road_it_holds() {
        assert!(strongly_connected(&ladder(), false));
    }

    #[test]
    fn a_one_way_road_out_of_a_dead_end_cuts_it_off() {
        let mut roads = ladder();
        roads.push(street_with(
            [100.0, 50.0],
            [100.0, 90.0],
            [RoadEnd::Join, RoadEnd::Dead],
            Some(-1),
        ));
        assert!(!strongly_connected(&roads, false));
        assert!(cut_off_roads(&roads, ask(false)).contains(&6));
    }

    #[test]
    fn a_pair_of_one_way_streets_either_way_round_the_ladder_holds_the_same_way_does_not() {
        let pair = |a: i8, b: i8| -> Vec<RoadPlan> {
            ladder()
                .into_iter()
                .enumerate()
                .map(|(i, mut r)| {
                    if i == 3 {
                        r.oneway = Some(a);
                    } else if i == 4 {
                        r.oneway = Some(b);
                    }
                    r
                })
                .collect()
        };
        assert!(strongly_connected(&pair(1, -1), false));
        assert!(strongly_connected(&pair(-1, 1), false));
        // (Both the same way: the first rung and the street round the end still go both ways, so it holds.)
        assert!(strongly_connected(&pair(1, 1), false));
        // Every rung and the end one-way north: back south only by the world beyond (out by the north street, in by the
        // south one), so it holds; the north street one-way east besides, nothing leaves it.
        let north: Vec<RoadPlan> = ladder()
            .into_iter()
            .enumerate()
            .map(|(i, mut r)| {
                if i >= 2 {
                    r.oneway = Some(1);
                }
                r
            })
            .collect();
        assert!(strongly_connected(&north, false));
        // (By the roads alone, as the simulation routes a trip in town: not.)
        assert!(!strongly_connected(&north, true));
        let east: Vec<RoadPlan> = north
            .iter()
            .enumerate()
            .map(|(i, r)| {
                let mut r = r.clone();
                if i == 1 {
                    r.oneway = Some(1);
                }
                r
            })
            .collect();
        assert!(!strongly_connected(&east, false));
    }

    #[test]
    fn a_second_network_with_no_way_out_is_cut_off() {
        let far = vec![
            street_with(
                [500.0, 0.0],
                [600.0, 0.0],
                [RoadEnd::Dead, RoadEnd::Join],
                None,
            ),
            street_with(
                [600.0, 0.0],
                [600.0, 60.0],
                [RoadEnd::Join, RoadEnd::Dead],
                Some(1),
            ),
        ];
        let all: Vec<RoadPlan> = ladder().into_iter().chain(far).collect();
        assert!(!strongly_connected(&all, false));
        // (A network with no way out is off on its own, whichever way its roads go.)
        assert_eq!(cut_off_roads(&all, ask(false)), vec![6, 7]);
        assert_eq!(cut_off_any_way(&all, ask(false)), vec![6, 7]);
    }

    #[test]
    fn a_road_crossing_another_part_way_along_meets_it_there() {
        // (Across the ladder's long streets, a dead end either side: reached only where it crosses them.)
        let across = street_with(
            [120.0, -40.0],
            [120.0, 90.0],
            [RoadEnd::Dead, RoadEnd::Dead],
            None,
        );
        let mut all = ladder();
        all.push(across.clone());
        assert_eq!(cut_off_any_way(&all, ask(false)), Vec::<usize>::new());
        // One-way north: its north end can't be left.
        let mut north = ladder();
        north.push(RoadPlan {
            oneway: Some(1),
            ..across
        });
        assert!(!strongly_connected(&north, false));
    }

    fn mains() -> Vec<RoadPlan> {
        vec![
            street_with([0.0, 0.0], [300.0, 0.0], OUT_OUT, None),
            street_with([0.0, 160.0], [300.0, 160.0], OUT_OUT, None),
        ]
    }

    #[test]
    fn two_parallel_streets_50_m_apart_become_a_pair_opposite_ways_the_main_roads_out_of_town_stay_two_way()
     {
        let mut roads = mains();
        // Two rungs 50 m apart between the main roads, and the main roads.
        roads.push(street([100.0, 0.0], [100.0, 160.0]));
        roads.push(street([150.0, 0.0], [150.0, 160.0]));
        let (out, pairs) = one_way_pairs(&roads, &[0, 1, 2, 3], [125.0, 80.0], 2.0);
        assert_eq!(pairs, vec![[2, 3]]);
        assert!(out[2].oneway.is_some());
        assert_eq!(out[3].oneway, Some(-out[2].oneway.unwrap()));
        assert_eq!(out[0].oneway, None);
        assert!(strongly_connected(&out, true));
    }

    #[test]
    fn a_pair_turned_against_each_other_their_points_running_opposite_ways_opposite_ways_still() {
        let mut roads = mains();
        roads.push(street([100.0, 0.0], [100.0, 160.0]));
        roads.push(street([150.0, 160.0], [150.0, 0.0]));
        let (out, pairs) = one_way_pairs(&roads, &[0, 1, 2, 3], [125.0, 80.0], 2.0);
        assert_eq!(pairs, vec![[2, 3]]);
        // (Along their points the same way: so cars go opposite ways.)
        assert_eq!(out[3].oneway, out[2].oneway);
    }

    #[test]
    fn no_pair_of_a_dead_end_a_lane_too_far_apart_or_where_a_one_way_would_cut_a_place_off() {
        let base = mains();
        let with =
            |extra: Vec<RoadPlan>| -> Vec<RoadPlan> { base.iter().cloned().chain(extra).collect() };
        // (Too far apart: 100 m.)
        let far = with(vec![
            street([100.0, 0.0], [100.0, 160.0]),
            street([200.0, 0.0], [200.0, 160.0]),
        ]);
        assert!(
            one_way_pairs(&far, &[0, 1, 2, 3], [150.0, 80.0], 2.0)
                .1
                .is_empty()
        );
        // (One a dead end.)
        let dead = with(vec![
            street([100.0, 0.0], [100.0, 160.0]),
            street_with(
                [150.0, 0.0],
                [150.0, 120.0],
                [RoadEnd::Join, RoadEnd::Dead],
                None,
            ),
        ]);
        assert!(
            one_way_pairs(&dead, &[0, 1, 2, 3], [125.0, 80.0], 2.0)
                .1
                .is_empty()
        );
        // (None if `most` is 0.)
        let two = with(vec![
            street([100.0, 0.0], [100.0, 160.0]),
            street([150.0, 0.0], [150.0, 160.0]),
        ]);
        assert!(
            one_way_pairs(&two, &[0, 1, 2, 3], [125.0, 80.0], 0.0)
                .1
                .is_empty()
        );
    }

    #[test]
    fn a_lane_made_one_of_a_pair_is_a_street_as_wide() {
        let mut roads = mains();
        roads.push(lane([100.0, 0.0], [100.0, 160.0]));
        roads.push(lane([150.0, 0.0], [150.0, 160.0]));
        let (out, _) = one_way_pairs(&roads, &[0, 1, 2, 3], [125.0, 80.0], 1.0);
        assert_eq!((out[2].kind, out[2].width), (Some(RoadKind::Street), 7.0));
        assert_eq!((out[3].kind, out[3].width), (Some(RoadKind::Street), 7.0));
    }

    #[test]
    fn a_lane_widened_for_a_pair_the_roads_joining_it_begin_at_its_new_kerb_with_a_road_too_near_no_pair()
     {
        let mut base = mains();
        base.push(lane([100.0, 0.0], [100.0, 160.0]));
        base.push(lane([150.0, 0.0], [150.0, 160.0]));
        // (A side street off the lane at x 100, begun at its kerb as a lane: 3 m less the sidewalk off its middle.)
        let side = RoadPlan {
            raised: Some(vec![[10.0, 12.0]]),
            crosses: Some(vec![RoadCrossing { road: 0.0, s: 11.0 }]),
            ..street_with(
                [101.65, 80.0],
                [125.0, 80.0],
                [RoadEnd::Join, RoadEnd::Dead],
                None,
            )
        };
        let mut roads = base.clone();
        roads.push(side);
        let (out, pairs) = one_way_pairs(&roads, &[0, 1, 2, 3, 4], [125.0, 80.0], 1.0);
        assert_eq!(pairs, vec![[2, 3]]);
        let start = out[4].points[0][0];
        assert!(start >= 100.0 + 3.5 - 1.35);
        assert!(start < 100.0 + 3.5);
        // (What it keeps by arc length moved with its start.)
        let shift = start - 101.65;
        assert!((out[4].raised.as_ref().unwrap()[0][0] - (10.0 - shift)).abs() < 0.05);
        assert!((out[4].crosses.as_ref().unwrap()[0].s - (11.0 - shift)).abs() < 0.05);
        // A street alongside the lane 7.8 m off: clear of the lane, not of a street there.
        let near = street_with(
            [107.8, 40.0],
            [107.8, 120.0],
            [RoadEnd::Dead, RoadEnd::Dead],
            None,
        );
        let mut roads = base;
        roads.push(near);
        assert!(
            one_way_pairs(&roads, &[0, 1, 2, 3, 4], [125.0, 80.0], 1.0)
                .1
                .is_empty()
        );
    }
}
