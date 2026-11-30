//! useBrush.test.ts (4 cases): the zone brush on a little world, the same cases and values.

use super::super::uses::*;
use super::*;
use crate::land_masks::rle;
use crate::macro_::SHORE_GAP;
use crate::open_draft::OpenWorldDraft;
use crate::roads::nearest;
use crate::uses::{USE_CELL, UseKind, unpack_uses, use_at, use_code};
use client_base::protocol_town::{RoadEnd, RoadKind, TownArea, TownAreaKind};

const W: usize = 128;
const D: usize = 96;

fn pond() -> Vec<u8> {
    let mut p = vec![0u8; W * D];
    for z in 56..88 {
        for x in 88..120 {
            p[z * W + x] = 1;
        }
    }
    p
}

fn world() -> NeighbourhoodDraft {
    NeighbourhoodDraft {
        name: "Brushton".into(),
        size: None,
        width: W as f64,
        depth: D as f64,
        slots: Vec::new(),
        roads: vec![crate::roads::RoadPlan {
            points: vec![[-10.0, 30.0], [W as f64 + 10.0, 30.0]],
            width: 6.0,
            ends: [RoadEnd::Out, RoadEnd::Out],
            kind: Some(RoadKind::Street),
            area: Some(0.0),
            name: Some("High Street".into()),
            ..super::super::streets::blank_road()
        }],
        greens: Vec::new(),
        households: Vec::new(),
        shells: None,
        residents_most: None,
        seed: None,
        world: None,
        open: Some(OpenWorldDraft {
            areas: vec![TownArea {
                name: "Brushton".into(),
                kind: TownAreaKind::Hamlet,
                x: 10.0,
                z: 10.0,
                w: 100.0,
                d: 60.0,
            }],
            zones: Vec::new(),
            water: rle(&pond()),
            pads: Default::default(),
            parking: Vec::new(),
            car_parks: None,
            places: None,
            centre: None,
            high_streets: None,
            squares: None,
            relief: None,
            heights: None,
            land: None,
            plan: None,
            site: None,
            gentle: None,
            uses: None,
        }),
        diagnostics: None,
    }
}

fn stamp(x: f64, z: f64, size: f64) -> UseStamp {
    UseStamp { x, z, size }
}

#[test]
fn a_stroke_over_everything_paints_the_land_never_the_water_its_shore_the_road_or_off_the_world() {
    let d = world();
    let pond = pond();
    let mut stamps = Vec::new();
    let mut z = -20.0;
    while z <= D as f64 + 20.0 {
        let mut x = -20.0;
        while x <= W as f64 + 20.0 {
            stamps.push(stamp(x, z, 40.0));
            x += 16.0;
        }
        z += 16.0;
    }
    let after = made_of(&paint_uses(&d, &stamps, Some(UseKind::Homes), None));
    let layer = after.open.as_ref().unwrap().uses.clone().unwrap();
    let cells = unpack_uses(&layer);
    let road = &d.roads[0];
    let mut homes = 0;
    for j in 0..layer.rows as usize {
        for i in 0..layer.cols as usize {
            let (x, z) = ((i as f64 + 0.5) * USE_CELL, (j as f64 + 0.5) * USE_CELL);
            if cells[j * layer.cols as usize + i] == 0 {
                continue;
            }
            homes += 1;
            let (tx, tz) = (x.floor() as i64, z.floor() as i64);
            for dz in -(SHORE_GAP as i64)..=SHORE_GAP as i64 {
                for dx in -(SHORE_GAP as i64)..=SHORE_GAP as i64 {
                    let k = (tz + dz) * W as i64 + tx + dx;
                    assert_eq!(
                        if k >= 0 && (k as usize) < pond.len() {
                            pond[k as usize]
                        } else {
                            0
                        },
                        0
                    );
                }
            }
            assert!(nearest(&road.points, x, z, None).dist > road.width / 2.0);
            assert!(x < W as f64 && z < D as f64);
        }
    }
    assert!(homes > 400);
    let none = no_use_cells(&d);
    for k in 0..cells.len() {
        assert_eq!(cells[k] == use_code(UseKind::Homes) as u8, none[k] == 0);
    }
    assert_eq!(use_at(&layer, 100.0, 70.0), None);
    assert_eq!(use_at(&layer, 50.0, 30.0), None);
    assert_eq!(use_at(&layer, 50.0, 50.0), Some(UseKind::Homes));
}

#[test]
fn a_stroke_paints_from_stamp_to_stamp_erasing_takes_it_off_again() {
    let d = world();
    let after = made_of(&paint_uses(
        &d,
        &[stamp(12.0, 50.0, 8.0), stamp(70.0, 50.0, 8.0)],
        Some(UseKind::Shops),
        None,
    ));
    let layer = after.open.as_ref().unwrap().uses.clone().unwrap();
    let mut x = 14.0;
    while x <= 68.0 {
        assert_eq!(use_at(&layer, x, 50.0), Some(UseKind::Shops));
        x += 4.0;
    }
    assert_eq!(use_at(&layer, 40.0, 62.0), None);
    let dab = made_of(&paint_uses(
        &d,
        &[stamp(41.0, 61.0, 1.0)],
        Some(UseKind::Green),
        None,
    ));
    assert_eq!(
        use_at(
            dab.open.as_ref().unwrap().uses.as_ref().unwrap(),
            41.0,
            61.0
        ),
        Some(UseKind::Green)
    );
    let erased = made_of(&paint_uses(&after, &[stamp(40.0, 50.0, 16.0)], None, None));
    let el = erased.open.as_ref().unwrap().uses.clone().unwrap();
    assert_eq!(use_at(&el, 40.0, 50.0), None);
    assert_eq!(use_at(&el, 14.0, 50.0), Some(UseKind::Shops));
    assert!(paint_uses(&d, &[stamp(40.0, 50.0, 16.0)], None, None).is_err());
    assert!(paint_uses(&d, &[stamp(100.0, 70.0, 8.0)], Some(UseKind::Homes), None).is_err());
    assert!(
        paint_uses(
            &after,
            &[stamp(30.0, 50.0, 4.0)],
            Some(UseKind::Shops),
            None
        )
        .is_err()
    );
}

#[test]
fn beside_streets_only_keeps_within_its_reach_of_a_road() {
    let d = world();
    let after = made_of(&paint_uses(
        &d,
        &[stamp(40.0, 40.0, 200.0)],
        Some(UseKind::Rows),
        Some(20.0),
    ));
    let layer = after.open.as_ref().unwrap().uses.clone().unwrap();
    let reach = road_reach(&d);
    let cells = unpack_uses(&layer);
    let mut some = 0;
    for k in 0..cells.len() {
        if cells[k] == 0 {
            continue;
        }
        some += 1;
        assert!(reach[k] as f64 <= 20.0);
    }
    assert!(some > 20);
    assert_eq!(use_at(&layer, 40.0, 90.0), None);
}

#[test]
fn a_stroke_needs_no_settle_the_plan_settled_last_is_shown_with_its_uses() {
    let d = world();
    let e = paint_uses(&d, &[stamp(40.0, 50.0, 16.0)], Some(UseKind::Public), None).unwrap();
    assert!(!e.needs_settle);
    assert!(!needs_settle(&e));
    assert!(needs_settle(&Made::of(d.clone(), Vec::new())));
    let plan = e.draft.clone();
    // Its roads, lots and land as they were.
    assert_eq!(plan.roads, d.roads);
    assert_eq!(plan.slots, d.slots);
    let shown = with_uses(&d, &plan);
    assert_eq!(
        shown.open.as_ref().unwrap().uses,
        plan.open.as_ref().unwrap().uses
    );
    assert_eq!(shown.roads, d.roads);
    assert_eq!(with_uses(&shown, &plan), shown);
}
