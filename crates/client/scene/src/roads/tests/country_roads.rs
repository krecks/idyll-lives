//! Ported from web/tests/countryRoads.test.ts: `CountryRoads::near` through its 8 m grid finds what a scan of every segment
//! finds, ties and misses alike. A motorway goes on past the edge, over the land and over the water; the roads out past the
//! edge keep off a river that runs on past it, and cross one that swings across their way. (And `bridge_deck`'s bent case
//! of bridges.test.ts: the others there need the landscape, S-07.)

use crate::roads::country_roads::*;
use crate::roads::road_meshes::bridge_deck;
use client_base::protocol_town::{RoadPlan, WorldMeta};
use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};

fn scan(roads: &[Vec<Point>], x: f64, z: f64) -> Option<NearRoad> {
    let mut best: Option<NearRoad> = None;
    for road in roads {
        for i in 0..road.len() - 1 {
            let [ax, az, ah, aw] = road[i];
            let [bx, bz, bh, bw] = road[i + 1];
            let (dx, dz) = (bx - ax, bz - az);
            let t = f64::max(
                0.0,
                f64::min(1.0, ((x - ax) * dx + (z - az) * dz) / (dx * dx + dz * dz)),
            );
            let dist = client_base::pmath::hypot(x - (ax + dx * t), z - (az + dz * t));
            if dist < best.map_or(aw / 2.0 + ROAD_VERGE, |b| b.dist) {
                best = Some(NearRoad {
                    dist,
                    h: ah + (bh - ah) * t,
                    width: aw + (bw - aw) * t,
                });
            }
        }
    }
    best
}

fn world(roads: Value, w: f64, d: f64) -> WorldStructure {
    let meta: WorldMeta = serde_json::from_value(json!({ "roads": roads })).unwrap();
    super::world_of(&[], &meta, None, None, &json!({ "width": w, "depth": d }))
}

fn town_dist(x: f64, z: f64) -> f64 {
    f64::max(f64::max(-x, 0.0), x - 400.0).hypot(f64::max(f64::max(-z, 0.0), z - 400.0))
}

#[test]
#[allow(clippy::approx_constant)] // the TS test's 6.28
fn the_grid_finds_the_nearest_road_as_a_scan_does() {
    let (ground, wet, near) = (
        |_: f64, _: f64| 0.0,
        |_: f64, _: f64| -100.0,
        |_: f64, _: f64| 0.0,
    );
    let land = RoadLand {
        seed: 3.0,
        w: 100.0,
        d: 100.0,
        ring: 260.0,
        ground: &ground,
        water_edge: &wet,
        distance_to_town: &near,
        follows: false,
        water: None,
        surface: None,
    };
    let mut roads = CountryRoads::new(&land, &world(json!([]), 100.0, 100.0), "Test");
    let mut seed: u32 = 7;
    let mut rand = || {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
        f64::from(seed) / 4_294_967_296.0
    };
    for _ in 0..4 {
        let mut road: Vec<Point> = Vec::new();
        let (mut x, mut z, mut a) = (
            rand() * 400.0 - 200.0,
            rand() * 400.0 - 200.0,
            rand() * 6.28,
        );
        for _ in 0..120 {
            road.push([x, z, rand() * 3.0, 5.0 + rand()]);
            a += (rand() - 0.5) * 0.3;
            x += a.cos() * 4.0;
            z += a.sin() * 4.0;
        }
        roads.roads.push(road);
    }
    for _ in 0..20000 {
        let (x, z) = (rand() * 900.0 - 450.0, rand() * 900.0 - 450.0);
        assert_eq!(roads.near(x, z), scan(&roads.roads, x, z));
    }
}

fn out(z: f64) -> Value {
    json!({ "points": [[40, z], [0, z]], "width": 7, "ends": ["join", "out"], "kind": "country" })
}

#[test]
fn two_roads_out_either_side_of_a_river_through_the_towns_middle_keep_off_it_apart() {
    // A 400 m world, a river 20 m wide along z = 200 (its middle) out past the west edge, in a valley; a way out west 50 m
    // north of it and one 60 m south.
    let wet = |_: f64, z: f64| f64::min(z - 190.0, 210.0 - z);
    let ground = |_: f64, z: f64| (z - 200.0).abs() * 0.4;
    let land = RoadLand {
        seed: 11.0,
        w: 400.0,
        d: 400.0,
        ring: 260.0,
        ground: &ground,
        water_edge: &wet,
        distance_to_town: &town_dist,
        follows: false,
        water: None,
        surface: None,
    };
    let roads = CountryRoads::new(
        &land,
        &world(json!([out(150.0), out(260.0)]), 400.0, 400.0),
        "Test",
    );
    let (north, south) = (&roads.roads[0], &roads.roads[1]);
    // (Out to the end of the land, west.)
    for road in [north, south] {
        assert!(road.last().unwrap()[0] < -200.0);
    }
    // Never within 2 m of the water (they used to turn into it and run on along its bed).
    for [x, z, ..] in north.iter().chain(south.iter()) {
        assert!(wet(*x, *z) < -2.0);
    }
    // Each on its own side of it, never on top of the other.
    for p in north {
        assert!(p[1] < 190.0);
    }
    for p in south {
        assert!(p[1] > 210.0);
    }
}

#[test]
fn a_road_crosses_a_river_that_swings_across_its_way_not_on_along_its_bed() {
    // A river 20 m wide out of the west edge at z = 200, swinging 80 m north within 80 m of it and on west along z = 120, in
    // a valley: across the way of a road out west at z = 150.
    let mid = |x: f64| 200.0 - 80.0 * f64::min(1.0, f64::max(0.0, -x / 80.0));
    let wet = move |x: f64, z: f64| 10.0 - (z - mid(x)).abs();
    let ground = move |x: f64, z: f64| (z - mid(x)).abs() * 0.4;
    let w = world(json!([out(150.0)]), 400.0, 400.0);
    for seed in 1..=8 {
        let land = RoadLand {
            seed: f64::from(seed),
            w: 400.0,
            d: 400.0,
            ring: 260.0,
            ground: &ground,
            water_edge: &wet,
            distance_to_town: &town_dist,
            follows: false,
            water: None,
            surface: None,
        };
        let roads = CountryRoads::new(&land, &w, "Test");
        let road = &roads.roads[0];
        assert!(road.last().unwrap()[0] < -200.0);
        // Over it once, a few steps (it ran on along the bed for 54 of its 74 points).
        assert!(road.iter().filter(|p| wet(p[0], p[1]) > 0.0).count() <= 8);
    }
}

// A town 200 m square, its motorway's two carriageways along z = 100 and 109 from edge to edge, on a bridge at the west
// edge; past it the sea, 3 m deep, past the east edge the land.
const WATER: f64 = -0.35;

fn motorway_world() -> WorldStructure {
    let line = |z: f64, oneway: i32| json!({ "points": (0..21).map(|i| json!([f64::from(i) * 10.0, z])).collect::<Vec<_>>(), "width": motorway_width(), "ends": ["out", "out"], "kind": "motorway", "oneway": oneway });
    world(json!([line(100.0, 1), line(109.0, -1)]), 200.0, 200.0)
}

fn outside(x: f64, z: f64) -> f64 {
    f64::max(
        f64::max(0.0, -x),
        f64::max(f64::max(x - 200.0, -z), z - 200.0),
    )
}

#[test]
fn a_motorway_goes_on_over_the_water_on_a_deck_its_carriageways_side_by_side_to_the_end_of_the_land()
 {
    let (ground, wet, bridge) = (
        |x: f64, _: f64| if x < 1.0 { -3.0 } else { 0.5 },
        |x: f64, _: f64| if x < 1.0 { 1.0 - x } else { -100.0 },
        |_: f64, _: f64| 4.0,
    );
    let land = RoadLand {
        seed: 1.0,
        w: 200.0,
        d: 200.0,
        ring: 300.0,
        ground: &ground,
        water_edge: &wet,
        distance_to_town: &outside,
        follows: true,
        water: Some(WATER),
        surface: Some(&bridge),
    };
    let roads = CountryRoads::new(&land, &motorway_world(), "Test");
    let west: Vec<usize> = roads
        .motorways
        .iter()
        .copied()
        .filter(|r| roads.roads[*r][0][0] < 1.0)
        .collect();
    assert_eq!(west.len(), 2);
    for r in west {
        let road = &roads.roads[r];
        // (Out to the land's end, not stopped at the shore.)
        assert!(road.last().unwrap()[0] < -280.0);
        let deck = &roads.decks[&r];
        assert!(deck.on.iter().all(|w| *w));
        // From the bridge's height at the edge, down to a low deck over the water, never under it.
        assert!((road[0][2] - 4.0).abs() < 5e-7);
        for p in road {
            assert!(p[2] >= WATER + DECK_OVER - 1e-6);
        }
        assert!((road.last().unwrap()[2] - (WATER + DECK_OVER)).abs() < 5e-7);
        assert!(deck.bed.iter().all(|b| *b == -3.0));
        // Its pair beside it, at one height.
        let other = &roads.roads[roads.pairs[&r]];
        for (i, p) in road.iter().enumerate() {
            assert!((p[2] - other[i][2]).abs() < 5e-7);
        }
    }
    assert!(
        roads
            .barriers
            .iter()
            .any(|b| b[0][0] < 1.0 && b.last().unwrap()[0] < -280.0)
    );
    // The sea floor under it isn't raised to it (no levelling under a deck: `near` finds no road there).
    assert!(roads.near(-100.0, 104.5).is_none());
    // Over the land past the east edge it lies on the land, levelled into it.
    let east: Vec<usize> = roads
        .motorways
        .iter()
        .copied()
        .filter(|r| roads.roads[*r][0][0] > 199.0)
        .collect();
    assert_eq!(east.len(), 2);
    for r in east {
        assert!(!roads.decks.contains_key(&r));
    }
    assert!((roads.near(260.0, 100.0).unwrap().h - 0.5).abs() < 5e-7);
}

#[test]
fn no_bridge_height_to_start_from_no_surface_a_low_deck_all_the_way() {
    let (ground, wet) = (
        |x: f64, _: f64| if x < 1.0 { -3.0 } else { 0.5 },
        |x: f64, _: f64| if x < 1.0 { 1.0 - x } else { -100.0 },
    );
    let land = RoadLand {
        seed: 1.0,
        w: 200.0,
        d: 200.0,
        ring: 300.0,
        ground: &ground,
        water_edge: &wet,
        distance_to_town: &outside,
        follows: true,
        water: Some(WATER),
        surface: None,
    };
    let roads = CountryRoads::new(&land, &motorway_world(), "Test");
    let west: Vec<usize> = roads
        .motorways
        .iter()
        .copied()
        .filter(|r| roads.roads[*r][0][0] < 1.0)
        .collect();
    assert_eq!(west.len(), 2);
    for r in west {
        let road = &roads.roads[r];
        assert!(road.len() as f64 > 280.0 / STEP);
        for p in &road[1..] {
            assert!(p[2] >= WATER + DECK_OVER - 1e-6);
        }
    }
}

#[test]
fn a_bridge_deck_is_kept_within_the_road_and_runs_through_its_bends() {
    let bent: RoadPlan = serde_json::from_value(json!({ "points": [[0, 0], [10, 0], [10, 10]], "width": 7, "ends": ["join", "join"], "bridge": [5, 40] })).unwrap();
    assert_eq!(
        bridge_deck(&bent),
        Some(vec![[5.0, 0.0], [10.0, 0.0], [10.0, 10.0]])
    );
    assert_eq!(
        bridge_deck(&RoadPlan {
            bridge: Some([3.0, 3.0]),
            ..bent.clone()
        }),
        None
    );
    assert_eq!(
        bridge_deck(&RoadPlan {
            bridge: None,
            ..bent
        }),
        None
    );
}
