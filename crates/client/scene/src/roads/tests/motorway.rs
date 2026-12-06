//! Ported from web/tests/overpass.test.ts: the motorway as drawn (`motorway.rs`): its carriageways found as a pair and the
//! barrier between them; the decks' heights on a world with no built surface; the direction signs; `road_heights_of`.
//! (The overpass's slab, parapets and piers are `street.ts`'s, S-06: not ported here.)

use crate::geometry::Geo;
use crate::roads::motorway::*;
use crate::roads::road_meshes::{ROAD_Y, RoadLevels, road_heights_of};
use client_base::protocol_town::{RoadPlan, WorldMeta};
use client_worldgen::road_hierarchy_fixture::*;
use client_worldgen::roads_index::raised_spans;
use client_worldgen::roads_query::nearest;
use serde_json::json;

fn line(x0: f64, z0: f64, x1: f64, z1: f64, n: usize) -> Vec<[f64; 2]> {
    (0..=n)
        .map(|i| {
            [
                x0 + ((x1 - x0) * i as f64) / n as f64,
                z0 + ((z1 - z0) * i as f64) / n as f64,
            ]
        })
        .collect()
}

fn plan(points: Vec<[f64; 2]>, width: f64, kind: Option<&str>, oneway: Option<i8>) -> RoadPlan {
    let mut v = json!({ "points": points, "width": width, "ends": ["out", "out"] });
    if let Some(k) = kind {
        v["kind"] = json!(k);
    }
    if let Some(o) = oneway {
        v["oneway"] = json!(o);
    }
    serde_json::from_value(v).unwrap()
}

#[test]
fn a_motorways_two_carriageways_are_found_as_a_pair_each_with_the_other_on_its_inside() {
    let h = road_hierarchy();
    let pairs = motorway_pairs(&h.roads);
    assert_eq!(pairs[&MOTORWAY_EAST].other, MOTORWAY_WEST);
    assert_eq!(pairs[&MOTORWAY_WEST].other, MOTORWAY_EAST);
    assert_eq!(pairs.len(), 2);
    // (Both run along +x: `inside_of`'s +1, (z, -x), is -z, their right as the game shows it.)
    assert_eq!(inside_of(&h.roads, MOTORWAY_EAST), -1);
    assert_eq!(inside_of(&h.roads, MOTORWAY_WEST), 1);
}

#[test]
fn a_lone_carriageway_or_a_two_way_road_has_its_inside_on_the_left_of_the_way_its_cars_go() {
    let lone = plan(
        line(0.0, 0.0, 100.0, 0.0, 100),
        9.0,
        Some("motorway"),
        Some(-1),
    );
    assert_eq!(motorway_pairs(std::slice::from_ref(&lone)).len(), 0);
    assert_eq!(inside_of(std::slice::from_ref(&lone), 0), 1);
    assert_eq!(
        inside_of(
            &[RoadPlan {
                oneway: Some(1),
                ..lone
            }],
            0
        ),
        -1
    );
}

#[test]
fn the_barrier_runs_down_the_line_between_them_edge_to_edge_once() {
    let h = road_hierarchy();
    let all = all_barriers(&h.roads);
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].runs.len(), 1);
    let run = &all[0].runs[0];
    for p in run {
        assert!((p.z - (EAST_Z + WEST_Z) / 2.0).abs() < 5e-7);
        assert!(p.verge.abs() < 5e-7);
    }
    assert!(run[0].x < MOTORWAY_X0 + 3.0);
    assert!(run.last().unwrap().x > MOTORWAY_X1 - 3.0);
}

#[test]
fn the_barrier_concrete_as_high_as_a_barrier_as_wide_at_its_foot_closed_at_its_ends() {
    let h = road_hierarchy();
    let mut g = Geo::new();
    let run: Vec<BarrierPoint> = all_barriers(&h.roads)[0].runs[0][..10].to_vec();
    barrier(&mut g, &run, &|_| 2.0, false);
    let ps: Vec<[f64; 3]> = g.pos().chunks(3).map(|c| [c[0], c[1], c[2]]).collect();
    let min = |f: &dyn Fn(&[f64; 3]) -> f64| ps.iter().map(f).fold(f64::INFINITY, f64::min);
    let max = |f: &dyn Fn(&[f64; 3]) -> f64| ps.iter().map(f).fold(f64::NEG_INFINITY, f64::max);
    assert!((min(&|p| p[1]) - 2.0).abs() < 5e-7);
    assert!((max(&|p| p[1]) - (2.0 + MOTORWAY.high)).abs() < 5e-7);
    let mid = (EAST_Z + WEST_Z) / 2.0;
    assert!((min(&|p| p[2] - mid) + MOTORWAY.base / 2.0).abs() < 5e-7);
    assert!((max(&|p| p[2] - mid) - MOTORWAY.base / 2.0).abs() < 5e-7);
    // Every face's normal points out of it: away from the line, or up, or out of its ends.
    for i in (0..g.idx().len()).step_by(3) {
        let k = g.idx()[i] as usize;
        let (p, n) = (&g.pos()[k * 3..k * 3 + 3], &g.nor()[k * 3..k * 3 + 3]);
        let out = (p[2] - mid) * n[2]
            + (p[1] - 2.0 - MOTORWAY.high / 2.0) * n[1] * 0.2
            + (p[0] - (run[0].x + run.last().unwrap().x) / 2.0) * n[0];
        assert!(out > -1e-6);
    }
}

#[test]
fn deck_levels_none_raised_none() {
    assert!(deck_levels(&[plan(line(0.0, 0.0, 100.0, 0.0, 100), 7.0, None, None)]).is_none());
}

#[test]
fn a_raised_stretch_clear_of_the_street_under_it_climbing_to_it_at_its_grade_on_the_ground_far_off()
{
    let h = road_hierarchy();
    let levels = deck_levels(&h.roads).unwrap();
    let east = &h.roads[MOTORWAY_EAST];
    let [a, b] = raised_spans(east)[0];
    for s in [a, (a + b) / 2.0, b] {
        assert!((levels.road(east, s) - MOTORWAY.clear).abs() < 5e-7);
    }
    assert_eq!(levels.road(east, RIVER_X), 0.0);
    // (Climbing no steeper than about twice its grade, smoothed.)
    let mut s = 0.0;
    while s < a {
        assert!((levels.road(east, s + 2.0) - levels.road(east, s)).abs() / 2.0 < 0.05 * 1.6);
        s += 2.0;
    }
    // The street under it stays on the ground.
    assert_eq!(levels.road(&h.roads[BRIDGE_STREET], EAST_Z - AVENUE_Z), 0.0);
    assert_eq!(levels.junction(STREET_X, AVENUE_Z), 0.0);
}

#[test]
fn a_ramp_from_its_carriageways_height_where_it_merges_down_to_the_ground_at_the_street() {
    let h = road_hierarchy();
    let levels = deck_levels(&h.roads).unwrap();
    let (off, on) = (&h.roads[OFF_RAMP], &h.roads[ON_RAMP]);
    let east = &h.roads[MOTORWAY_EAST];
    assert!((levels.road(off, 0.0) - levels.road(east, 20.0 - MOTORWAY_X0)).abs() < 5e-7);
    assert_eq!(levels.road(off, 1e6), 0.0);
    assert_eq!(levels.road(on, 0.0), 0.0);
}

#[test]
fn stretches_up_off_the_ground_and_less_what_is_cut() {
    let h = road_hierarchy();
    let levels = deck_levels(&h.roads).unwrap();
    let east = &h.roads[MOTORWAY_EAST];
    let lifted = lifted_stretches(east, &levels);
    assert_eq!(lifted.len(), 1);
    let [a, b] = raised_spans(east)[0];
    assert!(lifted[0][0] < a);
    assert!(lifted[0][1] > b);
    assert_eq!(
        without(&lifted, &[[a, b]], 0.05),
        vec![[lifted[0][0], a], [b, lifted[0][1]]]
    );
}

#[test]
fn signs_in_the_off_ramps_gore_and_by_the_on_ramp_at_the_street_off_every_road_facing_the_traffic_coming()
 {
    let h = road_hierarchy();
    let spots = sign_spots(&h.roads, None);
    assert_eq!(spots.len(), 2);
    for p in &spots {
        for r in &h.roads {
            assert!(nearest(&r.points, p.x, p.z, None).dist > r.width / 2.0 + 0.5);
        }
    }
    let (gore, entry) = (spots[0], spots[1]);
    // (The gore between the eastbound carriageway and the off-ramp, past where they part; its traffic going +x.)
    assert!(gore.z < EAST_Z - 4.5);
    assert!(gore.x > 110.0);
    assert!(gore.x < STREET_X);
    assert!(gore.yaw.sin() < -0.5);
    // (By the on-ramp's start at the street, its cars going -x: facing +x.)
    assert!((entry.x - STREET_X).hypot(entry.z - (WEST_Z + 25.0)) < 15.0);
    assert!(entry.yaw.sin() > 0.5);
}

#[test]
fn signs_before_an_exit_along_its_carriageway_where_it_runs_that_far_outside_its_shoulder() {
    // (The fixture's off-ramp moved 400 m on: the eastbound carriageway made long enough before it.)
    let h = road_hierarchy();
    let shift = |r: &RoadPlan| RoadPlan {
        points: r.points.iter().map(|[x, z]| [x + 400.0, *z]).collect(),
        ..r.clone()
    };
    let east = RoadPlan {
        points: line(0.0, EAST_Z, 900.0, EAST_Z, 900),
        raised: None,
        bridge: None,
        crosses: None,
        ..h.roads[MOTORWAY_EAST].clone()
    };
    let west = RoadPlan {
        points: line(0.0, WEST_Z, 900.0, WEST_Z, 900),
        oneway: Some(-1),
        ..east.clone()
    };
    let roads = vec![east, west, shift(&h.roads[OFF_RAMP])];
    let before: Vec<SignSpot> = sign_spots(&roads, None)
        .into_iter()
        .filter(|p| p.x < 420.0)
        .collect();
    let mut gaps: Vec<i64> = before
        .iter()
        .map(|p| (420.0 - p.x).round() as i64)
        .collect();
    gaps.sort_unstable();
    assert_eq!(gaps, [150, 300]);
    // (Outside: away from the westbound carriageway, at -z.)
    for p in &before {
        assert!(p.z < EAST_Z - 4.5);
    }
}

#[test]
fn step_2s_outline_on_the_motorways_deck_over_the_street_not_on_the_ground_under_it() {
    let h = road_hierarchy();
    let meta: WorldMeta = serde_json::from_value(json!({ "roads": h.roads })).unwrap();
    let world = super::world_of(
        &[],
        &meta,
        None,
        None,
        &json!({ "width": 400, "depth": 300 }),
    );
    let heights = road_heights_of(&world).unwrap();
    let east = &h.roads[MOTORWAY_EAST];
    // (Its line as the editor has it: a copy of the road's points.)
    let along = heights.of(&east.points).unwrap();
    let [a, b] = raised_spans(east)[0];
    assert!((along((a + b) / 2.0) - (MOTORWAY.clear + ROAD_Y)).abs() < 5e-7);
    assert!((along(RIVER_X) - ROAD_Y).abs() < 5e-7);
    // The street under it: on the ground.
    assert!(
        (heights.of(&h.roads[BRIDGE_STREET].points).unwrap()(EAST_Z - AVENUE_Z) - ROAD_Y).abs()
            < 5e-7
    );
    // A line the town has no road along: none.
    assert!(heights.of(&line(0.0, 0.0, 50.0, 0.0, 5)).is_none());
    let none: WorldMeta = serde_json::from_value(json!({ "roads": [] })).unwrap();
    assert!(
        road_heights_of(&super::world_of(
            &[],
            &none,
            None,
            None,
            &json!({ "width": 400, "depth": 300 })
        ))
        .is_none()
    );
}
