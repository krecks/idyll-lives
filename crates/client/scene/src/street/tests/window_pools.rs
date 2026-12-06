//! web/tests/windowPools.test.ts, the same cases and values: where a lit room's windows throw its light on the garden.

use crate::street::garden_pools::*;
use client_base::protocol_build::{Axis, DoorOrWindow, Opening, WallEdge};
use std::collections::{HashMap, HashSet};

/// A 10 × 10 lot with one room (2) from (3, 3) to (6, 6), and a second (3) beside it from (7, 3) to (8, 6).
fn rooms(depth: usize) -> Vec<u16> {
    let width = 10;
    let mut rooms = vec![0u16; width * depth];
    for z in 3..=6 {
        for x in 3..=6 {
            rooms[z * width + x] = 2;
        }
        for x in 7..=8 {
            rooms[z * width + x] = 3;
        }
    }
    rooms
}
fn opening(kind: DoorOrWindow, axis: Axis, x: f64, z: f64) -> Opening {
    Opening {
        edge: WallEdge {
            axis,
            x,
            z,
            faces: None,
            form: None,
        },
        kind,
        style: None,
        sill: None,
        head: None,
    }
}
fn window(axis: Axis, x: f64, z: f64) -> Opening {
    opening(DoorOrWindow::Window, axis, x, z)
}
fn pools(
    openings: &[Opening],
    ground: &dyn Fn(f64) -> bool,
    in_view: &dyn Fn(f64, f64) -> bool,
    curtain: Option<&dyn Fn(&str) -> Option<f64>>,
) -> Vec<GardenPool> {
    let r = rooms(10);
    window_pools(
        &PoolWorld {
            openings,
            rooms: &r,
            width: 10.0,
            depth: 10.0,
        },
        ground,
        0.0,
        in_view,
        curtain,
    )
}
fn all(_: f64) -> bool {
    true
}
fn all2(_: f64, _: f64) -> bool {
    true
}
fn pool(x: f64, z: f64, radius: f64, depth: f64, half: Half, room: f64) -> GardenPool {
    GardenPool {
        x,
        y: 0.0,
        z,
        radius,
        depth: Some(depth),
        half: Some(half),
        strength: WINDOW_POOL.strength,
        lamp: None,
        room: Some(room),
        covers: None,
    }
}

#[test]
fn half_a_pool_at_the_foot_of_the_wall_under_each_window_on_the_garden_side_following_its_room() {
    let w = &*WINDOW_POOL;
    let p = pools(
        &[window(Axis::H, 4.0, 3.0), window(Axis::V, 3.0, 5.0)],
        &all,
        &all2,
        None,
    );
    assert_eq!(
        p,
        vec![
            pool(4.5, 3.0 - w.near, 0.5 + w.spread, w.far, Half::ZMinus, 2.0),
            pool(3.0 - w.near, 5.5, w.far, 0.5 + w.spread, Half::XMinus, 2.0)
        ]
    );
    let back = &pools(&[window(Axis::H, 5.0, 7.0)], &all, &all2, None)[0];
    assert_eq!(
        (back.x, back.z, back.half, back.room),
        (5.5, 7.0 + w.near, Some(Half::ZPlus), Some(2.0))
    );
}

#[test]
fn a_wide_window_is_one_pool_windows_apart_are_two() {
    let w = &*WINDOW_POOL;
    let wide = pools(
        &[
            window(Axis::H, 3.0, 3.0),
            window(Axis::H, 4.0, 3.0),
            window(Axis::H, 6.0, 3.0),
        ],
        &all,
        &all2,
        None,
    );
    assert_eq!(
        wide.iter().map(|p| (p.x, p.radius)).collect::<Vec<_>>(),
        vec![(4.0, 1.0 + w.spread), (6.5, 0.5 + w.spread)]
    );
}

#[test]
fn none_for_a_window_between_two_rooms_a_door_another_storey_or_another_lot() {
    assert!(pools(&[window(Axis::V, 7.0, 4.0)], &all, &all2, None).is_empty());
    assert!(
        pools(
            &[opening(DoorOrWindow::Door, Axis::H, 4.0, 3.0)],
            &all,
            &all2,
            None
        )
        .is_empty()
    );
    assert!(pools(&[window(Axis::H, 4.0, 3.0)], &|_| false, &all2, None).is_empty());
    assert!(pools(&[window(Axis::H, 4.0, 3.0)], &all, &|_, _| false, None).is_empty());
}

#[test]
fn the_ground_storey_is_where_its_rows_are_a_pool_is_placed_from_its_first_row() {
    let width = 10;
    let mut r = vec![0u16; width * 20];
    for z in 13..=16 {
        for x in 3..=6 {
            r[z * width + x] = 2;
        }
    }
    let openings = [window(Axis::H, 4.0, 13.0)];
    let p = window_pools(
        &PoolWorld {
            openings: &openings,
            rooms: &r,
            width: 10.0,
            depth: 20.0,
        },
        &|z| z >= 10.0,
        10.0,
        &all2,
        None,
    );
    assert_eq!((p[0].x, p[0].half), (4.5, Some(Half::ZMinus)));
    assert!((p[0].z - (3.0 - WINDOW_POOL.near)).abs() < 5e-10);
}

#[test]
fn curtains_drawn_over_a_window_keep_most_of_its_light_in() {
    assert_eq!(
        back_edges_of(3.0, 3.0, 2.0, 1.0, 0.0),
        vec!["h:3:3", "h:4:3"]
    );
    assert_eq!(back_edges_of(3.0, 5.0, 1.0, 1.0, 3.0), vec!["v:4:5"]);
    let curtains: HashMap<String, f64> = back_edges_of(3.0, 3.0, 2.0, 1.0, 0.0)
        .into_iter()
        .map(|e| (e, 9.0))
        .collect();
    let at = |e: &str| curtains.get(e).copied();
    let pool = &pools(
        &[
            window(Axis::H, 3.0, 3.0),
            window(Axis::H, 4.0, 3.0),
            window(Axis::H, 5.0, 3.0),
        ],
        &all,
        &all2,
        Some(&at),
    )[0];
    assert_eq!(pool.covers, Some(vec![9.0, 9.0, -1.0]));
    assert_eq!(curtains_let_through(pool, &HashSet::new()), 1.0);
    assert!(
        (curtains_let_through(pool, &HashSet::from([9]))
            - (1.0 - (2.0 / 3.0) * (1.0 - CURTAIN_LEAK)))
            .abs()
            < 5e-10
    );
    let none = |_: &str| None;
    let bare = &pools(&[window(Axis::H, 4.0, 3.0)], &all, &all2, Some(&none))[0];
    assert_eq!(bare.covers, None);
    assert_eq!(curtains_let_through(bare, &HashSet::from([9])), 1.0);
}
