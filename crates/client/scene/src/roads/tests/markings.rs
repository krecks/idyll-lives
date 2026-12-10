//! The lines painted along the roads (`markings.rs`): each kind's lanes and lines
//! across, none on a two-way street, none across a junction, the motorway's edge lines broken where a ramp leaves it, a
//! one-way road's arrows pointing the way its cars go. On the road hierarchy's fixture.

use crate::geometry::Geo;
use crate::roads::markings::*;
use crate::roads::motorway::MOTORWAY;
use crate::roads::road_meshes::MARK_Y;
use client_base::protocol_town::RoadPlan;
use client_worldgen::junctions::{JunctionPlan, carriageway};
use client_worldgen::junctions_derive::plans_of;
use client_worldgen::road_hierarchy_fixture::*;
use client_worldgen::roads_basics::{SIDEWALK, lengths, point_at};
use client_worldgen::roads_query::nearest;
use serde_json::json;

/// A straight line from (x0, z0) to (x1, z1) in `n` steps (n + 1 points).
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

/// The vertices of a mesh, as (x, y, z).
fn points(g: &Geo) -> Vec<[f64; 3]> {
    g.pos().chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

fn plan(points: Vec<[f64; 2]>, kind: &str, oneway: Option<i8>) -> RoadPlan {
    let mut v = json!({ "points": points, "width": 7, "ends": ["out", "out"], "kind": kind });
    if let Some(o) = oneway {
        v["oneway"] = json!(o);
    }
    serde_json::from_value(v).unwrap()
}

struct Fixture {
    roads: Vec<RoadPlan>,
    plans: Vec<JunctionPlan>,
}

fn fixture() -> Fixture {
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    Fixture {
        roads: h.roads,
        plans,
    }
}

/// The markings `road_markings` paints on the fixture's road `ri` alone (the others there for its pair and its gore).
fn marks_of(f: &Fixture, ri: usize) -> Vec<[f64; 3]> {
    let mut only: Vec<RoadPlan> = f
        .roads
        .iter()
        .enumerate()
        .map(|(i, r)| {
            if i == ri {
                r.clone()
            } else {
                RoadPlan {
                    kind: Some(client_base::protocol_town::RoadKind::Street),
                    oneway: None,
                    ..r.clone()
                }
            }
        })
        .collect();
    // (The pair and the ramps kept as they are: a motorway's inside and its gore are found by them.)
    for k in [MOTORWAY_EAST, MOTORWAY_WEST, OFF_RAMP, ON_RAMP] {
        only[k] = f.roads[k].clone();
    }
    let mut g = Geo::new();
    road_markings(&only, &mut g, &f.plans, None, None);
    let road = &f.roads[ri];
    points(&g)
        .into_iter()
        .filter(|[x, _, z]| nearest(&road.points, *x, *z, None).dist <= road.width / 2.0 + 0.01)
        .collect()
}

#[test]
fn a_two_way_street_lane_or_country_road_is_left_unmarked() {
    let f = fixture();
    for kind in ["street", "lane", "country", "trail"] {
        assert!(lane_layout(&[plan(line(0.0, 0.0, 50.0, 0.0, 50), kind, None)], 0).is_none());
    }
    let mut g = Geo::new();
    road_markings(
        &[f.roads[BRIDGE_STREET].clone(), f.roads[CROSS_WEST].clone()],
        &mut g,
        &[],
        None,
        None,
    );
    assert!(g.empty());
}

#[test]
fn an_avenue_two_lanes_each_way_between_its_kerbs_and_its_median_a_dashed_line_between_each_two_going_the_same_way()
 {
    let f = fixture();
    let lay = lane_layout(&f.roads, AVENUE).unwrap();
    let half = carriageway(&f.roads[AVENUE]) / 2.0;
    assert_eq!(lay.lanes.len(), 4);
    // (Cars going along its points keep right as the game shows it, +; those coming back on its left.)
    for l in &lay.lanes {
        assert!(l.off.abs() > 1.3);
        assert!(l.off.abs() < half);
        assert_eq!(l.off.signum() as i8, l.way);
    }
    assert_eq!(lay.dividers.len(), 2);
    for d in &lay.dividers {
        assert!((d.abs() - (1.3 + half) / 2.0).abs() < 5e-10);
    }
    assert!(lay.edges.is_empty());
    assert_eq!(lay.dash, Dash::Town);
}

#[test]
fn a_motorway_carriageway_its_lanes_from_its_inside_towards_its_pair_the_shoulder_outside_them_an_edge_line_each_side()
 {
    let f = fixture();
    for ri in [MOTORWAY_EAST, MOTORWAY_WEST] {
        let lay = lane_layout(&f.roads, ri).unwrap();
        let road = &f.roads[ri];
        // (The pair's middle, from this one's: `Lane.off`'s + is (z, -x) of the way along, here -z.)
        let towards = if ri == MOTORWAY_EAST {
            WEST_Z - EAST_Z
        } else {
            EAST_Z - WEST_Z
        };
        let inside = -towards.signum();
        assert_eq!(lay.lanes.len(), 2);
        for l in &lay.lanes {
            assert_eq!(l.way, road.oneway.unwrap());
        }
        // The first lane by the barrier, then the second, the shoulder (2 m or so) outside them.
        let mut offs: Vec<f64> = lay.lanes.iter().map(|l| l.off * inside).collect();
        offs.sort_by(|a, b| b.partial_cmp(a).unwrap());
        assert!((offs[0] - (road.width / 2.0 - MOTORWAY.inner - MOTORWAY.lane / 2.0)).abs() < 5e-7);
        assert!((offs[0] - offs[1] - MOTORWAY.lane).abs() < 5e-7);
        let (inner, outer) = (lay.edges[0] * inside, lay.edges[1] * inside);
        assert!(inner > offs[0]);
        assert!(outer < offs[1]);
        assert!(outer + road.width / 2.0 > 1.2);
        assert_eq!(lay.dividers.len(), 1);
        assert_eq!(lay.dash, Dash::Motorway);
    }
}

#[test]
fn a_ramp_one_lane_between_two_edge_lines_a_one_way_street_one_lane_no_lines() {
    let f = fixture();
    let ramp = lane_layout(&f.roads, OFF_RAMP).unwrap();
    assert_eq!(ramp.lanes, vec![Lane { off: 0.0, way: 1 }]);
    assert_eq!(ramp.edges.len(), 2);
    for e in &ramp.edges {
        assert!(e.abs() < f.roads[OFF_RAMP].width / 2.0);
    }
    assert_eq!(
        lane_layout(&f.roads, LOOP[3]),
        Some(LaneLayout {
            lanes: vec![Lane { off: 0.0, way: -1 }],
            dividers: vec![],
            edges: vec![],
            dash: Dash::Town
        })
    );
}

#[test]
fn none_across_a_junction() {
    let f = fixture();
    for ri in [AVENUE, OFF_RAMP, LOOP[0], LOOP[1], LOOP[2], LOOP[3]] {
        let road = &f.roads[ri];
        let cut = junction_stretches(road, &f.plans, None);
        // (The avenue's: its two cross streets, and Bridge Street's end on it.)
        if ri == AVENUE {
            assert_eq!(cut.len(), 3);
        }
        for [x, _, z] in marks_of(&f, ri) {
            let s = nearest(&road.points, x, z, None).s;
            assert!(!cut.iter().any(|[a, b]| s > a + 0.6 && s < b - 0.6));
        }
    }
}

#[test]
fn on_the_road_a_hair_over_it() {
    let f = fixture();
    for ri in [AVENUE, MOTORWAY_EAST, ON_RAMP] {
        let ms = marks_of(&f, ri);
        assert!(!ms.is_empty());
        for [_, y, _] in ms {
            assert!((y - MARK_Y).abs() < 5e-7);
        }
    }
}

#[test]
fn the_motorways_edge_lines_break_where_a_ramp_runs_on_it_and_the_ramps_where_it_runs_on_the_motorway()
 {
    let f = fixture();
    let (east, off) = (&f.roads[MOTORWAY_EAST], &f.roads[OFF_RAMP]);
    // (Where the off-ramp's surface lies over the carriageway, its first 20 m or so: well inside it, a line's pieces 2 m
    // long, each drawn or not by its middle.)
    let on_both = |x: f64, z: f64| {
        nearest(&east.points, x, z, None).dist < east.width / 2.0 - 0.1
            && nearest(&off.points, x, z, None).dist < off.width / 2.0 - 0.6
    };
    assert_eq!(
        marks_of(&f, MOTORWAY_EAST)
            .iter()
            .filter(|[x, _, z]| on_both(*x, *z) && (z - EAST_Z).abs() > 2.0)
            .count(),
        0
    );
    assert_eq!(
        marks_of(&f, OFF_RAMP)
            .iter()
            .filter(|[x, _, z]| on_both(*x, *z))
            .count(),
        0
    );
    // Away from the ramps, both edge lines run on.
    let far: Vec<[f64; 3]> = marks_of(&f, MOTORWAY_EAST)
        .into_iter()
        .filter(|[x, _, _]| *x > 250.0 && *x < 300.0)
        .collect();
    assert!(far.iter().any(|[_, _, z]| *z > EAST_Z + 3.0));
    assert!(far.iter().any(|[_, _, z]| *z < EAST_Z - 3.0));
}

#[test]
fn a_one_way_roads_arrows_point_the_way_its_cars_go_every_40_m_or_so() {
    for way in [1i8, -1] {
        let mut g = Geo::new();
        road_markings(
            &[plan(line(0.0, 0.0, 100.0, 0.0, 100), "street", Some(way))],
            &mut g,
            &[],
            None,
            None,
        );
        let xs: Vec<f64> = points(&g).iter().map(|p| p[0]).collect();
        assert!(!xs.is_empty());
        // (Arrows at 20 and 60 m, their heads ahead of their middles.)
        let mean = xs.iter().sum::<f64>() / xs.len() as f64;
        assert_eq!(
            (mean - (ARROW_EVERY / 2.0 + ARROW_EVERY * 1.5) / 2.0).signum() as i8,
            way
        );
        // Down the lane's middle, the carriageway's (one lane).
        for [_, _, z] in points(&g) {
            assert!(z.abs() < 0.5);
        }
    }
}

#[test]
fn the_fixture_is_laid_out_as_the_markings_expect_a_sanity_check_of_its_widths() {
    let f = fixture();
    assert!((carriageway(&f.roads[AVENUE]) - (14.0 - 2.0 * SIDEWALK)).abs() < 5e-7);
    let ls = lengths(&f.roads[MOTORWAY_EAST].points);
    assert_eq!(
        point_at(
            &f.roads[MOTORWAY_EAST].points,
            ls.last().unwrap() / 2.0,
            &ls
        )
        .p[1],
        EAST_Z
    );
}

#[test]
fn narrow_unlit_t_junction_on_an_avenue_does_not_carve_out_cross_arm_reach() {
    use client_worldgen::junctions_derive::plans_of;
    let ave: RoadPlan = serde_json::from_value(serde_json::json!({
        "points": [[0.0, 50.0], [100.0, 50.0]],
        "width": 14.0,
        "kind": "avenue",
        "ends": ["out", "out"]
    }))
    .unwrap();
    let lane: RoadPlan = serde_json::from_value(serde_json::json!({
        "points": [[50.0, 50.0], [50.0, 100.0]],
        "width": 5.0,
        "kind": "lane",
        "ends": ["join", "dead"]
    }))
    .unwrap();
    let roads = [ave, lane];
    let plans = plans_of(&roads);
    let cuts = junction_stretches(&roads[0], &plans, None);
    assert_eq!(cuts.len(), 1);
    let east = cuts[0][1] - 50.0;
    let span = cuts[0][1] - cuts[0][0];
    assert!(
        east < 6.6 && span < 16.5,
        "unlit narrow T-junction cut east={east}m, total={span}m (cuts={cuts:?})"
    );
}
