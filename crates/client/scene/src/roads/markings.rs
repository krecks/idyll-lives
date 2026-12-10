//! The lines painted along the roads (engine-neutral).
//!
//! Into the road markings' mesh (vertex colours in the road paint) with the junctions' stop lines and zebras
//! (`road_meshes`): an avenue's and a motorway's lanes going the same way parted by dashed lines; a motorway's and a
//! ramp's edges by solid lines, broken where a ramp leaves it or joins it (the gore); a one-way road's way by arrows down
//! each lane. None across a junction (`junction_stretches`). Streets, lanes and country roads going both ways stay unmarked.

use super::motorway::{MOTORWAY, Walk, aside, inside_with, motorway_pairs};
use super::road_meshes::RoadLevels;
use crate::geometry::{Geo, V3, encode_finish};
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::road_kinds::{is_separated, kind_info, kind_of, oneway_of};
use client_worldgen::junctions::{JunctionPlan, carriageway};
use client_worldgen::roads_basics::lengths;
use client_worldgen::roads_index::RoadIndex;
use client_worldgen::roads_query::nearest;

/// How high the markings lie over the road (m: `road_meshes::MARK_Y`, which this module can't import without a cycle).
const MARK_UP: f64 = 0.016;
/// The markings' paint: a vertex colour (worn white) with the plain finish's roughness in its alpha.
pub const PAINT: &str = "#D6D6D0";
pub fn paint_finish() -> f64 {
    encode_finish(0.7, 0.0)
}
/// A line's width (m): a dashed lane line, a solid edge line.
const DASH_WIDE: f64 = 0.15;
const EDGE_WIDE: f64 = 0.2;
/// Dashes (m): a town road's and a motorway's, each its dash and the gap after it.
const DASH_TOWN: [f64; 2] = [3.0, 6.0];
const DASH_MOTORWAY: [f64; 2] = [6.0, 12.0];
/// How far apart a one-way road's arrows are (m), a motorway's, and how far past a junction the first is.
pub const ARROW_EVERY: f64 = 40.0;
const ARROW_EVERY_MOTORWAY: f64 = 100.0;
const ARROW_PAST: f64 = 6.0;
/// An arrow's measures (m): its length, its shaft's width, its head's length and width.
const ARROW_LONG: f64 = 5.0;
const ARROW_SHAFT: f64 = 0.18;
const ARROW_HEAD: f64 = 1.6;
const ARROW_WIDE: f64 = 0.9;
/// How far apart along a line its pieces are taken (m).
const STEP: f64 = 2.0;
/// How far a ramp's edge line keeps in from its edge (m).
const RAMP_EDGE: f64 = 0.35;

/// A lane: its middle (m from the road's middle, + towards (t.z, -t.x) of the way its points run) and the way its cars go
/// (+1: along its points).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lane {
    pub off: f64,
    pub way: i8,
}

/// Its dashes: a town road's or a motorway's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dash {
    Town,
    Motorway,
}

/// A road's lines across (m from its middle, + as `Lane.off`).
#[derive(Clone, Debug, PartialEq)]
pub struct LaneLayout {
    pub lanes: Vec<Lane>,
    pub dividers: Vec<f64>,
    pub edges: Vec<f64>,
    pub dash: Dash,
}

/// Road `ri`'s lines across (None: none, a two-way street, lane or country road, a trail): an avenue's two lanes each way
/// between its kerbs and its median; a motorway carriageway's lanes from its inside, an edge line each side of them, its
/// shoulder outside; a ramp's one lane between two edge lines; a one-way street's one lane.
pub fn lane_layout(roads: &[RoadPlan], ri: usize) -> Option<LaneLayout> {
    let road = &roads[ri];
    let info = kind_info(road.kind);
    let way = oneway_of(road.kind, road.oneway);
    let half = carriageway(road) / 2.0;
    match kind_of(road.kind) {
        RoadKind::Avenue => {
            let m = info.median / 2.0;
            let w = (half - m) / info.lanes_each_way;
            let (mut lanes, mut dividers) = (Vec::new(), Vec::new());
            let mut k = 0.0;
            while k < info.lanes_each_way {
                // (Traffic on the right as the game shows it: going along its points, +; against them, -.)
                lanes.push(Lane {
                    off: m + w * (k + 0.5),
                    way: 1,
                });
                lanes.push(Lane {
                    off: -(m + w * (k + 0.5)),
                    way: -1,
                });
                if k > 0.0 {
                    dividers.push(-(m + w * k));
                    dividers.push(m + w * k);
                }
                k += 1.0;
            }
            Some(LaneLayout {
                lanes,
                dividers,
                edges: Vec::new(),
                dash: Dash::Town,
            })
        }
        RoadKind::Motorway => {
            let inside = f64::from(inside_with(&motorway_pairs(roads), roads, ri));
            let from = |d: f64| inside * (half - d);
            let m = &MOTORWAY;
            let n = info.lanes_each_way;
            let nn = n as usize;
            let lanes = (0..nn)
                .map(|k| Lane {
                    off: from(m.inner + m.lane * (k as f64 + 0.5)),
                    way: if way < 0 { -1 } else { 1 },
                })
                .collect();
            let dividers = (0..nn.saturating_sub(1))
                .map(|k| from(m.inner + m.lane * (k as f64 + 1.0)))
                .collect();
            Some(LaneLayout {
                lanes,
                dividers,
                edges: vec![
                    from(m.inner - EDGE_WIDE / 2.0 - 0.05),
                    from(m.inner + m.lane * n + EDGE_WIDE / 2.0 + 0.05),
                ],
                dash: Dash::Motorway,
            })
        }
        RoadKind::Ramp => Some(LaneLayout {
            lanes: vec![Lane {
                off: 0.0,
                way: if way < 0 { -1 } else { 1 },
            }],
            dividers: Vec::new(),
            edges: vec![half - RAMP_EDGE, -(half - RAMP_EDGE)],
            dash: Dash::Town,
        }),
        _ => (way != 0).then(|| LaneLayout {
            lanes: vec![Lane { off: 0.0, way }],
            dividers: Vec::new(),
            edges: Vec::new(),
            dash: Dash::Town,
        }),
    }
}

/// The stretches of `road` (arc lengths, m, each start and end) its junctions cover: round each junction on it (its middle
/// within its half width of the road's), out along its arms as far as their pads and stop lines reach.
pub fn junction_stretches(
    road: &RoadPlan,
    junctions: &[JunctionPlan],
    ls: Option<&[f64]>,
) -> Vec<[f64; 2]> {
    let own;
    let ls = match ls {
        Some(l) => l,
        None => {
            own = lengths(&road.points);
            &own
        }
    };
    let mut out: Vec<[f64; 2]> = Vec::new();
    let most = road.width / 2.0 + 0.5;
    // (Only the junctions near its box are measured: a metre to spare.)
    let (mut x0, mut z0, mut x1, mut z1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for &[x, z] in &road.points {
        (x0, z0, x1, z1) = (x0.min(x), z0.min(z), x1.max(x), z1.max(z));
    }
    let (bx0, bz0, bx1, bz1) = (
        x0 - most - 1.0,
        z0 - most - 1.0,
        x1 + most + 1.0,
        z1 + most + 1.0,
    );
    for j in junctions {
        if j.x < bx0 || j.x > bx1 || j.z < bz0 || j.z > bz1 {
            continue;
        }
        let near = nearest(&road.points, j.x, j.z, Some(ls));
        if near.dist > most {
            continue;
        }
        let (_, t) = Walk::new(&road.points, ls).at(near.s);
        let (mut back, mut fwd, mut cross) = (0.0_f64, 0.0_f64, 0.0_f64);
        for a in &j.arms {
            let arm_extent = if a.lit {
                a.reach.max(a.stop.min(a.room))
            } else {
                a.reach
            };
            let dot = a.dir[0] * t[0] + a.dir[1] * t[1];
            if dot > 0.5 {
                fwd = fwd.max(arm_extent);
            } else if dot < -0.5 {
                back = back.max(arm_extent);
            } else {
                let sin = (1.0 - dot * dot).max(0.0).sqrt();
                cross = cross.max(
                    a.half
                        .max(dot.abs() * arm_extent + sin * a.half)
                        .min(arm_extent),
                );
            }
        }
        out.push([
            near.s - back.max(cross) - 0.3,
            near.s + fwd.max(cross) + 0.3,
        ]);
    }
    out.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// Whether `s` is in one of `stretches`, `m` m round each.
fn within(stretches: &[[f64; 2]], s: f64, m: f64) -> bool {
    stretches.iter().any(|&[a, b]| s > a - m && s < b + m)
}

/// One road's walk, heights and place in a mesh.
struct Along<'a> {
    walk: Walk<'a>,
    road: &'a RoadPlan,
    levels: Option<&'a dyn RoadLevels>,
}

impl Along<'_> {
    fn point(&mut self, s: f64, off: f64) -> V3 {
        let (p, t) = self.walk.at(s);
        let [x, z] = aside(p, t, off);
        [
            x,
            self.levels.map_or(0.0, |l| l.road(self.road, s)) + MARK_UP,
            z,
        ]
    }
}

/// The lines along `roads` (`lane_layout`) into `marks`, in the road paint, at the roads' heights (`levels`; none: at 0),
/// none across the `junctions` (`junction_stretches`), only near `near` if given (a chunk's square, grown).
pub fn road_markings(
    roads: &[RoadPlan],
    marks: &mut Geo,
    junctions: &[JunctionPlan],
    levels: Option<&dyn RoadLevels>,
    near: Option<&dyn Fn(f64, f64) -> bool>,
) {
    let up: V3 = [0.0, 1.0, 0.0];
    // (Where a motorway's lines break for a ramp, a ramp's for the motorway: the gore between them.)
    let motorways: Vec<RoadPlan> = roads
        .iter()
        .filter(|r| r.kind == Some(RoadKind::Motorway))
        .cloned()
        .collect();
    let ramps: Vec<RoadPlan> = roads
        .iter()
        .filter(|r| r.kind == Some(RoadKind::Ramp))
        .cloned()
        .collect();
    let (motorway_index, ramp_index) = (RoadIndex::new(&motorways), RoadIndex::new(&ramps));
    for (ri, road) in roads.iter().enumerate() {
        if road.points.len() < 2 {
            continue;
        }
        let Some(lay) = lane_layout(roads, ri) else {
            continue;
        };
        let ls = lengths(&road.points);
        let total = ls[ls.len() - 1];
        let cut = junction_stretches(road, junctions, Some(&ls));
        let mut along = Along {
            walk: Walk::new(&road.points, &ls),
            road,
            levels,
        };
        let kind = kind_of(road.kind);
        let separated = is_separated(road.kind);
        let gore = |x: f64, z: f64| -> bool {
            if !separated {
                return false;
            }
            match kind {
                RoadKind::Motorway => ramp_index.on_road(x, z, -0.2, None),
                RoadKind::Ramp => motorway_index.on_road(x, z, -0.1, None),
                _ => false,
            }
        };
        marks.color(PAINT, paint_finish());
        // A line `wide` across at `off` from `s0` to `s1`, in pieces, none in a junction nor in the gore.
        let line = |along: &mut Along, marks: &mut Geo, off: f64, s0: f64, s1: f64, wide: f64| {
            let n = f64::max(1.0, ((s1 - s0) / STEP).ceil()) as usize;
            for k in 0..n {
                let (a, b) = (
                    s0 + ((s1 - s0) * k as f64) / n as f64,
                    s0 + ((s1 - s0) * (k + 1) as f64) / n as f64,
                );
                let m = (a + b) / 2.0;
                if within(&cut, m, 0.0) {
                    continue;
                }
                let mid = along.point(m, off);
                if near.is_some_and(|f| !f(mid[0], mid[2])) || gore(mid[0], mid[2]) {
                    continue;
                }
                let quad = [
                    along.point(a, off - wide / 2.0),
                    along.point(b, off - wide / 2.0),
                    along.point(b, off + wide / 2.0),
                    along.point(a, off + wide / 2.0),
                ];
                marks.poly(&quad, up, None, None, None);
            }
        };
        for &off in &lay.edges {
            line(&mut along, marks, off, 0.0, total, EDGE_WIDE);
        }
        let [dash, gap] = if lay.dash == Dash::Motorway {
            DASH_MOTORWAY
        } else {
            DASH_TOWN
        };
        for &off in &lay.dividers {
            let mut s = gap / 2.0;
            while s + dash <= total {
                line(&mut along, marks, off, s, s + dash, DASH_WIDE);
                s += dash + gap;
            }
        }
        // Arrows down a one-way road's lanes.
        let way = oneway_of(road.kind, road.oneway);
        if way == 0 {
            continue;
        }
        let every = if kind == RoadKind::Motorway {
            ARROW_EVERY_MOTORWAY
        } else {
            ARROW_EVERY
        };
        let mut at: Vec<f64> = Vec::new();
        let room = |s: f64, at: &[f64]| {
            s > ARROW_LONG
                && s < total - ARROW_LONG
                && !within(&cut, s, ARROW_LONG)
                && !at.iter().any(|o| (o - s).abs() < every / 3.0)
        };
        // (Just past each junction, the way its cars go; then along it.)
        for &[a, b] in &cut {
            let s = if way > 0 {
                b + ARROW_PAST
            } else {
                a - ARROW_PAST
            };
            if room(s, &at) {
                at.push(s);
            }
        }
        let mut s = every / 2.0;
        while s < total {
            if room(s, &at) {
                at.push(s);
            }
            s += every;
        }
        for &s in &at {
            for lane in &lay.lanes {
                let mid = along.point(s, lane.off);
                if near.is_some_and(|f| !f(mid[0], mid[2])) || gore(mid[0], mid[2]) {
                    continue;
                }
                let w = f64::from(lane.way);
                arrow(
                    marks,
                    &mut |u, v| along.point(s + u * w, lane.off - v * w),
                    up,
                );
            }
        }
    }
}

/// An arrow pointing along a lane, drawn by `at(u, v)`: `u` m along the way it points from its middle, `v` m across it.
/// Its shaft, then its head.
fn arrow(marks: &mut Geo, at: &mut dyn FnMut(f64, f64) -> V3, up: V3) {
    let (tail, neck, tip) = (
        -ARROW_LONG / 2.0,
        ARROW_LONG / 2.0 - ARROW_HEAD,
        ARROW_LONG / 2.0,
    );
    let s = ARROW_SHAFT / 2.0;
    let shaft = [at(tail, -s), at(neck, -s), at(neck, s), at(tail, s)];
    marks.poly(&shaft, up, None, None, None);
    let head = [
        at(neck, -ARROW_WIDE / 2.0),
        at(tip, 0.0),
        at(neck, ARROW_WIDE / 2.0),
    ];
    marks.poly(&head, up, None, None, None);
}
