//! The junctions as drawn, their markings and the stop lines across every lane: each junction's pad of asphalt with a kerb return round each corner, the sidewalk turning the corner,
//! where the roads' own sidewalks stop for it, and the stop lines and crosswalks on its arms. The junction plans themselves
//! are `worldgen::junctions`'s tests.

use crate::geometry::Geo;
use crate::roads::road_meshes::*;
use client_base::protocol_town::{RoadPlan, WorldMeta};
use client_worldgen::junctions::{
    JunctionCuts, JunctionPlan, KERB_RETURN, carriageway, junctions_of, plan_junctions,
};
use client_worldgen::junctions_derive::{derive_junctions, plans_of};
use client_worldgen::road_hierarchy_fixture::{AVENUE, road_hierarchy};
use client_worldgen::roads_basics::SIDEWALK;
use client_worldgen::roads_index::RoadIndex;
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

fn plan(
    points: Vec<[f64; 2]>,
    width: f64,
    ends: [&str; 2],
    kind: Option<&str>,
    oneway: Option<i8>,
) -> RoadPlan {
    let mut v = json!({ "points": points, "width": width, "ends": ends });
    if let Some(k) = kind {
        v["kind"] = json!(k);
    }
    if let Some(o) = oneway {
        v["oneway"] = json!(o);
    }
    serde_json::from_value(v).unwrap()
}

fn street() -> RoadPlan {
    plan(
        line(0.0, 50.0, 100.0, 50.0, 100),
        7.0,
        ["out", "out"],
        None,
        None,
    )
}
/// A street along x at z = 50; a lane off it to the south (+z), begun at its kerb (`trim_joins`).
fn t_roads() -> Vec<RoadPlan> {
    trim_joins(&[
        street(),
        plan(
            line(50.0, 50.0, 50.0, 90.0, 40),
            7.0,
            ["join", "dead"],
            Some("lane"),
            None,
        ),
    ])
}
/// Two streets crossing at (50, 50).
fn cross_roads() -> Vec<RoadPlan> {
    vec![
        street(),
        plan(
            line(50.0, 0.0, 50.0, 100.0, 100),
            7.0,
            ["out", "out"],
            None,
            None,
        ),
    ]
}
/// A country road (no sidewalks) from the south ending on the street's middle, as the worlds' do.
fn country_roads() -> Vec<RoadPlan> {
    vec![
        street(),
        plan(
            line(50.0, 50.0, 50.0, 100.0, 50),
            7.0,
            ["join", "out"],
            Some("country"),
            None,
        ),
    ]
}
/// Half a street's carriageway (kerb to kerb, the sidewalks either side).
const HALF: f64 = 3.5 - SIDEWALK;

type Tri = [[f64; 2]; 3];

/// The triangles of a mesh lying flat at height `y`, as (x, z) corners.
fn flat(g: &Geo, y: f64) -> Vec<Tri> {
    let (pos, nor, idx) = (g.pos(), g.nor(), g.idx());
    let mut out = Vec::new();
    for i in (0..idx.len()).step_by(3) {
        let v = [idx[i] as usize, idx[i + 1] as usize, idx[i + 2] as usize];
        if v.iter().any(|k| (pos[k * 3 + 1] - y).abs() > 1e-4) || nor[v[0] * 3 + 1] < 0.99 {
            continue;
        }
        out.push(v.map(|k| [pos[k * 3], pos[k * 3 + 2]]));
    }
    out
}

/// Whether a point is on one of the triangles.
fn covered(tris: &[Tri], x: f64, z: f64) -> bool {
    tris.iter().any(|[a, b, c]| {
        let s = |p: [f64; 2], q: [f64; 2]| (q[0] - p[0]) * (z - p[1]) - (q[1] - p[1]) * (x - p[0]);
        let (d0, d1, d2) = (s(*a, *b), s(*b, *c), s(*c, *a));
        (d0 >= -1e-9 && d1 >= -1e-9 && d2 >= -1e-9) || (d0 <= 1e-9 && d1 <= 1e-9 && d2 <= 1e-9)
    })
}

/// The junction (as drawn) of a set of roads: the only one.
fn only(roads: &[RoadPlan]) -> JunctionPlan {
    let mut plans = plans_of(roads);
    assert_eq!(plans.len(), 1);
    plans.remove(0)
}

fn meshes(roads: &[RoadPlan], parts: Parts, plans: &[JunctionPlan], marks: bool) -> RoadMeshes {
    road_meshes(
        roads,
        None,
        0.0,
        RoadMeshes {
            marks: marks.then(Geo::new),
            ..RoadMeshes::new()
        },
        parts,
        plans,
        None,
        None,
    )
}

#[test]
fn a_t_a_kerb_return_round_each_corner_off_the_lane_none_across_the_street() {
    let t = t_roads();
    let j = only(&t);
    assert_eq!(j.corners.len(), 2);
    for c in &j.corners {
        // The arcs' middles: `KERB_RETURN` out from both kerbs, south of the street either side of the lane.
        assert!((c.o[0].abs() - (HALF + KERB_RETURN)).abs() < 0.05);
        assert!((c.o[1] - (HALF + KERB_RETURN)).abs() < 0.05);
        assert!(c.walk);
    }
    let m = meshes(&t, Parts::Both, &plans_of(&t), false);
    let (pad, walks) = (flat(&m.surface, ROAD_Y), flat(&m.walk, WALK_Y));
    for sx in [1.0_f64, -1.0] {
        let (ox, oz) = (50.0 + sx * (HALF + KERB_RETURN), 50.0 + HALF + KERB_RETURN);
        // Round the corner: asphalt on the road's side of the arc, a sidewalk on the land's.
        let out = |r: f64| {
            (
                ox - sx * r * std::f64::consts::FRAC_1_SQRT_2,
                oz - r * std::f64::consts::FRAC_1_SQRT_2,
            )
        };
        let (px, pz) = out(KERB_RETURN + 0.3);
        assert!(covered(&pad, px, pz));
        let (wx, wz) = out(KERB_RETURN - 0.4);
        assert!(covered(&walks, wx, wz));
        // No sidewalk on the carriageway past the arc, and the square corner of old is gone.
        assert!(!covered(&walks, px, pz));
        assert!(!covered(
            &walks,
            50.0 + sx * (HALF + 0.3),
            50.0 + HALF + 0.3
        ));
    }
    // The street's sidewalk across from the lane runs on unbroken.
    let plans = plans_of(&t);
    let cuts = JunctionCuts::of(&plans);
    let index = RoadIndex::new(&t);
    let north = Kerb::new(&t[0], 0, 1, &index, &cuts);
    assert!([40.0, 50.0, 60.0].iter().all(|s| north.open(*s)));
    // On the lane's side it stops where the arcs begin, and runs again past them.
    let south = Kerb::new(&t[0], 0, -1, &index, &cuts);
    assert!(!south.open(50.0 + HALF + KERB_RETURN - 0.3));
    assert!(south.open(50.0 + HALF + KERB_RETURN + 0.3));
}

#[test]
fn a_crossroads_four_corners_a_pad_joining_the_four_carriageways() {
    let c = cross_roads();
    let j = only(&c);
    assert_eq!(j.corners.len(), 4);
    let cross = plans_of(&c);
    let m = meshes(&c, Parts::Both, &cross, false);
    let pad = flat(&m.surface, ROAD_Y);
    // The middle, and out along each arm to its crosswalk.
    for [dx, dz] in [[0.0, 0.0], [8.0, 0.0], [-8.0, 0.0], [0.0, 8.0], [0.0, -8.0]] {
        assert!(covered(&pad, 50.0 + dx, 50.0 + dz));
    }
    let walks = flat(&m.walk, WALK_Y);
    // Each corner's sidewalk at the land's corner.
    for [sx, sz] in [[1.0, 1.0], [1.0, -1.0], [-1.0, 1.0], [-1.0, -1.0]] {
        assert!(covered(&walks, 50.0 + sx * 3.3, 50.0 + sz * 3.3));
    }
}

#[test]
fn a_country_t_the_streets_sidewalk_stops_at_the_country_roads_mouth_and_only_there() {
    let country = country_roads();
    let stops = walk_stops(&country);
    // The country road begun at the street's kerb (the sidewalks don't stop for it across the street).
    assert!(stops[1].points[0][1] >= 50.0 + HALF - 0.01);
    let index = RoadIndex::new(&stops);
    let plans = plan_junctions(&derive_junctions(&country), &country);
    let walk = meshes(&stops, Parts::Sidewalks, &plans, false).walk;
    let walks = flat(&walk, WALK_Y);
    // South (the country road's side): none across its mouth; north: unbroken.
    assert!(!covered(&walks, 50.0, 50.0 + HALF + SIDEWALK / 2.0));
    assert!(covered(&walks, 50.0, 50.0 - HALF - SIDEWALK / 2.0));
    let cuts = JunctionCuts::of(&plans);
    assert!(!Kerb::new(&country[0], 0, -1, &index, &cuts).open(50.0));
    assert!(Kerb::new(&country[0], 0, 1, &index, &cuts).open(50.0));
    // The kerb returns round from the street's kerb into the country road's edge.
    let j = &plans[0];
    assert_eq!(j.corners.len(), 2);
    for c in &j.corners {
        assert!((c.o[0].abs() - (3.5 + KERB_RETURN)).abs() < 0.05);
        assert!((c.o[1] - (HALF + KERB_RETURN)).abs() < 0.05);
    }
    // No sidewalk along the country road itself, past the corners.
    assert!(!covered(&walks, 50.0 + 3.5 + 0.5, 50.0 + 14.0));
}

fn paint(roads: &[RoadPlan], plans: &[JunctionPlan]) -> Vec<Tri> {
    flat(
        meshes(roads, Parts::Surface, plans, true)
            .marks
            .as_ref()
            .unwrap(),
        MARK_Y,
    )
}

#[test]
fn a_stop_line_across_the_half_coming_in_at_the_arms_stop_a_zebra_across_the_whole_between_its_crosswalks_ends()
 {
    let c = cross_roads();
    let j = only(&c);
    let lane = j
        .arms
        .iter()
        .find(|a| a.road == 1.0 && a.dir[1] > 0.0)
        .unwrap();
    let marks = paint(&c, &plans_of(&c));
    // The north arm runs north (+z, as the game shows it): those coming in drive south on its west (-x) half (on their
    // right, sim-core `cars::right_of`).
    let z = 50.0 + lane.stop - 0.15;
    assert!(covered(&marks, 50.0 - HALF / 2.0, z));
    assert!(!covered(&marks, 50.0 + HALF / 2.0, z));
    assert!(!covered(&marks, 50.0 - HALF / 2.0, 50.0 + lane.stop + 0.1));
    // The zebra's stripes run the way of the arm, across the whole carriageway.
    let mid = 50.0 + (lane.walk_from + lane.walk_to) / 2.0;
    let across: Vec<bool> = (0..81)
        .map(|k| {
            covered(
                &marks,
                50.0 - HALF + (2.0 * HALF * f64::from(k)) / 80.0,
                mid,
            )
        })
        .collect();
    let stripes = across
        .iter()
        .enumerate()
        .filter(|(k, on)| **on && (*k == 0 || !across[k - 1]))
        .count();
    assert!(stripes >= 3);
    assert!(across.iter().enumerate().any(|(k, on)| *on && k < 20));
    assert!(across.iter().enumerate().any(|(k, on)| *on && k > 60));
    // Nothing in the junction's box.
    assert!(!covered(&marks, 50.0, 50.0 + 2.0));
}

#[test]
fn a_t_giving_way_a_zebra_and_its_stop_line_on_one_of_the_streets_arms_nothing_across_the_lane() {
    let t = t_roads();
    let j = only(&t);
    let west = j.arms.iter().find(|a| a.dir[0] < -0.9).unwrap();
    let east = j.arms.iter().find(|a| a.dir[0] > 0.9).unwrap();
    let lane = j.arms.iter().find(|a| a.road == 1.0).unwrap();
    let marks = paint(&t, &plans_of(&t));
    // (Painted anywhere across the carriageway, `along` m out the arm's way `dir`.)
    let across = |dir: [f64; 2], along: f64| {
        (0..41)
            .map(|k| -HALF + (2.0 * HALF * f64::from(k)) / 40.0)
            .any(|c| {
                covered(
                    &marks,
                    50.0 + dir[0] * along - dir[1] * c,
                    50.0 + dir[1] * along + dir[0] * c,
                )
            })
    };
    // West: the zebra across the street, and the stop line on its south (-z) half (those coming in east, keeping right).
    assert!(across(west.dir, (west.walk_from + west.walk_to) / 2.0));
    assert!(covered(&marks, 50.0 - west.stop + 0.15, 50.0 - HALF / 2.0));
    // East and across the lane: nothing.
    assert!(!across(east.dir, (east.walk_from + east.walk_to) / 2.0));
    assert!(!across(east.dir, east.stop - 0.15));
    assert!(!across(lane.dir, (lane.walk_from + lane.walk_to) / 2.0));
    assert!(!across(lane.dir, lane.stop - 0.15));
}

#[test]
fn on_a_country_roads_arm_only_a_stop_line_and_only_while_its_lit() {
    let country = country_roads();
    let derived = derive_junctions(&country);
    let plans = plan_junctions(&derived, &country);
    let c = plans[0].arms.iter().find(|a| a.road == 1.0).unwrap();
    let marks = paint(&country, &plans);
    // (Those coming in going -z keep right: its -x half.)
    assert!(covered(&marks, 50.0 - 1.5, 50.0 + c.stop - 0.15));
    assert!(!covered(
        &marks,
        50.0,
        50.0 + (c.walk_from + c.walk_to) / 2.0
    ));
    let unlit: Vec<_> = derived
        .iter()
        .cloned()
        .map(|mut j| {
            for a in &mut j.arms {
                a.light = None;
            }
            j
        })
        .collect();
    let unlit = plan_junctions(&unlit, &country);
    assert!(!covered(
        &paint(&country, &unlit),
        50.0 - 1.5,
        50.0 + c.stop - 0.15
    ));
}

#[test]
fn the_simulations_junctions_are_drawn_when_it_sends_them_and_none_without() {
    let cross = cross_roads();
    let meta: WorldMeta = serde_json::from_value(json!({ "roads": cross })).unwrap();
    let mut world = super::world_of(
        &[],
        &meta,
        None,
        None,
        &json!({ "width": 100, "depth": 100 }),
    );
    let derived = derive_junctions(&cross);
    // Not sent (an older sim, a test's bare structure): nothing to draw.
    assert!(junctions_of(&world, &cross).is_empty());
    // Given (the sim's, its stop lines further out): those.
    world.junctions = Some(
        derived
            .iter()
            .cloned()
            .map(|mut j| {
                for a in &mut j.arms {
                    (a.walk_from, a.walk_to, a.stop) = (8.0, 11.0, 12.0);
                }
                j
            })
            .collect(),
    );
    let plans = junctions_of(&world, &cross);
    assert_eq!(
        plans[0].arms.iter().map(|a| a.stop).collect::<Vec<_>>(),
        [12.0; 4]
    );
    assert_eq!(plans[0].corners.len(), 4);
    let marks = paint(&cross, &plans);
    // The east arm (+x): those coming in drive west on its north (+z) half, on their right.
    assert!(covered(&marks, 50.0 + 12.0 - 0.15, 50.0 + HALF / 2.0));
    assert!(!covered(
        &marks,
        50.0 + derived[0].arms[0].stop - 0.15,
        50.0 + HALF / 2.0
    ));
}

/// The paint `road_meshes` lays at the junction of `roads` within `dx` m across x and `dz` across z of (x, z).
fn paint_near(roads: &[RoadPlan], x: f64, z: f64, dx: f64, dz: f64) -> Vec<[f64; 3]> {
    let m = meshes(roads, Parts::Surface, &plans_of(roads), true);
    m.marks
        .unwrap()
        .pos()
        .chunks(3)
        .map(|c| [c[0], c[1], c[2]])
        .filter(|p| (p[0] - x).abs() <= dx && (p[2] - z).abs() <= dz)
        .collect()
}

#[test]
fn an_arms_flow_a_one_way_road_coming_in_going_out_or_a_two_way_one_an_avenues_median() {
    let st = plan(
        line(0.0, 50.0, 100.0, 50.0, 100),
        7.0,
        ["out", "out"],
        Some("street"),
        None,
    );
    for (oneway, flow) in [(None, 0), (Some(1), 1), (Some(-1), -1)] {
        // (A one-way street from the north ending on the street: its points run in to the junction.)
        let side = plan(
            line(50.0, 0.0, 50.0, 50.0, 50),
            7.0,
            ["out", "join"],
            Some("street"),
            oneway,
        );
        let j = &plans_of(&[st.clone(), side])[0];
        let arm = j.arms.iter().find(|a| a.road == 1.0).unwrap();
        assert_eq!(arm.flow, flow);
        assert_eq!(arm.median, 0.0);
    }
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    let avenue = plans
        .iter()
        .find(|j| j.arms.iter().any(|a| a.road == AVENUE as f64))
        .unwrap();
    assert_eq!(
        avenue
            .arms
            .iter()
            .filter(|a| a.road == AVENUE as f64)
            .map(|a| a.median)
            .collect::<Vec<_>>(),
        [2.6, 2.6]
    );
}

#[test]
fn a_one_way_roads_stop_line_reaches_kerb_to_kerb_none_where_its_cars_go_out() {
    let st = plan(
        line(0.0, 50.0, 100.0, 50.0, 100),
        7.0,
        ["out", "out"],
        Some("street"),
        None,
    );
    let cross = |oneway: Option<i8>| {
        vec![
            st.clone(),
            plan(
                line(50.0, 0.0, 50.0, 100.0, 100),
                7.0,
                ["out", "out"],
                Some("street"),
                oneway,
            ),
        ]
    };
    // (The southern (-z) arm's stop line, across x at the arm's stop: its cars come in going +z where it runs along its points.)
    let j = &plans_of(&cross(None))[0];
    let north = j
        .arms
        .iter()
        .find(|a| a.road == 1.0 && a.dir[1] < 0.0)
        .unwrap();
    let at = |roads: &[RoadPlan]| -> Vec<f64> {
        paint_near(roads, 50.0, 50.0 - north.stop + 0.15, 3.5, 0.2)
            .iter()
            .map(|p| p[0] - 50.0)
            .collect()
    };
    let half = carriageway(&st) / 2.0;
    let range = |v: &[f64]| {
        (
            v.iter().copied().fold(f64::INFINITY, f64::min),
            v.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        )
    };
    // Two-way: its cars coming in keep right, its east half (their right going north, +z, is +x: sim-core `cars::right_of`).
    let two = at(&cross(None));
    assert!(range(&two).1 > half - 0.3);
    assert!(range(&two).0 > -0.6);
    // One-way coming in from the north: the whole width.
    let inward = at(&cross(Some(1)));
    assert!(range(&inward).0 < -half + 0.3);
    assert!(range(&inward).1 > half - 0.3);
    // One-way going out to the north: none on that arm.
    assert_eq!(at(&cross(Some(-1))).len(), 0);
}

#[test]
fn an_avenues_stops_at_its_median() {
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    let j = plans
        .iter()
        .find(|p| p.arms.iter().any(|a| a.road == AVENUE as f64) && (p.x - 90.0).abs() < 1.0)
        .unwrap();
    let west = j
        .arms
        .iter()
        .find(|a| a.road == AVENUE as f64 && a.dir[0] < 0.0)
        .unwrap();
    assert!(west.lit);
    let near = paint_near(&h.roads, j.x - west.stop + 0.15, j.z, 0.2, 7.0);
    let zs: Vec<f64> = near.iter().map(|p| p[2] - j.z).collect();
    // (Coming in going +x, its right is -z: the stop line from the kerb to the median.)
    assert!(
        zs.iter().copied().fold(f64::INFINITY, f64::min)
            < -(carriageway(&h.roads[AVENUE]) / 2.0 - 0.4)
    );
    assert!(zs.iter().copied().fold(f64::NEG_INFINITY, f64::max) <= -1.3 + 1e-6);
}

#[test]
fn an_avenues_14_m_arms_its_pad_reaches_across_them_a_kerb_return_at_each_corner_the_sidewalks_turning_them()
 {
    let h = road_hierarchy();
    let plans = plans_of(&h.roads);
    let j = plans
        .iter()
        .find(|p| p.arms.iter().any(|a| a.road == AVENUE as f64) && (p.x - 90.0).abs() < 1.0)
        .unwrap();
    assert_eq!(j.arms.len(), 4);
    assert_eq!(j.corners.len(), 4);
    for c in &j.corners {
        assert!(c.walk);
    }
    let half = carriageway(&h.roads[AVENUE]) / 2.0;
    for a in j.arms.iter().filter(|a| a.road == AVENUE as f64) {
        assert!((a.half - half).abs() < 5e-7);
    }
    let surface = meshes(&h.roads, Parts::Surface, &plans, false).surface;
    let pad = flat(&surface, ROAD_Y);
    // (Across the avenue's carriageway on its arms, out to the crosswalk.)
    let west = j
        .arms
        .iter()
        .find(|a| a.road == AVENUE as f64 && a.dir[0] < 0.0)
        .unwrap();
    for across in [-half + 0.2, 0.0, half - 0.2] {
        assert!(covered(&pad, j.x - west.walk_from, j.z + across));
    }
}

#[test]
fn an_avenue_joining_a_country_road_caps_its_sidewalks_round_the_shoulders() {
    let raw = vec![
        plan(
            line(0.0, 50.0, 50.0, 50.0, 50),
            14.0,
            ["out", "join"],
            Some("avenue"),
            None,
        ),
        plan(
            line(50.0, 50.0, 100.0, 50.0, 10),
            7.0,
            ["join", "out"],
            Some("country"),
            None,
        ),
    ];
    let stops = walk_stops(&raw);
    let walk = meshes(&stops, Parts::Sidewalks, &[], false).walk;
    let slabs = flat(&walk, WALK_Y);
    // Curved sidewalk shoulders wrap past x = 50 on both sides without blocking the 7 m country road.
    assert!(covered(&slabs, 52.0, 55.9));
    assert!(covered(&slabs, 52.0, 44.1));
    assert!(!covered(&slabs, 56.3, 50.0));
}

#[test]
fn a_country_t_arm_stops_at_its_corners_and_tapers_without_overlapping_pad_triangles() {
    let country = country_roads();
    let stops = walk_stops(&country);
    let plans = plans_of(&stops);
    let j = &plans[0];
    let country_arm = j.arms.iter().find(|a| !a.walks).unwrap();
    let corner = &j.corners[0];
    let max_tb = j.corners.iter().map(|c| c.tb).fold(0.0_f64, f64::max);
    assert!(!country_arm.crosswalk);
    assert!(
        country_arm.reach <= max_tb + 0.55,
        "country arm reach {} protrudes past corner {}",
        country_arm.reach,
        max_tb
    );
    // Its corner shoulder tapers inside SIDEWALK past the country arm's edge instead of sticking out SIDEWALK wide.
    let m = meshes(&stops, Parts::Both, &plans, false);
    let walks = flat(&m.walk, WALK_Y);
    assert!(!covered(
        &walks,
        50.0 + 3.5 + SIDEWALK - 0.1,
        corner.tb + 50.0 - 0.1
    ));
    // Road and junction pad never emit coplanar overlapping triangles inside the junction core at ROAD_Y.
    // Sample inside a pad fan triangle on the street arm (away from the fan apex (50, 50) where all fan tris meet).
    let pad = flat(&m.surface, ROAD_Y);
    let hits = pad
        .iter()
        .filter(|[a, b, c]| {
            let s = |p: [f64; 2], q: [f64; 2]| {
                (q[0] - p[0]) * (50.0 - p[1]) - (q[1] - p[1]) * (52.0 - p[0])
            };
            let (d0, d1, d2) = (s(*a, *b), s(*b, *c), s(*c, *a));
            (d0 >= -1e-9 && d1 >= -1e-9 && d2 >= -1e-9)
                || (d0 <= -1e-9 && d1 <= -1e-9 && d2 <= -1e-9)
        })
        .count();
    assert_eq!(
        hits, 1,
        "expected only junction_pad at (52, 50), got {hits}"
    );
}
