//! Ported from web/tests/roads.test.ts: roads as drawn (`road_meshes.rs`): a lane off a road and a dead end, an older town's
//! straight streets, an avenue's median, the overview's decks and barrier.

use crate::geometry::Geo;
use crate::roads::markings::junction_stretches;
use crate::roads::motorway::MOTORWAY;
use crate::roads::road_meshes::*;
use client_base::protocol_town::{RoadKind, RoadPlan, WorldMeta};
use client_worldgen::junctions::JunctionCuts;
use client_worldgen::junctions_derive::{derive_junctions, plans_of};
use client_worldgen::road_hierarchy_fixture::*;
use client_worldgen::roads_basics::{SIDEWALK, lengths};
use client_worldgen::roads_index::RoadIndex;
use client_worldgen::roads_query::nearest;
use client_worldgen::roads_shapes::trim_joins;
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

fn road(points: Vec<[f64; 2]>, width: f64, ends: [&str; 2], kind: Option<&str>) -> RoadPlan {
    let mut v = json!({ "points": points, "width": width, "ends": ends });
    if let Some(k) = kind {
        v["kind"] = json!(k);
    }
    serde_json::from_value(v).unwrap()
}

fn verts(g: &Geo) -> Vec<[f64; 3]> {
    g.pos().chunks(3).map(|c| [c[0], c[1], c[2]]).collect()
}

/// A road along x at z = 50, and a lane off it to the south (+z) ending in a dead end: beginning at the road's kerb, as the
/// town's lanes do (`trim_joins`).
fn pair() -> Vec<RoadPlan> {
    let a = road(line(0.0, 50.0, 100.0, 50.0, 100), 7.0, ["out", "out"], None);
    let b = road(
        line(50.0, 50.0, 50.0, 90.0, 40),
        6.0,
        ["join", "dead"],
        None,
    );
    let t = trim_joins(&[a.clone(), b]);
    vec![a, t[1].clone()]
}

#[test]
fn sidewalks_stop_where_a_lane_meets_the_road() {
    let roads = pair();
    let plans = plans_of(&roads);
    let m = road_meshes(
        &roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Both,
        &plans,
        None,
        None,
    );
    let lane = &roads[1];
    let index = RoadIndex::new(&roads);
    // The lane begins at the road's kerb (its first point past it; they're a metre apart).
    assert!(lane.points[0][1] >= 50.0 + 3.5 - SIDEWALK);
    assert!(lane.points[0][1] < 50.0 + 3.5 - SIDEWALK + 1.0);
    assert!(!m.walk.pos().is_empty());
    for [x, y, z] in verts(&m.walk) {
        if y < WALK_Y - 0.001 {
            continue;
        }
        // Nothing of a sidewalk on the carriageway of either road (a little in from their kerbs).
        for (k, r) in roads.iter().enumerate() {
            assert!(index.distance(k, x, z, None) > r.width / 2.0 - SIDEWALK - 0.01);
        }
    }
    // The road's sidewalk on the lane's side is cut across the lane's mouth, kept elsewhere and across the road.
    let cuts = JunctionCuts::of(&plans);
    let south = Kerb::new(&roads[0], 0, -1, &index, &cuts);
    assert!(!south.open(50.0));
    assert!(south.open(20.0));
    assert!(Kerb::new(&roads[0], 0, 1, &index, &cuts).open(50.0));
    // The lane's sidewalks begin at the road's.
    assert!(!Kerb::new(lane, 1, 1, &index, &cuts).open(0.5));
    assert!(Kerb::new(lane, 1, 1, &index, &cuts).open(6.0));
}

#[test]
fn a_sidewalk_runs_up_to_a_crossing_on_both_sides_of_it() {
    // Two long straight roads crossing: a point each end, so a segment spans the whole road.
    let a = road(line(0.0, 50.0, 100.0, 50.0, 1), 7.0, ["out", "out"], None);
    let b = road(line(50.0, 0.0, 50.0, 100.0, 1), 7.0, ["out", "out"], None);
    let roads = vec![a, b];
    let plans = plans_of(&roads);
    let m = road_meshes(
        &roads,
        None,
        0.0,
        RoadMeshes::new(),
        Parts::Both,
        &plans,
        None,
        None,
    );
    let xs: Vec<f64> = verts(&m.walk)
        .into_iter()
        .filter(|[x, y, z]| {
            !((y - WALK_Y).abs() > 0.001 || *z < 52.15 || *z > 53.5 || *x < 0.0 || *x > 100.0)
        })
        .map(|p| p[0])
        .collect();
    // West and east of the crossing, not cut off whole.
    assert!(xs.iter().any(|x| *x < 46.0));
    assert!(xs.iter().any(|x| *x > 54.0));
    // Up to the crossing road's edge on either side, not short of it.
    assert!(xs.iter().any(|x| *x > 45.8 && *x < 46.6));
    assert!(xs.iter().any(|x| *x > 53.4 && *x < 54.2));
}

#[test]
fn a_dead_end_has_a_turning_circle() {
    let roads = pair();
    let lane = &roads[1];
    let index = RoadIndex::new(&roads);
    let cuts = JunctionCuts::of(&[]);
    let kerb = Kerb::new(lane, 1, 1, &index, &cuts);
    assert!(kerb.in_turning(50.0, 90.0));
    assert!(!kerb.open(kerb.length - 0.5));
    assert!(kerb.open(kerb.length / 2.0));
    // Its tiles: wider than the lane at the end.
    let tiles = road_tiles(std::slice::from_ref(lane), 100, 100);
    assert_eq!(tiles[90 * 100 + 54], 1);
    assert_eq!(tiles[70 * 100 + 54], 0);
}

#[test]
fn an_older_towns_streets_are_straight_roads() {
    let meta: WorldMeta =
        serde_json::from_value(json!({ "streets": [{ "x": 0, "z": 12, "w": 40, "d": 6 }] }))
            .unwrap();
    let world = super::world_of(&[], &meta, None, None, &json!({ "width": 40, "depth": 30 }));
    let roads = town_roads(&world);
    assert_eq!(
        &*roads,
        &[road(
            vec![[0.0, 15.0], [40.0, 15.0]],
            6.0,
            ["out", "out"],
            None
        )]
    );
    // Things on the sidewalk face the road: along +x, the left (smaller z) side faces +z.
    let index = RoadIndex::new(&roads);
    let cuts = JunctionCuts::of(&[]);
    let kerb = Kerb::new(&roads[0], 0, 1, &index, &cuts);
    assert!(kerb.yaw(10.0).abs() < 5e-3);
    assert_eq!(kerb.at(10.0, 0.0), [10.0, 12.0]);
}

fn drawn(roads: &[RoadPlan], plans: &[client_worldgen::junctions::JunctionPlan]) -> (Geo, Geo) {
    let m = road_meshes(
        roads,
        None,
        0.0,
        RoadMeshes {
            median: Some(Geo::new()),
            ..RoadMeshes::new()
        },
        Parts::Sidewalks,
        plans,
        None,
        None,
    );
    (m.walk, m.median.unwrap())
}

#[test]
fn an_avenues_median_grass_down_its_middle_as_wide_as_the_median_less_its_kerbs_cut_where_its_junctions_are()
 {
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    let avenue = &h.roads[AVENUE];
    let (_, median) = drawn(&h.roads, &plans);
    let grass = verts(&median);
    assert!(!grass.is_empty());
    let cut = junction_stretches(avenue, &plans, Some(&lengths(&avenue.points)));
    for [x, y, z] in &grass {
        assert!((y - WALK_Y).abs() < 5e-7);
        assert!((z - AVENUE_Z).abs() <= 1.3 - 0.14 + 1e-6);
        let s = nearest(&avenue.points, *x, *z, None).s;
        assert!(!cut.iter().any(|[a, b]| s > a + 1e-3 && s < b - 1e-3));
    }
    // (None on any other road.)
    assert!(grass.iter().all(|p| (p[2] - AVENUE_Z).abs() < 2.0));
}

#[test]
fn an_avenues_kerbs_along_both_its_sides_as_high_as_the_sidewalks_kerbs_and_across_its_ends_at_a_junction()
 {
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    let avenue = &h.roads[AVENUE];
    let (walk, _) = drawn(&h.roads, &plans);
    let kerbs: Vec<[f64; 3]> = verts(&walk)
        .into_iter()
        .filter(|[x, _, z]| (z - AVENUE_Z).abs() <= 1.3 + 1e-6 && *x > 20.0 && *x < 280.0)
        .collect();
    assert!(kerbs.iter().any(|p| p[2] > AVENUE_Z + 1.25));
    assert!(kerbs.iter().any(|p| p[2] < AVENUE_Z - 1.25));
    assert!((kerbs.iter().map(|p| p[1]).fold(f64::NEG_INFINITY, f64::max) - KERB_Y).abs() < 5e-7);
    // Its nose at the junction at x = 90: a face across it, from the road up to the kerb's top.
    let a = junction_stretches(avenue, &plans, None)
        .into_iter()
        .find(|[p, q]| *p < 89.5 && *q > 89.5)
        .unwrap()[0];
    let nose: Vec<[f64; 3]> = kerbs
        .iter()
        .copied()
        .filter(|p| (p[0] - (a + MOTORWAY_X0)).abs() < 0.2)
        .collect();
    assert!(
        nose.iter().any(|p| p[2] < AVENUE_Z - 1.0) && nose.iter().any(|p| p[2] > AVENUE_Z + 1.0)
    );
}

#[test]
fn no_median_without_one_in_its_kind_nor_when_only_the_surface_is_drawn() {
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    let others: Vec<RoadPlan> = h
        .roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Avenue))
        .cloned()
        .collect();
    let (_, median) = drawn(&others, &plans);
    assert!(median.empty());
    let m = road_meshes(
        &h.roads,
        None,
        0.0,
        RoadMeshes {
            median: Some(Geo::new()),
            ..RoadMeshes::new()
        },
        Parts::Surface,
        &plans,
        None,
        None,
    );
    assert!(m.median.unwrap().empty());
}

#[test]
fn the_overview_draws_the_decks_and_the_barrier_plainly_with_the_markings() {
    let h = road_hierarchy();
    let meta: WorldMeta = serde_json::from_value(json!({ "roads": h.roads })).unwrap();
    let mut world = super::world_of(
        &[],
        &meta,
        None,
        None,
        &json!({ "width": WIDTH, "depth": DEPTH }),
    );
    world.junctions = Some(derive_junctions(&h.roads));
    let mesh = town_road_mesh(&world);
    let marks = mesh.marks.expect("markings");
    let ys: Vec<f32> = marks.positions.iter().skip(1).step_by(3).copied().collect();
    // (The deck's parapet over the street; the markings at the road.)
    assert!(f64::from(ys.iter().copied().fold(f32::MIN, f32::max)) > MOTORWAY.clear + 0.5);
    // And the road climbs to the deck.
    let top = mesh
        .surface
        .positions
        .iter()
        .skip(1)
        .step_by(3)
        .copied()
        .fold(0.0_f32, f32::max);
    assert!((f64::from(top) - (MOTORWAY.clear + 0.012)).abs() < 5e-4);
}
