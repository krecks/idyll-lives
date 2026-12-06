//! Ported from web/tests/roadHierarchySurface.test.ts (tests.md gives it to G-03, whose files it exercises; S-05's row lists it
//! too): the road hierarchy's surface (`built_surface`) on its fixture: the motorway's carriageways held `CROSS_CLEAR` over the
//! street they pass over, at one height side by side, within their grade and their cut; its ramps running from the street's
//! height to the carriageway's without a step; the street under the deck owning the ground there, the deck not land; and the
//! land the motorway keeps (`road_mask`, `keep_of`) and keeps walkers off (`walker_blocked`). On a flat land and on one that
//! climbs across the motorway.

use client_base::pmath;
use client_base::protocol_town::{RoadKind, RoadPlan};
use client_base::road_kinds::{is_separated, road_kind};
use client_worldgen::built_surface::{
    BuiltSurface, CROSS_CLEAR, CUT_MAX_MOTORWAY, DECK_UNDER, cut_most_of, grade,
};
use client_worldgen::land::{LAND_CELL, Land, blank_land, height_at};
use client_worldgen::road_hierarchy_fixture::*;
use client_worldgen::roads_basics::{lengths, point_at};
use client_worldgen::roads_index::{deck_spans, raised_spans};
use client_worldgen::roads_shapes::{MOTORWAY_KEEP, keep_of, road_mask, walker_blocked};

fn len(r: &RoadPlan) -> f64 {
    *lengths(&r.points).last().unwrap()
}

/// Arc length along either carriageway at `x`.
fn along(x: f64) -> f64 {
    x - MOTORWAY_X0
}

/// The fixture's land: its river (water 0.5 m deep, its bed 1.5 m down), the rest `height(x, z)`.
fn land_of(h: &RoadHierarchy, height: &dyn Fn(f64, f64) -> f64) -> Land {
    let mut land = blank_land(h.width, h.depth, "follow");
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..cols {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            let k = j * cols + i;
            if x >= RIVER_X && x <= RIVER_X + RIVER_W && z >= RIVER_Z0 {
                land.h[k] = client_base::js::round((height(x, z) - 1.5) * 100.0) as i16;
                land.wl[k] = client_base::js::round((height(x, z) - 1.0) * 100.0) as i16;
            } else {
                land.h[k] = client_base::js::round(height(x, z) * 100.0) as i16;
            }
        }
    }
    land
}

fn lands() -> Vec<(&'static str, Box<dyn Fn(f64, f64) -> f64>)> {
    vec![
        ("flat", Box::new(|_, _| 0.0)),
        // (Up across the motorway and gently along it, a hollow at the street.)
        (
            "sloping",
            Box::new(|x, z| {
                0.03 * z + 0.01 * x
                    - 2.0 * pmath::exp(-(((x - STREET_X) / 30.0) * ((x - STREET_X) / 30.0)))
            }),
        ),
    ]
}

#[test]
fn the_motorways_surface() {
    let h = road_hierarchy();
    let roads = &h.roads;
    let (east, west, street) = (MOTORWAY_EAST, MOTORWAY_WEST, BRIDGE_STREET);
    for (name, height) in lands() {
        let land = land_of(&h, &height);
        let surface = BuiltSurface::new(land.clone(), roads, Vec::new(), Vec::new(), 0.5);

        // Each carriageway at least CROSS_CLEAR over the street it passes over, and no junction there.
        let over = surface.overpasses();
        assert_eq!(
            over.iter().map(|o| (o.over, o.under)).collect::<Vec<_>>(),
            [(east, street), (west, street)],
            "{name}"
        );
        for o in &over {
            assert!(o.y_over - o.y_under >= CROSS_CLEAR - 1e-3, "{name}");
            // (All across the street and its sidewalks, a metre past them.)
            let half = roads[street].width / 2.0 + 1.0;
            let mut s = o.s - half;
            while s <= o.s + half {
                assert!(
                    surface.road_y(o.over, s) - surface.road_y(street, o.s_under)
                        >= CROSS_CLEAR - 1e-3,
                    "{name}"
                );
                s += 0.5;
            }
        }
        for j in surface.junction_heights() {
            assert!(
                !((j.x - STREET_X).abs() < 6.0 && j.z > EAST_Z - 6.0 && j.z < WEST_Z + 6.0),
                "{name}"
            );
        }

        // The two carriageways at one height side by side.
        let mut most = 0.0_f64;
        let mut s = 0.0;
        while s <= len(&roads[east]) {
            most = most.max((surface.road_y(east, s) - surface.road_y(west, s)).abs());
            s += 1.0;
        }
        assert!(most < 0.02, "{name}");

        // Every road within its grade, the motorway within its cut.
        for (i, r) in roads.iter().enumerate() {
            let (s, y) = surface.profile(i);
            let mut steepest = 0.0_f64;
            for k in 0..s.len() - 1 {
                let ds = f64::from(s[k + 1] - s[k]);
                if ds > 0.5 {
                    steepest = steepest.max((f64::from(y[k + 1] - y[k]) / ds).abs());
                }
            }
            assert!(
                steepest <= grade(r.kind.unwrap_or(RoadKind::Street)) + 0.01,
                "{name}"
            );
        }
        assert_eq!(
            grade(RoadKind::Motorway),
            road_kind(RoadKind::Motorway).grade
        );
        for m in [east, west] {
            let r = &roads[m];
            let decks = deck_spans(r);
            let (s, y) = surface.profile(m);
            let ls = lengths(&r.points);
            for k in 0..s.len() {
                let sk = f64::from(s[k]);
                if decks.iter().any(|[a, b]| sk >= *a && sk <= *b) {
                    continue;
                }
                let p = point_at(&r.points, sk, &ls).p;
                assert!(
                    (f64::from(y[k]) - height_at(&land, p[0], p[1])).abs() <= CUT_MAX_MOTORWAY,
                    "{name}"
                );
            }
        }
        assert_eq!(cut_most_of(RoadKind::Motorway, false), CUT_MAX_MOTORWAY);
        assert_eq!(cut_most_of(RoadKind::Street, false), 4.0);

        // The ramps run from the street to their carriageway without a step.
        for (ramp, carriageway, merge, meet) in [(OFF_RAMP, east, 0, 1), (ON_RAMP, west, 1, 0)] {
            let r = &roads[ramp];
            let l = len(r);
            let at = |end: usize| if end == 0 { 0.0 } else { l };
            let [mx, _] = r.points[if merge == 0 { 0 } else { r.points.len() - 1 }];
            assert!(
                (surface.road_y(ramp, at(merge)) - surface.road_y(carriageway, along(mx))).abs()
                    < 0.02,
                "{name}"
            );
            let [_, mz] = r.points[if meet == 0 { 0 } else { r.points.len() - 1 }];
            assert!(
                (surface.road_y(ramp, at(meet)) - surface.road_y(street, mz - AVENUE_Z)).abs()
                    < 0.02,
                "{name}"
            );
            // (And no step anywhere along it.)
            let mut s = 0.0;
            while s + 0.5 <= l {
                assert!(
                    (surface.road_y(ramp, s + 0.5) - surface.road_y(ramp, s)).abs()
                        <= grade(RoadKind::Ramp) * 0.5 + 0.01,
                    "{name}"
                );
                s += 0.5;
            }
        }

        // Under the deck the street owns the ground: the deck is not land.
        let deck_y = surface.road_y(east, along(STREET_X));
        let street_y = surface.road_y(street, EAST_Z - AVENUE_Z);
        // (On the street under it: the street, not the deck, whether asked of the surface or of the ground under it.)
        assert!(
            (surface.at(STREET_X, EAST_Z) - street_y).abs() < 5e-4,
            "{name}"
        );
        assert!(
            (surface.ground_under(STREET_X, EAST_Z) - street_y).abs() < 5e-4,
            "{name}"
        );
        assert_eq!(
            surface.road_at(STREET_X, EAST_Z).map(|r| r.0),
            Some(street),
            "{name}"
        );
        assert!(surface.raised_at(east, along(STREET_X)));
        assert!(surface.on_deck(east, along(STREET_X)));
        assert!(!surface.on_deck(east, along(100.0)));
        // (Beside the street under the deck, the land held down under it: never up to the deck.)
        for x in [127.0, 132.0, 148.0, 153.0] {
            for z in [EAST_Z, WEST_Z] {
                let deck = surface.road_y(if z == EAST_Z { east } else { west }, along(x));
                assert!(
                    surface.ground_under(x, z) <= deck - DECK_UNDER + 1e-3,
                    "{name}"
                );
                assert_eq!(surface.at(x, z), surface.land_at(x, z), "{name}");
            }
        }
        assert!(
            deck_y - surface.land_at(STREET_X, EAST_Z) > CROSS_CLEAR - 0.1,
            "{name}"
        );
        // (The graded land stored: under the deck no higher than the deck less DECK_UNDER either.)
        let g = surface.graded();
        let k = (EAST_Z / LAND_CELL).round() as usize * land.cols as usize
            + (132.0 / LAND_CELL).round() as usize;
        assert!(f64::from(g[k]) / 100.0 <= deck_y, "{name}");
        // (Where it lies on the land, the motorway is what stands there.)
        assert!(
            (surface.at(100.0, EAST_Z) - surface.road_y(east, along(100.0))).abs() < 5e-4,
            "{name}"
        );
        assert!(
            (surface.ground_under(100.0, EAST_Z) - surface.road_y(east, along(100.0))).abs() < 5e-4,
            "{name}"
        );
        // (Over the river, the bridge's deck clear of its water, the ground under it the river's bed.)
        let bridge = along(RIVER_X + RIVER_W / 2.0);
        assert!(surface.on_deck(east, bridge));
        assert!(!surface.raised_at(east, bridge));
        assert!(
            surface.ground_under(RIVER_X + RIVER_W / 2.0, EAST_Z)
                < surface.road_y(east, bridge) - 1.0,
            "{name}"
        );

        // Solved again the same.
        let again = BuiltSurface::new(land, roads, Vec::new(), Vec::new(), 0.5);
        assert_eq!(again.roads_sig(), surface.roads_sig(), "{name}");
    }
}

fn tile(m: &[u8], w: usize, x: f64, z: f64) -> u8 {
    m[z.floor() as usize * w + x.floor() as usize]
}

#[test]
fn lots_kept_motorway_keep_m_from_each_carriageway_the_gap_between_them_and_under_its_deck_too() {
    let h = road_hierarchy();
    let roads = &h.roads;
    let (w, d) = (h.width as usize, h.depth as usize);
    let mask = road_mask(roads, w, d, 0.5);
    assert_eq!(
        keep_of(roads[MOTORWAY_EAST].kind, roads[MOTORWAY_EAST].width),
        MOTORWAY_KEEP - 4.5
    );
    assert_eq!(
        keep_of(roads[BRIDGE_STREET].kind, roads[BRIDGE_STREET].width),
        0.0
    );
    for x in [60.0, 100.0, 135.0, 250.0, 400.0] {
        let mut z = EAST_Z - MOTORWAY_KEEP + 1.0;
        while z <= WEST_Z + MOTORWAY_KEEP - 1.0 {
            assert_eq!(tile(&mask, w, x, z), 1);
            z += 1.0;
        }
    }
    // (Past it, open, but where a ramp or the street is.)
    assert_eq!(tile(&mask, w, 250.0, EAST_Z - MOTORWAY_KEEP - 2.0), 0);
    assert_eq!(tile(&mask, w, 250.0, WEST_Z + MOTORWAY_KEEP + 2.0), 0);
}

#[test]
fn a_towns_own_streets_keep_only_their_edge_as_before() {
    let h = road_hierarchy();
    let streets: Vec<RoadPlan> = h
        .roads
        .iter()
        .filter(|r| !is_separated(r.kind))
        .cloned()
        .collect();
    let (w, d) = (h.width as usize, h.depth as usize);
    let plain = |r: &RoadPlan| r.width / 2.0 + 0.5;
    let keep = road_mask(&streets, w, d, 0.5);
    // (West Cross, x = 90: its edge and the clearance, no more.)
    assert_eq!(
        tile(&keep, w, 90.0 + plain(&h.roads[CROSS_WEST]) - 0.2, 100.0),
        1
    );
    assert_eq!(
        tile(&keep, w, 90.0 + plain(&h.roads[CROSS_WEST]) + 1.5, 100.0),
        0
    );
}

#[test]
fn walkers_kept_off_the_motorway_and_its_ramps_where_they_lie_on_the_land_not_under_the_deck() {
    let h = road_hierarchy();
    let roads = &h.roads;
    let (w, d) = (h.width as usize, h.depth as usize);
    let blocked = walker_blocked(roads, w, d).expect("walkers are kept off");
    // (On a carriageway, and between the two.)
    for z in [
        EAST_Z - 4.0,
        EAST_Z,
        (EAST_Z + WEST_Z) / 2.0,
        WEST_Z,
        WEST_Z + 4.0,
    ] {
        assert_eq!(tile(&blocked, w, 100.0, z), 1);
    }
    // (Under its deck over the street: the street, and the land beside it.)
    let [r0, r1] = raised_spans(&roads[MOTORWAY_EAST])[0];
    for x in [STREET_X, STREET_X - 6.0, STREET_X + 8.0] {
        assert!(x - MOTORWAY_X0 > r0 && x - MOTORWAY_X0 < r1);
        assert_eq!(tile(&blocked, w, x, EAST_Z), 0);
        assert_eq!(tile(&blocked, w, x, WEST_Z), 0);
    }
    // (On a ramp, but not where it meets the street.)
    assert_eq!(tile(&blocked, w, 80.0, EAST_Z - 7.0), 1);
    assert_eq!(tile(&blocked, w, STREET_X, EAST_Z - 25.0), 0);
    assert_eq!(tile(&blocked, w, STREET_X + 1.0, WEST_Z + 25.0), 0);
    // (Off it, open.)
    assert_eq!(tile(&blocked, w, 250.0, EAST_Z - 10.0), 0);
    assert_eq!(tile(&blocked, w, 250.0, AVENUE_Z), 0);
}

#[test]
fn no_motorway_nothing_kept_from_walkers() {
    let h = road_hierarchy();
    let streets: Vec<RoadPlan> = h
        .roads
        .iter()
        .filter(|r| !is_separated(r.kind))
        .cloned()
        .collect();
    assert!(walker_blocked(&streets, h.width as usize, h.depth as usize).is_none());
}
