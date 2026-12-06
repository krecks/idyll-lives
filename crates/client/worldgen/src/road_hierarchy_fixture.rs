//! The road-hierarchy test town: a port of web/src/render/roadHierarchyFixture.ts (W0-030).
//!
//! The road hierarchy's fixture: a small world of every kind of road, the same layout as the simulation's
//! (`crates/sim-core/tests/sim/travel_hierarchy.rs` `hierarchy()`), road for road in the same order:
//!
//! - a motorway edge to edge along z = 200 to 209: two one-way carriageways 9 m apart, laid for traffic on the right as
//!   the game draws it (z north; eastbound the southern, z = 200, its points running east; westbound the northern, z = 209,
//!   its points running east too and one-way against them: each has the other on its left, and its ramps leave to its
//!   right), `raised` over a street (`BRIDGE_STREET`, north from the avenue to the world's edge) that it `crosses` without
//!   meeting, and a `bridge` over a river;
//! - a half-diamond west of the street: an off-ramp from the eastbound carriageway (south of it) and an on-ramp onto the
//!   westbound one (north of it), each merging into its carriageway at one end (`merge`) and meeting the street at a T
//!   25 m from the motorway;
//! - an avenue along z = 80 with two cross streets;
//! - a one-way loop round a block, joined to the avenue's east end by a two-way street.
//!
//! Tests only, for now: nothing in the game lays it.

use client_base::js;
use client_base::protocol_town::{RoadCrossing, RoadEnd, RoadKind, RoadPlan};

type Pt = [f64; 2];

/// The world's size (m).
pub const WIDTH: f64 = 480.0;
pub const DEPTH: f64 = 320.0;
/// The carriageways' middles (z): eastbound, westbound (north is +z: eastbound's right, -z, is the south).
pub const EAST_Z: f64 = 200.0;
pub const WEST_Z: f64 = 209.0;
/// The carriageways' ends (x): `s` along either is `x - MOTORWAY_X0`.
pub const MOTORWAY_X0: f64 = 0.5;
pub const MOTORWAY_X1: f64 = 479.5;
/// The street under the motorway (x), from the avenue (z) to the world's edge.
pub const STREET_X: f64 = 140.0;
pub const AVENUE_Z: f64 = 80.0;
/// The river: water from `RIVER_X` (x) on, `RIVER_W` wide, from `RIVER_Z0` (z) to the edge.
pub const RIVER_X: f64 = 330.0;
pub const RIVER_W: f64 = 18.0;
pub const RIVER_Z0: f64 = 130.0;

/// The roads, by index (`road_hierarchy().roads`).
pub const MOTORWAY_EAST: usize = 0;
pub const MOTORWAY_WEST: usize = 1;
pub const BRIDGE_STREET: usize = 2;
pub const OFF_RAMP: usize = 3;
pub const ON_RAMP: usize = 4;
pub const AVENUE: usize = 5;
pub const CROSS_WEST: usize = 6;
pub const CROSS_EAST: usize = 7;
pub const LOOP_LINK: usize = 8;
/// The one-way loop's four sides: west (cars go south), south (east), east (north) and north (west, its points running east).
pub const LOOP: [usize; 4] = [9, 10, 11, 12];

/// A line from `a` to `b` with a point about every metre (as the simulation's tests' `hamlets::line`).
fn line(a: Pt, b: Pt) -> Vec<Pt> {
    let n = (((a[0] - b[0]) * (a[0] - b[0]) + (a[1] - b[1]) * (a[1] - b[1]))
        .sqrt()
        .ceil())
    .max(1.0) as usize;
    let mut out = Vec::with_capacity(n + 1);
    for i in 0..=n {
        let t = i as f64 / n as f64;
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// A line through `pts` with a point about every metre, to the millimetre.
fn polyline(pts: &[Pt]) -> Vec<Pt> {
    let mm = |v: f64| js::round(v * 1000.0) / 1000.0;
    let mut out: Vec<Pt> = vec![pts[0]];
    for i in 1..pts.len() {
        out.extend(line(pts[i - 1], pts[i]).into_iter().skip(1));
    }
    out.into_iter().map(|[x, z]| [mm(x), mm(z)]).collect()
}

/// The fixture's roads and its river (the water's outline).
pub struct RoadHierarchy {
    pub width: f64,
    pub depth: f64,
    pub roads: Vec<RoadPlan>,
    pub river: Vec<Pt>,
}

/// The fixture's roads and its river (the water's outline).
pub fn road_hierarchy() -> RoadHierarchy {
    let s = |x: f64| x - MOTORWAY_X0;
    let plan = |points: Vec<Pt>,
                width: f64,
                ends: [RoadEnd; 2],
                kind: RoadKind,
                oneway: Option<i8>,
                name: &str| RoadPlan {
        points,
        width,
        ends,
        name: Some(name.to_string()),
        lots: None,
        island: None,
        kind: Some(kind),
        area: None,
        bridge: None,
        bridges: None,
        oneway,
        raised: None,
        crosses: None,
    };
    let motorway = |z: f64, oneway: i8, name: &str| {
        let mut r = plan(
            polyline(&[[MOTORWAY_X0, z], [MOTORWAY_X1, z]]),
            9.0,
            [RoadEnd::Out, RoadEnd::Out],
            RoadKind::Motorway,
            Some(oneway),
            name,
        );
        // (Over the street, a 30 m deck; over the river, 4 m past its banks.)
        r.raised = Some(vec![[s(STREET_X - 15.0), s(STREET_X + 15.0)]]);
        r.bridge = Some([s(RIVER_X - 4.0), s(RIVER_X + RIVER_W + 4.0)]);
        r.crosses = Some(vec![RoadCrossing {
            road: BRIDGE_STREET as f64,
            s: s(STREET_X),
        }]);
        r
    };
    let street = |pts: &[Pt], ends: [RoadEnd; 2], name: &str| {
        plan(polyline(pts), 7.0, ends, RoadKind::Street, None, name)
    };
    let one_way = |pts: &[Pt], oneway: i8, name: &str| {
        plan(
            polyline(pts),
            7.0,
            [RoadEnd::Join, RoadEnd::Join],
            RoadKind::Street,
            Some(oneway),
            name,
        )
    };
    let ramp = |pts: &[Pt], ends: [RoadEnd; 2], name: &str| {
        plan(polyline(pts), 5.0, ends, RoadKind::Ramp, Some(1), name)
    };
    let mut bridge_street = street(
        &[[STREET_X, AVENUE_Z], [STREET_X, DEPTH - 0.5]],
        [RoadEnd::Join, RoadEnd::Out],
        "Bridge Street",
    );
    bridge_street.crosses = Some(vec![
        RoadCrossing {
            road: MOTORWAY_EAST as f64,
            s: EAST_Z - AVENUE_Z,
        },
        RoadCrossing {
            road: MOTORWAY_WEST as f64,
            s: WEST_Z - AVENUE_Z,
        },
    ]);
    let [x0, x1, y0, y1] = [300.0, 360.0, 20.0, 60.0];
    let roads = vec![
        motorway(EAST_Z, 1, "Motorway East"),
        motorway(WEST_Z, -1, "Motorway West"),
        bridge_street,
        // (Off the eastbound carriageway's middle, out beside it, and up to the street 25 m short.)
        ramp(
            &[
                [20.0, EAST_Z],
                [40.0, EAST_Z - 7.0],
                [110.0, EAST_Z - 7.0],
                [STREET_X, EAST_Z - 25.0],
            ],
            [RoadEnd::Merge, RoadEnd::Join],
            "Off-ramp",
        ),
        ramp(
            &[
                [STREET_X, WEST_Z + 25.0],
                [110.0, WEST_Z + 7.0],
                [40.0, WEST_Z + 7.0],
                [20.0, WEST_Z],
            ],
            [RoadEnd::Join, RoadEnd::Merge],
            "On-ramp",
        ),
        plan(
            polyline(&[[0.5, AVENUE_Z], [x0, AVENUE_Z]]),
            14.0,
            [RoadEnd::Out, RoadEnd::Join],
            RoadKind::Avenue,
            None,
            "The Avenue",
        ),
        street(
            &[[90.0, 40.0], [90.0, 120.0]],
            [RoadEnd::Dead, RoadEnd::Dead],
            "West Cross",
        ),
        street(
            &[[210.0, 40.0], [210.0, 120.0]],
            [RoadEnd::Dead, RoadEnd::Dead],
            "East Cross",
        ),
        street(
            &[[x0, AVENUE_Z], [x0, y1]],
            [RoadEnd::Join, RoadEnd::Join],
            "Loop Link",
        ),
        one_way(&[[x0, y1], [x0, y0]], 1, "Loop West"),
        one_way(&[[x0, y0], [x1, y0]], 1, "Loop South"),
        one_way(&[[x1, y0], [x1, y1]], 1, "Loop East"),
        one_way(&[[x0, y1], [x1, y1]], -1, "Loop North"),
    ];
    let river = vec![
        [RIVER_X, RIVER_Z0],
        [RIVER_X + RIVER_W, RIVER_Z0],
        [RIVER_X + RIVER_W, DEPTH],
        [RIVER_X, DEPTH],
    ];
    RoadHierarchy {
        width: WIDTH,
        depth: DEPTH,
        roads,
        river,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // No TS test of its own (it is data used by oneway and junctions): a shape check.
    #[test]
    fn the_fixture_has_its_thirteen_roads() {
        let h = road_hierarchy();
        assert_eq!(h.roads.len(), 13);
        assert_eq!(h.roads[MOTORWAY_EAST].points.len(), 480);
        assert_eq!(h.roads[MOTORWAY_EAST].points[0], [0.5, 200.0]);
        assert_eq!(h.roads[LOOP[3]].oneway, Some(-1));
        assert_eq!(h.roads[BRIDGE_STREET].crosses.as_ref().unwrap()[1].s, 129.0);
        assert_eq!(h.river.len(), 4);
    }
}
