//! `useOverlay.test.ts`: step 2's painted uses over the town.

use super::*;
use client_worldgen::uses::{pack_uses, unpack_uses};

const HOMES: u8 = 1;
const SHOPS: u8 = 3;
const GREEN: u8 = 4;

/// A world of `cols` × `rows` cells with `paint` (column, row → code) on it, packed and unpacked as a layer is.
fn layer(cols: i64, rows: i64, paint: impl Fn(i64, i64) -> u8) -> Vec<u8> {
    let codes: Vec<f64> = (0..rows)
        .flat_map(|j| (0..cols).map(move |i| (i, j)))
        .map(|(i, j)| f64::from(paint(i, j)))
        .collect();
    unpack_uses(&pack_uses(&codes, cols as f64, rows as f64))
}

fn run(i: i64, n: i64, code: u8, hatched: bool) -> UseRun {
    UseRun {
        i,
        n,
        code,
        hatched,
    }
}

fn rect(i0: i64, j0: i64, i1: i64, j1: i64) -> CellRect {
    CellRect { i0, j0, i1, j1 }
}

#[test]
fn one_run_for_each_stretch_of_one_use_none_for_the_cells_with_none_split_where_the_hatching_changes()
 {
    let row = [
        0, HOMES, HOMES, HOMES, SHOPS, SHOPS, 0, 0, GREEN, GREEN, GREEN, GREEN,
    ];
    let l = layer(12, 1, |i, _| row[i as usize]);
    let mut hatch = vec![0u8; 12];
    hatch[10] = 1;
    hatch[11] = 1;
    let mut out = Vec::new();
    row_runs(&l, Some(&hatch), 12, 0, 0, 12, &mut out);
    assert_eq!(
        out,
        [
            run(1, 3, HOMES, false),
            run(4, 2, SHOPS, false),
            run(8, 2, GREEN, false),
            run(10, 2, GREEN, true)
        ]
    );
    // (Within a tile's columns only.)
    row_runs(&l, None, 12, 0, 2, 9, &mut out);
    assert_eq!(
        out,
        [
            run(2, 2, HOMES, false),
            run(4, 2, SHOPS, false),
            run(8, 1, GREEN, false)
        ]
    );
}

#[test]
fn the_rectangle_round_the_cells_whose_use_or_hatching_changed_none_when_nothing_did() {
    let a = layer(20, 10, |i, j| if i < 10 && j < 5 { HOMES } else { 0 });
    let b = layer(20, 10, |i, j| {
        if i < 10 && j < 5 {
            HOMES
        } else if i == 15 && j == 8 {
            SHOPS
        } else {
            0
        }
    });
    assert_eq!(dirty_rect(Some(&a), &a, None, None, 20), None);
    assert_eq!(
        dirty_rect(Some(&a), &b, None, None, 20),
        Some(rect(15, 8, 16, 9))
    );
    let mut hatch = vec![0u8; 200];
    hatch[2 * 20 + 3] = 1;
    // (Hatching where there is no use changes nothing.)
    hatch[9 * 20 + 19] = 1;
    assert_eq!(
        dirty_rect(Some(&a), &a, None, Some(&hatch), 20),
        Some(rect(3, 2, 4, 3))
    );
    // (Nothing drawn before: all of it.)
    assert_eq!(
        dirty_rect(None, &a, None, None, 20),
        Some(rect(0, 0, 20, 10))
    );
}

#[test]
fn the_tiles_a_rectangle_touches() {
    assert_eq!(tiles_of(rect(0, 0, 1, 1), 240, 240), [0]);
    assert_eq!(
        tiles_of(rect(TILE - 1, TILE - 1, TILE + 1, TILE + 1), 240, 240),
        [0, 1, 4, 5]
    );
    // (Grown past the grid's edges: within it.)
    assert_eq!(tiles_of(rect(-1, -1, 241, 2), 240, 240), [0, 1, 2, 3]);
}

#[test]
fn a_stamp_makes_only_its_tiles_again_the_same_layer_again_none_another_land_or_scale_every_tile_with_a_use()
 {
    let flat = |_: f64, _: f64| 0.0;
    let mut draw = UseOverlay::new();
    let (cols, rows) = (240, 240);
    // (Homes over the world's first two rows of tiles, shops in the far corner.)
    let base = |i: i64, j: i64| {
        if j < TILE * 2 {
            HOMES
        } else if i > 200 && j > 200 {
            SHOPS
        } else {
            0
        }
    };
    let l = layer(cols, rows, base);
    draw.set(Some((&l, cols, rows)), None, &flat, 0, "land");
    assert_eq!(draw.remade, 9);
    draw.set(Some((&l, cols, rows)), None, &flat, 0, "land");
    assert_eq!(draw.remade, 0);
    // A stamp in the middle of a tile.
    let stamped = |i: i64, j: i64| {
        if (150..154).contains(&i) && (150..154).contains(&j) {
            GREEN
        } else {
            base(i, j)
        }
    };
    let l = layer(cols, rows, stamped);
    draw.set(Some((&l, cols, rows)), None, &flat, 0, "land");
    assert_eq!(draw.remade, 1);
    // One on a tile's corner: the four round it.
    let corner = |i: i64, j: i64| {
        if (TILE * 3 - 1..=TILE * 3).contains(&i) && (TILE * 3 - 1..=TILE * 3).contains(&j) {
            GREEN
        } else {
            stamped(i, j)
        }
    };
    let l = layer(cols, rows, corner);
    draw.set(Some((&l, cols, rows)), None, &flat, 0, "land");
    assert_eq!(draw.remade, 4);
    // Hatching a painted cell.
    let mut hatch = vec![0u8; (cols * rows) as usize];
    hatch[(10 * cols + 10) as usize] = 1;
    draw.set(Some((&l, cols, rows)), Some(&hatch), &flat, 0, "land");
    assert_eq!(draw.remade, 1);
    // The land drawn again: every tile with a use on it.
    draw.set(Some((&l, cols, rows)), Some(&hatch), &flat, 0, "land again");
    assert_eq!(draw.remade, 12);
    assert!(draw.set_scale(2.0));
    draw.set(Some((&l, cols, rows)), Some(&hatch), &flat, 0, "land again");
    assert_eq!(draw.remade, 12);
}

#[test]
fn drapes_its_cells_over_the_land_a_little_over_it() {
    let mut draw = UseOverlay::new();
    let l = layer(8, 8, |i, j| if i == 2 && j == 3 { HOMES } else { 0 });
    draw.set(Some((&l, 8, 8)), None, &|x, z| x + z, 0, "land");
    let pos = &draw.tiles[&0].positions;
    // (The cell's fill and its four edge bands: 4 vertices each.)
    assert!(pos.len() >= 20);
    for &[x, y, z] in &pos[..20] {
        assert!(
            (8.0..=12.0).contains(&x) && (12.0..=16.0).contains(&z),
            "{x} {z}"
        );
        assert!((f64::from(y) - f64::from(x + z) - 0.12).abs() < 1e-5);
    }
}
