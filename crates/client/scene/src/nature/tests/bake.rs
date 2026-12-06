//! Ported from web/tests/landBake.test.ts, the cases that need the landscape (`land_bake.rs` has the rest): the survey
//! stands where the land stood; drawn from it, the ground is the field's inside the world and the landscape's past it;
//! past the edge only the sea runs on, rounded; a river's way out opens into a valley; a stroke grows again only the
//! woods of the squares it reached.

use super::fixtures::{SIDE, island_world, plain};
use crate::land_bake::{
    EDGE_POND, EXIT_MOST, LandExit, ROUND_REACH, bake_land, carried_wet_edge_at, copy_land,
    edge_water, land_exits, sea_rims, sea_ways, wet_distance, wet_edge_at,
};
use crate::nature::{Growth, LAND_BLOCK, LandscapeLayout, WATER_Y, Woods};
use client_base::protocol_world::WorldStructure;
use client_worldgen::land::{
    COVER, LAND_CELL, Land, LandRect, NONE, SEA_CM, cover_span, encode_land,
};
use client_worldgen::land_edit::land_zones;
use std::collections::BTreeSet;

fn layout(world: &WorldStructure) -> LandscapeLayout<'_> {
    LandscapeLayout::new(world, Growth::default())
}

fn baked(world: &WorldStructure) -> Land {
    bake_land(&layout(world), SIDE, SIDE)
}

fn close(a: f64, b: f64, digits: i32) -> bool {
    (a - b).abs() < 10f64.powi(-digits) / 2.0
}

#[test]
fn each_samples_height_is_the_lands_as_drawn_to_the_centimetre() {
    let world = plain();
    let land = layout(&world);
    let baked = bake_land(&land, SIDE, SIDE);
    assert_eq!(baked.cols, SIDE / LAND_CELL);
    let mut worst = 0f64;
    for j in 0..baked.rows as usize {
        for i in 0..baked.cols as usize {
            worst = worst.max(
                (f64::from(baked.h[j * baked.cols as usize + i]) / 100.0
                    - land.ground(i as f64 * LAND_CELL, j as f64 * LAND_CELL))
                .abs(),
            );
        }
    }
    assert!(worst <= 0.005 + 1e-9, "{worst}");
}

#[test]
fn the_seas_level_past_the_waters_edge_and_the_cover_of_the_zones_at_4_m() {
    let world = plain();
    let land = layout(&world);
    let baked = bake_land(&land, SIDE, SIDE);
    let cols = baked.cols as usize;
    let mut wet = 0;
    for j in 0..baked.rows as usize {
        for i in 0..cols {
            let e = land.water_edge(i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            assert_eq!(baked.wl[j * cols + i], if e > 0.0 { SEA_CM } else { NONE });
            if e > 0.0 {
                wet += 1;
            }
        }
    }
    assert!(wet > 400);
    let cw = cover_span(baked.cols) as usize;
    let kinds: BTreeSet<u8> = baked.cover.iter().copied().collect();
    assert_eq!(
        kinds,
        BTreeSet::from([COVER.open, COVER.woods, COVER.meadow, COVER.fields])
    );
    assert_eq!(baked.cover[(120 / 4) * cw + 400 / 4], COVER.woods);
}

#[test]
fn drawn_from_it_the_ground_is_the_fields_inside_the_world_the_landscapes_well_past_it() {
    let world = plain();
    let land = layout(&world);
    let baked = bake_land(&land, SIDE, SIDE);
    let cols = baked.cols as usize;
    let mut drawn = layout(&world);
    drawn.set_land(Some(copy_land(&baked)));
    for j in (0..baked.rows as usize).step_by(7) {
        for i in (0..cols).step_by(5) {
            assert_eq!(
                drawn.ground(i as f64 * LAND_CELL, j as f64 * LAND_CELL),
                f64::from(baked.h[j * cols + i]) / 100.0
            );
        }
    }
    let k = 100 * cols + 100;
    assert!(close(
        drawn.ground(201.0, 200.0),
        (f64::from(baked.h[k]) + f64::from(baked.h[k + 1])) / 200.0,
        6
    ));
    for z in [40.0, 260.0, 470.0] {
        assert_eq!(drawn.ground(-61.0, z), land.ground(-61.0, z));
        assert_eq!(drawn.ground(SIDE + 70.0, z), land.ground(SIDE + 70.0, z));
        assert!((drawn.ground(-0.001, z) - drawn.ground(0.0, z)).abs() < 0.01);
    }
    let mut worst = 0f64;
    let mut x = -40.0;
    while x < SIDE + 40.0 {
        worst = worst.max((drawn.ground(x, -20.0) - land.ground(x, -20.0)).abs());
        x += 13.0;
    }
    assert!(worst < 0.3, "{worst}");
}

#[test]
fn raised_inside_the_world_the_land_past_the_edge_follows_it_there_and_less_further_out() {
    let world = plain();
    let land = layout(&world);
    let mut field = bake_land(&land, SIDE, SIDE);
    let cols = field.cols as usize;
    for j in 0..field.rows as usize {
        field.h[j * cols] += 500;
    }
    let mut drawn = layout(&world);
    drawn.set_land(Some(field));
    let z = 256.0;
    let lift = |x: f64| drawn.ground(x, z) - land.ground(x, z);
    assert!(close(lift(0.0), 5.0, 1));
    assert!(lift(-20.0) > 2.0 && lift(-20.0) < 5.0);
    assert!(close(lift(-60.0), 0.0, 6));
}

#[test]
fn the_landscapes_key_tells_a_world_with_a_field_apart_its_zones_aside() {
    let world = plain();
    let baked = baked(&world);
    let mut with_land = world.clone();
    with_land.meta.as_mut().unwrap().land = Some(encode_land(&baked, None));
    assert_eq!(
        LandscapeLayout::key(&with_land),
        format!("{}:L", LandscapeLayout::base_key(&world))
    );
    let mut no_zones = with_land.clone();
    no_zones.meta.as_mut().unwrap().zones = Some(Vec::new());
    assert_eq!(
        LandscapeLayout::key(&no_zones),
        LandscapeLayout::key(&with_land)
    );
    assert_ne!(
        LandscapeLayout::key(&world),
        LandscapeLayout::key(&with_land)
    );
    let mut loaded = layout(&with_land);
    assert!(loaded.height_field().is_some());
    assert_eq!(
        loaded.ground(300.0, 300.0),
        f64::from(baked.h[150 * baked.cols as usize + 150]) / 100.0
    );
    loaded.set_land(Some(copy_land(&baked)));
    loaded.set_land(None);
    assert!(loaded.height_field().is_some());
}

#[test]
fn an_islands_survey_its_sea_at_the_seas_level_all_round() {
    let world = island_world();
    let baked = baked(&world);
    assert_eq!(baked.wl[0], SEA_CM);
    assert!(baked.h[0] < SEA_CM);
    let mut drawn = layout(&world);
    drawn.set_land(Some(baked));
    assert!(drawn.sea_sheet());
    assert!(drawn.watered());
    assert!(drawn.water_edge(0.0, 0.0) > 0.0);
    assert!(drawn.water_edge(256.0, 256.0) < 0.0);
}

/// The plain world's land surveyed, with a river 20 m wide carved from x 300 east out through its edge, its level `level` cm.
fn carved_east(level: i16) -> Land {
    let mut field = baked(&plain());
    let cols = field.cols as usize;
    for j in 55..=64 {
        for i in 150..cols {
            let k = j * cols + i;
            field.h[k] = field.h[k].min(level - 200);
            field.wl[k] = level;
        }
    }
    field
}

#[test]
fn a_river_through_the_edge_ends_there_behind_a_bank_no_sand_no_bed_no_water_past_it_step_1_or_2() {
    let field = carved_east(50);
    let world = plain();
    let mut laid = world.clone();
    let meta = laid.meta.as_mut().unwrap();
    let mut zones: Vec<_> = meta
        .zones
        .take()
        .unwrap()
        .into_iter()
        .filter(|z| z.kind != client_base::protocol_town::ZoneKind::Water)
        .collect();
    zones.extend(land_zones(&field, true, false));
    meta.zones = Some(zones);
    for w in [&world, &laid] {
        let mut drawn = layout(w);
        drawn.set_land(Some(copy_land(&field)));
        let z = 119.0;
        assert!(drawn.water_edge(SIDE - 6.0, z) > 0.0);
        assert!(drawn.ground(SIDE - 1.0, z) >= 0.75 - 1e-6);
        assert!(drawn.ground(SIDE + 1.0, z) > 0.5);
        let mut x = SIDE + 1.0;
        while x < SIDE + 400.0 {
            assert!(drawn.ground(x, z) > WATER_Y + 0.2);
            assert!(drawn.water_edge(x, z) < 0.0);
            if x > SIDE + 12.0 {
                assert!(drawn.water_edge(x, z) < -8.0);
            }
            x += 7.0;
        }
        assert!((drawn.ground(SIDE + 1.0, 300.0) - drawn.ground(SIDE - 1.0, 300.0)).abs() < 0.5);
    }
    let mut low = layout(&world);
    low.set_land(Some(carved_east(-60)));
    let mut x = SIDE - 1.0;
    while x < SIDE + 80.0 {
        assert!(low.ground(x, 119.0) > WATER_Y);
        x += 3.0;
    }
}

#[test]
fn a_generated_land_reaches_the_edge_only_with_the_sea_drawn_past_it_as_before_its_shore_rounded() {
    let deg = std::f64::consts::PI / 180.0;
    for world in [plain(), island_world()] {
        let baked = baked(&world);
        let edge = edge_water(&baked, 20.0).unwrap();
        assert!(!edge.contains(&EDGE_POND));
        let sd = wet_distance(&baked);
        let mut drawn = layout(&world);
        drawn.set_land(Some(baked.clone()));
        for a in (0..360).step_by(5) {
            let a = a as f64 * deg;
            let (x, z) = (
                SIDE / 2.0 + libm::cos(a) * 400.0,
                SIDE / 2.0 + libm::sin(a) * 400.0,
            );
            let was = wet_edge_at(&baked, sd.as_deref(), x, z, None);
            let near = [-1.0, 1.0]
                .iter()
                .flat_map(|k| {
                    [
                        wet_edge_at(&baked, sd.as_deref(), x + k * ROUND_REACH, z, None),
                        wet_edge_at(&baked, sd.as_deref(), x, z + k * ROUND_REACH, None),
                    ]
                })
                .collect::<Vec<_>>();
            if near.iter().all(|v| v.signum() == was.signum()) {
                assert_eq!(drawn.water_edge(x, z).signum(), was.signum());
            }
        }
        for a in (0..360).step_by(5) {
            let a = a as f64 * deg;
            let (x, z) = (
                SIDE / 2.0 + libm::cos(a) * 200.0,
                SIDE / 2.0 + libm::sin(a) * 200.0,
            );
            assert_eq!(
                drawn.water_edge(x, z),
                wet_edge_at(&baked, sd.as_deref(), x, z, None)
            );
        }
    }
    let iw = island_world();
    let mut island = layout(&iw);
    island.set_land(Some(baked(&iw)));
    for (x, z) in [
        (-30.0, 256.0),
        (SIDE + 30.0, 100.0),
        (256.0, -60.0),
        (256.0, SIDE + 60.0),
    ] {
        assert!(island.water_edge(x, z) > 0.0);
    }
}

/// Puts the sea (2 m under its level) on sample k.
fn sea(field: &mut Land, k: usize) {
    field.h[k] = field.h[k].min(SEA_CM - 200);
    field.wl[k] = SEA_CM;
}

#[test]
fn where_the_sea_leaves_the_land_its_shore_past_the_edge_curves_into_the_lands_own_no_square_corner()
 {
    let world = plain();
    let mut field = baked(&world);
    let cols = field.cols as usize;
    for j in 0..=60 {
        for i in 0..cols {
            if j < 3 && !(128..=200).contains(&i) {
                continue;
            }
            sea(&mut field, j * cols + i);
        }
    }
    let mut drawn = layout(&world);
    drawn.set_land(Some(field.clone()));
    let sd = wet_distance(&field);
    let edge = edge_water(&field, 20.0);
    let at = |x: f64, z: f64| wet_edge_at(&field, sd.as_deref(), x, z, edge.as_deref());
    for x in [100.0, 250.0, 300.0, 420.0] {
        assert_eq!(drawn.water_edge(x, 10.0), at(x, 10.0));
        assert!(drawn.water_edge(x, 3.0) >= at(x, 3.0));
        assert!((drawn.water_edge(x, -0.5) - drawn.water_edge(x, 0.0)).abs() < 1.0);
    }
    assert_eq!(drawn.water_edge(100.0, 3.0), at(100.0, 3.0));
    assert!(drawn.ground(100.0, 3.0) > WATER_Y);
    assert!(drawn.ground(250.0, 3.0) < WATER_Y);
    for (x, side) in [(250.0, -1.0), (406.0, 1.0)] {
        assert!(at(x, -14.0) < 0.0);
        assert!(drawn.water_edge(x, -14.0) > 0.0);
        assert!(drawn.water_edge(x + side * 70.0, -40.0) < 0.0);
        assert!(drawn.water_edge(x - side * 70.0, -120.0) > 0.0);
    }
    assert!(drawn.ground(250.0, -14.0) < WATER_Y);
    assert!(drawn.ground(250.0 - 70.0, -40.0) > WATER_Y);
}

#[test]
fn a_coast_meeting_the_edge_at_a_slant_leaves_no_spit_of_sand_and_the_land_backed_by_land_past_it_is_kept()
 {
    let world = plain();
    let mut field = baked(&world);
    let cols = field.cols as usize;
    let coast = |x: f64| (300.0 - x) * 0.07;
    for j in 0..=60 {
        for i in 0..cols {
            if j as f64 * LAND_CELL <= coast(i as f64 * LAND_CELL) {
                continue;
            }
            sea(&mut field, j * cols + i);
        }
    }
    let mut drawn = layout(&world);
    drawn.set_land(Some(field.clone()));
    let sd = wet_distance(&field);
    let edge = edge_water(&field, 20.0);
    let mut x = 282.0;
    while x <= 300.0 {
        for z in [-4.0, -2.0, 0.0, 1.0] {
            assert!(drawn.ground(x, z) < WATER_Y, "{x} {z}");
        }
        assert!(wet_edge_at(&field, sd.as_deref(), x, 0.0, edge.as_deref()) < 0.0);
        x += 3.0;
    }
    for (x, z) in [(200.0, 2.0), (200.0, 0.0), (200.0, -10.0), (240.0, 0.0)] {
        assert!(drawn.ground(x, z) > WATER_Y);
    }
    for x in [200.0, 290.0, 320.0] {
        assert_eq!(
            drawn.water_edge(x, 10.0),
            wet_edge_at(&field, sd.as_deref(), x, 10.0, edge.as_deref())
        );
    }
}

/// The plain world's land surveyed, the sea over its west side up to z 140 m (see the TS).
fn rimmed(rim: f64, turn: bool) -> Land {
    let mut land = baked(&plain());
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..100 {
            let z = j as f64 * LAND_CELL;
            let from = if z <= 100.0 {
                0.0
            } else if z <= 140.0 {
                rim
            } else if turn {
                rim + (z - 140.0) / LAND_CELL
            } else {
                rim + ((z - 140.0) / 28.0).floor()
            };
            if (i as f64) < from || z > if turn { 220.0 } else { 400.0 } {
                continue;
            }
            sea(&mut land, j * cols + i);
        }
    }
    land
}

#[test]
fn past_the_edge_the_sea_runs_on_to_where_its_far_shore_meets_the_edge_rounded_and_the_rim_goes_under_it()
 {
    let land = rimmed(2.0, true);
    let sd = wet_distance(&land);
    let edge = edge_water(&land, 20.0);
    let rims = sea_rims(&land, sd.as_deref()).expect("rims");
    for z in [110.0, 130.0] {
        assert!(wet_edge_at(&land, sd.as_deref(), -20.0, z, edge.as_deref()) < 0.0);
        assert!(
            carried_wet_edge_at(&land, sd.as_deref(), -20.0, z, edge.as_deref(), Some(&rims)) > 0.0
        );
    }
    for z in [60.0, 160.0, 300.0] {
        assert_eq!(
            carried_wet_edge_at(&land, sd.as_deref(), -20.0, z, edge.as_deref(), Some(&rims)),
            wet_edge_at(&land, sd.as_deref(), -20.0, z, edge.as_deref())
        );
    }
    let world = plain();
    let mut drawn = layout(&world);
    drawn.set_land(Some(land));
    for z in [110.0, 130.0] {
        assert!(drawn.water_edge(-30.0, z) > 0.0);
        assert!(drawn.ground(1.0, z) < WATER_Y);
    }
    assert!(drawn.water_edge(-30.0, 190.0) < 0.0);
}

#[test]
fn where_its_far_shore_bends_into_the_edge_the_shore_past_the_edge_comes_on_to_where_it_leaves_the_blend()
 {
    let mut land = baked(&plain());
    let cols = land.cols as usize;
    for j in 0..land.rows as usize {
        for i in 0..100 {
            let z = j as f64 * LAND_CELL;
            let from = if z <= 100.0 {
                0.0
            } else if z <= 140.0 {
                2.0
            } else {
                3.0 + ((z - 142.0) / 4.0).floor()
            };
            if (i as f64) < from || z > 160.0 {
                continue;
            }
            sea(&mut land, j * cols + i);
        }
    }
    let sd = wet_distance(&land);
    let edge = edge_water(&land, 20.0);
    let rims = sea_rims(&land, sd.as_deref()).expect("rims");
    for z in [130.0, 150.0, 156.0] {
        assert!(close(
            carried_wet_edge_at(&land, sd.as_deref(), -20.0, z, edge.as_deref(), Some(&rims)),
            20.0 + (156.0 - z) + LAND_CELL,
            6
        ));
    }
    assert_eq!(
        carried_wet_edge_at(
            &land,
            sd.as_deref(),
            -20.0,
            160.0,
            edge.as_deref(),
            Some(&rims)
        ),
        wet_edge_at(&land, sd.as_deref(), -20.0, 160.0, edge.as_deref())
    );
    let world = plain();
    let mut drawn = layout(&world);
    drawn.set_land(Some(land));
    let shore = |x: f64| {
        let mut last = 0.0;
        let mut z = 90.0;
        while z <= 200.0 {
            if drawn.water_edge(x, z) > 0.0 {
                last = z;
            }
            z += 0.5;
        }
        last
    };
    for x in [-60.0, -30.0, -10.0, -4.0] {
        assert!(shore(x) > shore(8.0).min(shore(12.0)) + 1.0, "{x}");
        assert!(shore(x) < shore(24.0), "{x}");
    }
}

#[test]
fn not_where_the_rim_is_wider_nor_where_the_sea_behind_it_runs_on_along_the_edge() {
    let world = plain();
    for land in [rimmed(3.0, true), rimmed(2.0, false)] {
        let sd = wet_distance(&land);
        assert!(sea_rims(&land, sd.as_deref()).is_none());
        let mut drawn = layout(&world);
        drawn.set_land(Some(land));
        assert!(drawn.water_edge(-30.0, 130.0) < 0.0);
    }
}

/// The plain world's land surveyed, the sea over its south side up to 120 m in, out through its south edge between x `from` and `to` (m).
fn way(from: f64, to: f64) -> Land {
    let mut land = baked(&plain());
    let cols = land.cols as usize;
    for j in 0..=60 {
        for i in 0..cols {
            if j < 6 && (i as f64 * LAND_CELL < from || i as f64 * LAND_CELL > to) {
                continue;
            }
            sea(&mut land, j * cols + i);
        }
    }
    land
}

#[test]
fn a_seas_way_out_wider_than_a_rivers_land_either_side_of_it_widens_past_the_edge_the_land_beside_it_sloping_down_to_it()
 {
    let land = way(150.0, 360.0);
    let ways = sea_ways(&land);
    assert_eq!(ways.len(), 1);
    assert_eq!(
        (ways[0].side, ways[0].sea, ways[0].wide),
        (0, true, Some(true))
    );
    assert!(ways[0].half * 2.0 > 200.0);
    assert_eq!(sea_ways(&way(150.0, 250.0)), Vec::<LandExit>::new());
    assert_eq!(sea_ways(&way(-10.0, 360.0)), Vec::<LandExit>::new());
    let world = plain();
    let mut drawn = layout(&world);
    drawn.set_land(Some(land));
    assert!(drawn.water_edge(120.0, -4.0) < 0.0);
    assert!(drawn.water_edge(390.0, -4.0) < 0.0);
    for x in [140.0, 370.0] {
        assert!(drawn.water_edge(x, -200.0) > 0.0);
    }
    for x in [100.0, 420.0] {
        assert!(drawn.water_edge(x, -200.0) < 0.0);
    }
    for z in [-80.0, -200.0] {
        let mut x = 300.0;
        while drawn.water_edge(x, z) > 0.0 {
            x += 1.0;
        }
        let mut a = x + 2.0;
        while a < x + 60.0 {
            assert!((drawn.water_edge(a, z) + (a - x)).abs() < 4.0);
            a += 4.0;
        }
        let mut a = x;
        while a < x + 120.0 {
            assert!(drawn.ground(a + 4.0, z) - drawn.ground(a, z) < 4.0 * 0.36);
            a += 4.0;
        }
    }
}

/// The plain world's land surveyed, with a river 20 m wide (rows 55..64) carved east out through its edge, at `level`
/// cm, its banks graded at 30 % up to the land.
fn carved_valley(level: i16) -> Land {
    let mut field = baked(&plain());
    let cols = field.cols as usize;
    for j in 45..=74 {
        for i in 150..cols {
            let k = j * cols + i;
            let off = 0f64.max((j as f64 - 59.5).abs() - 5.0) * LAND_CELL;
            if off == 0.0 {
                field.h[k] = field.h[k].min(level - 200);
                field.wl[k] = level;
            } else {
                field.h[k] =
                    f64::from(field.h[k]).min(f64::from(level) - 200.0 + off * 30.0) as i16;
            }
        }
    }
    field
}

fn steepness(l: &LandscapeLayout, x: f64, z: f64) -> f64 {
    libm::hypot(
        l.ground(x + 0.5, z) - l.ground(x - 0.5, z),
        l.ground(x, z + 0.5) - l.ground(x, z - 0.5),
    )
}

fn limit() -> f64 {
    libm::tan((35.0 * std::f64::consts::PI) / 180.0)
}

#[test]
fn a_river_at_the_seas_level_the_channel_widens_out_the_land_beside_it_slopes_back_no_steeper_than_35_degrees()
 {
    let field = carved_valley(SEA_CM);
    let exits = land_exits(&field, EXIT_MOST);
    assert_eq!(
        exits,
        vec![LandExit {
            side: 1,
            at: 119.0,
            half: 10.0,
            sea: true,
            level: f64::from(SEA_CM) / 100.0,
            wide: None
        }]
    );
    let world = plain();
    let mut drawn = layout(&world);
    drawn.set_land(Some(field));
    let mut steepest = 0f64;
    let mut d = 4.0;
    while d <= 300.0 {
        let mut a = -140.0 - d * 0.5;
        while a <= 140.0 + d * 0.5 {
            steepest = steepest.max(steepness(&drawn, SIDE + d, 119.0 + a));
            a += 3.0;
        }
        assert!(drawn.ground(SIDE + d, 119.0) < WATER_Y);
        assert!(drawn.water_edge(SIDE + d, 119.0) > 0.0);
        d += 4.0;
    }
    assert!(steepest < limit(), "{steepest}");
    let wet = |d: f64| {
        (0..200)
            .filter(|k| drawn.water_edge(SIDE + d, 19.0 + *k as f64) > 0.0)
            .count()
    };
    assert!(wet(200.0) > wet(20.0) + 30);
    assert!(drawn.ground(SIDE + 150.0, 119.0 + 40.0) > WATER_Y + 0.3);
    assert!(drawn.ground(SIDE + 150.0, 119.0 + 40.0) < 5.0);
}

#[test]
fn a_river_above_it_ends_behind_its_bank_the_valley_dry_past_it() {
    let world = plain();
    let mut drawn = layout(&world);
    drawn.set_land(Some(carved_valley(50)));
    let mut steepest = 0f64;
    let mut d = 4.0;
    while d <= 300.0 {
        let mut a = -140.0 - d * 0.5;
        while a <= 140.0 + d * 0.5 {
            steepest = steepest.max(steepness(&drawn, SIDE + d, 119.0 + a));
            a += 3.0;
        }
        assert!(drawn.ground(SIDE + d, 119.0) >= 0.75 - 1e-6);
        assert!(drawn.water_edge(SIDE + d, 119.0) < 0.0);
        d += 4.0;
    }
    assert!(steepest < limit(), "{steepest}");
}

#[test]
fn a_coast_is_no_way_out_the_sea_all_round_an_island_is_left_as_it_was() {
    assert_eq!(
        land_exits(&baked(&island_world()), EXIT_MOST),
        Vec::<LandExit>::new()
    );
}

#[test]
fn a_stroke_grows_again_only_the_squares_it_reached() {
    let world = plain();
    let mut field = baked(&world);
    let mut land = layout(&world);
    land.set_land(Some(field.clone()));
    let before = land.woods();
    let all = |w: &Woods| w.far.values().flatten().copied().collect::<Vec<_>>();
    // Woods painted over a meadow 80 m round (256, 420), then grown again there.
    let cw = cover_span(field.cols) as usize;
    for j in 85..125 {
        for i in 44..84 {
            field.cover[j * cw + i] = COVER.woods;
        }
    }
    land.height_field_mut()
        .unwrap()
        .cover
        .copy_from_slice(&field.cover);
    land.land_changed(
        LandRect {
            i0: 88.0,
            j0: 170.0,
            i1: 168.0,
            j1: 250.0,
        },
        false,
    );
    let bx = [176.0, 340.0, 336.0, 500.0];
    let (after, changed) = land.woods_again(Some(bx));
    assert!(!changed.is_empty());
    let reach = |m: &[f32; 16]| {
        let (x, z) = (f64::from(m[12]), f64::from(m[14]));
        x >= (bx[0] / LAND_BLOCK).floor() * LAND_BLOCK - 1.0
            && x < ((bx[2] / LAND_BLOCK).floor() + 1.0) * LAND_BLOCK + 1.0
            && z >= (bx[1] / LAND_BLOCK).floor() * LAND_BLOCK - 1.0
            && z < ((bx[3] / LAND_BLOCK).floor() + 1.0) * LAND_BLOCK + 1.0
    };
    let key = |m: &[f32; 16]| {
        m.iter()
            .map(|v| client_base::js::to_fixed(f64::from(*v), 4))
            .collect::<Vec<_>>()
            .join(",")
    };
    let outside = |w: &Woods| {
        let fruit = w.far.get("model.tree.fruit").cloned().unwrap_or_default();
        all(w)
            .iter()
            .filter(|m| !reach(m) && m[11] == 0.0 && !fruit.contains(m))
            .map(key)
            .collect::<BTreeSet<_>>()
    };
    assert_eq!(outside(&after), outside(&before));
    let count = |w: &Woods| {
        all(w)
            .iter()
            .filter(|m| m[12] > 190.0 && m[12] < 320.0 && m[14] > 350.0 && m[14] < 490.0)
            .count()
    };
    assert!(count(&after) as f64 > count(&before) as f64 * 1.5);
}
