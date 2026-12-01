//! Ported from web/tests/roadHierarchy.test.ts: the road hierarchy fixture (`road_hierarchy_fixture`): every kind of road
//! in its place, the motorway's carriageways, crossings and decks, and the half-diamond's ramps.

use client_base::protocol_town::{RoadEnd, RoadPlan};
use client_base::road_kinds::kind_info;
use client_worldgen::road_hierarchy_fixture::*;
use client_worldgen::roads_basics::{lengths, point_at};

fn len(r: &RoadPlan) -> f64 {
    *lengths(&r.points).last().unwrap()
}

#[test]
fn every_road_in_its_place() {
    let h = road_hierarchy();
    let kinds: Vec<(String, i8)> = h
        .roads
        .iter()
        .map(|r| {
            (
                format!(
                    "{:?}",
                    r.kind
                        .unwrap_or(client_base::protocol_town::RoadKind::Street)
                ),
                r.oneway.unwrap_or(0),
            )
        })
        .collect();
    let want = [
        ("Motorway", 1),
        ("Motorway", -1),
        ("Street", 0),
        ("Ramp", 1),
        ("Ramp", 1),
        ("Avenue", 0),
        ("Street", 0),
        ("Street", 0),
        ("Street", 0),
        ("Street", 1),
        ("Street", 1),
        ("Street", 1),
        ("Street", -1),
    ];
    assert_eq!(
        kinds,
        want.iter()
            .map(|(k, o)| (k.to_string(), *o))
            .collect::<Vec<_>>()
    );
    for r in &h.roads {
        assert_eq!(r.width, kind_info(r.kind).width);
        for [x, z] in &r.points {
            assert!(*x >= 0.0 && *x <= h.width && *z >= 0.0 && *z <= h.depth);
        }
    }
}

#[test]
fn the_motorway_two_carriageways_9_m_apart_over_the_street_and_the_river() {
    let h = road_hierarchy();
    let (east, west) = (&h.roads[MOTORWAY_EAST], &h.roads[MOTORWAY_WEST]);
    assert_eq!(west.points[0][1] - east.points[0][1], 9.0);
    let street = &h.roads[BRIDGE_STREET];
    for (i, m) in [east, west].iter().enumerate() {
        let c = &m.crosses.as_ref().unwrap()[0];
        assert_eq!(c.road, BRIDGE_STREET as f64);
        let ls = lengths(&m.points);
        assert!((point_at(&m.points, c.s, &ls).p[0] - STREET_X).abs() < 5e-7);
        let [r0, r1] = m.raised.as_ref().unwrap()[0];
        assert!(r0 < c.s && c.s < r1);
        let b = m.bridge.unwrap();
        assert!(b[0] < RIVER_X - MOTORWAY_X0);
        assert!(b[1] > RIVER_X + RIVER_W - MOTORWAY_X0);
        // (And the street knows it passes under.)
        assert_eq!(
            street.crosses.as_ref().unwrap()[i].road,
            if i == 0 { MOTORWAY_EAST } else { MOTORWAY_WEST } as f64
        );
    }
}

#[test]
fn laid_for_traffic_on_the_right_each_carriageway_the_other_on_the_left_its_ramp_to_its_right() {
    let h = road_hierarchy();
    let middle = |r: &RoadPlan| point_at(&r.points, len(r) / 2.0, &lengths(&r.points));
    for (ri, other, ramp) in [
        (MOTORWAY_EAST, MOTORWAY_WEST, OFF_RAMP),
        (MOTORWAY_WEST, MOTORWAY_EAST, ON_RAMP),
    ] {
        let r = &h.roads[ri];
        let m = middle(r);
        let (p, t) = (m.p, m.t);
        // (The way its cars go, and their left as the game shows it: (-z, x) of it.)
        let way = f64::from(r.oneway.unwrap());
        let go = [t[0] * way, t[1] * way];
        let left = [-go[1], go[0]];
        let q = middle(&h.roads[other]).p;
        assert!(((q[0] - p[0]) * left[0] + (q[1] - p[1]) * left[1] - 9.0).abs() < 5e-7);
        // (The ramp's middle, out beside it: to its right.)
        let mm = middle(&h.roads[ramp]).p;
        assert!((mm[0] - p[0]) * left[0] + (mm[1] - p[1]) * left[1] < -4.0);
    }
    // Eastbound (+x) to the south (-z: north is +z).
    const { assert!(EAST_Z < WEST_Z) };
}

#[test]
fn the_half_diamond_ramps_110_to_140_m_merging_at_one_end_and_meeting_the_street_at_the_other() {
    let h = road_hierarchy();
    let (off, on) = (&h.roads[OFF_RAMP], &h.roads[ON_RAMP]);
    assert_eq!(off.ends, [RoadEnd::Merge, RoadEnd::Join]);
    assert_eq!(on.ends, [RoadEnd::Join, RoadEnd::Merge]);
    for r in [off, on] {
        assert!(len(r) >= 110.0 && len(r) <= 140.0);
    }
    assert_eq!(off.points[0][1], EAST_Z);
    assert_eq!(on.points.last().unwrap()[1], WEST_Z);
    assert_eq!(*off.points.last().unwrap(), [STREET_X, EAST_Z - 25.0]);
    assert_eq!(on.points[0], [STREET_X, WEST_Z + 25.0]);
}
