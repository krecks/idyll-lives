//! A big world's ground tiles. Each has three levels and draws one; the finest is
//! let go far off. A land drawn from a height field draws again, at a brush's stamp, only the tiles round the samples
//! it changed (and past the world's edge where it reaches it), with the colours they had, and of each only the level
//! it draws (the others when next drawn); the pads only round it too, all of them for roads taken on.

use super::fixtures::{SIDE, plain};
use crate::ground::pads::{PadRedraw, pads_to_redraw};
use crate::ground::tiles::{TILE, TILE_LODS, Tiles, level_vertices};
use client_base::protocol_world::WorldStructure;
use client_scene::land_bake::SampleRect as LandRect;
use client_scene::land_bake::bake_land;
use client_scene::nature::{Growth, LandscapeLayout};
use std::collections::BTreeSet;

fn rect(i0: f64, j0: f64, i1: f64, j1: f64) -> LandRect {
    LandRect { i0, j0, i1, j1 }
}

/// A landscape with its ground tiles laid (no plants, no grass), drawn from its own survey: every tile with all three
/// levels, its middle at (0, 0), drawing its middle level, its colours a plain grey and its heights not worked out yet.
fn shaped(world: &WorldStructure) -> (LandscapeLayout<'_>, Tiles) {
    let mut layout = LandscapeLayout::new(world, Growth::default());
    let field = bake_land(&layout, SIDE, SIDE);
    layout.set_land(Some(field));
    let mut tiles = Tiles::new(&layout, [150.0, 350.0]);
    let n = tiles.frame.expect("laid").n;
    for k in 0..tiles.tiles.len() {
        let t = &mut tiles.tiles[k];
        (t.x, t.z, t.lod) = (0.0, 0.0, 1);
        t.kept = Some(vec![200; n * n * 4]);
    }
    for k in 0..tiles.tiles.len() {
        for (q, level) in tiles.tiles[k].levels.iter_mut().enumerate() {
            *level = Some(crate::ground::tiles::Level {
                id: (k * 3 + q) as u32 + 1,
                written: 0,
                dirty: crate::ground::tiles::Dirty::No,
            });
        }
    }
    (layout, tiles)
}

/// What each tile draws now: its levels and how often each was written (a tile drawn again changes it).
fn drawn(tiles: &Tiles) -> Vec<String> {
    tiles
        .tiles
        .iter()
        .map(|t| {
            t.levels
                .iter()
                .map(|l| l.map_or("-".to_string(), |l| format!("{}:{}", l.id, l.written)))
                .collect::<Vec<_>>()
                .join(",")
        })
        .collect()
}

fn changed(before: &[String], after: &[String]) -> Vec<usize> {
    (0..after.len())
        .filter(|&k| after[k] != before[k])
        .collect()
}

/// The height level `q` of tile `k` draws at (x, z) (its point there).
fn level_height(tiles: &Tiles, k: usize, q: usize, x: f32, z: f32) -> f32 {
    let v = tiles.level_vertices(k, q, 0).expect("shaded");
    assert_eq!(v.len(), level_vertices(TILE_LODS[q]));
    v.iter()
        .find(|v| v.position[0] == x && v.position[2] == z)
        .expect("a point there")
        .position[1]
}

fn mound(layout: &mut LandscapeLayout) -> usize {
    let field = layout.height_field_mut().expect("a field");
    let cols = field.cols as usize;
    for j in 70..110 {
        for i in 70..110 {
            field.h[j * cols + i] += 300;
        }
    }
    cols
}

#[test]
fn only_the_tiles_round_the_changed_samples_are_drawn_again_at_the_land_as_it_is_now() {
    let world = plain();
    let (mut layout, mut tiles) = shaped(&world);
    let count = tiles.frame.expect("laid").count;
    let before = drawn(&tiles);
    // A mound round (180, 180): samples 70..110.
    let cols = mound(&mut layout);
    let again = tiles.reground(&mut layout, rect(70.0, 70.0, 110.0, 110.0));
    // (The landscape's square from -260, 9 tiles across: the samples' box, 136..222 m with their neighbours and the
    // grids' rings, is in tile 3 (124..252 m) each way.)
    assert_eq!(count, 9);
    assert_eq!(again, vec![3 * count + 3]);
    assert_eq!(changed(&before, &drawn(&tiles)), vec![3 * count + 3]);
    // The tile drawn again stands on the new land: the level it draws written again (in place),
    // the others left as they were until they are drawn.
    let k = 3 * count + 3;
    let t = &tiles.tiles[k];
    assert_eq!(tiles.drawn(k), Some(1));
    let [l0, l1, l2] = t.levels.map(|l| l.expect("made"));
    assert_eq!((l0.written, l1.written, l2.written), (0, 1, 0));
    assert_eq!(t.stale, 0b101);
    let h = level_height(&tiles, k, 1, 180.0, 180.0);
    assert!((f64::from(h) - layout.height_at(180.0, 180.0)).abs() < 1e-5);
    let field = layout.height_field().expect("a field");
    assert!(
        (layout.height_at(180.0, 180.0) - f64::from(field.h[90 * cols + 90]) / 100.0).abs() < 1e-5
    );
    // Stamped again: written into the same level, no new one.
    let was = drawn(&tiles);
    layout.height_field_mut().expect("a field").h[90 * cols + 90] += 100;
    tiles.reground(&mut layout, rect(90.0, 90.0, 91.0, 91.0));
    assert_eq!(tiles.tiles[k].levels[1].map(|l| l.id), Some(l1.id));
    assert_eq!(changed(&was, &drawn(&tiles)), vec![k]);
    let h = level_height(&tiles, k, 1, 180.0, 180.0);
    assert!((f64::from(h) - layout.height_at(180.0, 180.0)).abs() < 1e-5);
}

#[test]
fn a_level_a_stamp_left_stale_is_written_as_the_tile_comes_to_draw_it_the_finest_is_let_go_far_off()
{
    let world = plain();
    let (mut layout, mut tiles) = shaped(&world);
    let count = tiles.frame.expect("laid").count;
    mound(&mut layout);
    tiles.reground(&mut layout, rect(70.0, 70.0, 110.0, 110.0));
    let k = 3 * count + 3;
    assert_eq!(tiles.tiles[k].stale & 1, 1);
    // (Every fixture tile's middle at 0, 0: the camera there draws them all at their finest.)
    tiles.frame_levels(0.0, 0.0, 0.0, 0.0);
    assert_eq!(tiles.tiles[k].lod, 0);
    assert_eq!(tiles.drawn(k), Some(0));
    assert_eq!(tiles.tiles[k].stale & 1, 0);
    let at = |tiles: &Tiles| level_height(tiles, k, 0, 180.0, 180.0);
    assert!((f64::from(at(&tiles)) - layout.height_at(180.0, 180.0)).abs() < 1e-5);
    assert_eq!(tiles.tiles[k].levels[0].map(|l| l.written), Some(1));
    // Far off: its coarsest drawn, its finest gone.
    tiles.frame_levels(5000.0, 5000.0, 0.0, 0.0);
    assert_eq!(tiles.tiles[k].lod, 2);
    assert_eq!(tiles.tiles[k].levels[0], None);
    assert_eq!(tiles.drawn(k), Some(2));
    // Near again: made again from its heights.
    tiles.frame_levels(0.0, 0.0, 0.0, 0.0);
    assert_eq!(tiles.drawn(k), Some(0));
    assert!((f64::from(at(&tiles)) - layout.height_at(180.0, 180.0)).abs() < 1e-5);
}

#[test]
fn the_ground_stops_at_the_landscapes_square_though_its_last_tiles_would_reach_past_it() {
    let world = plain();
    let (_layout, tiles) = shaped(&world);
    let f = tiles.frame.expect("laid");
    // (The square from -260 to 772 m each way: 9 tiles would reach to 892 m.)
    let (lo, hi) = (SIDE / 2.0 - f.size / 2.0, SIDE / 2.0 + f.size / 2.0);
    assert!(lo + f.count as f64 * TILE > hi);
    let (mut x0, mut x1, mut z0, mut z1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for k in 0..f.count * f.count {
        for p in f.positions(k).as_chunks::<3>().0 {
            let (x, z) = (f64::from(p[0]), f64::from(p[2]));
            (x0, x1, z0, z1) = (x0.min(x), x1.max(x), z0.min(z), z1.max(z));
        }
    }
    // (Its grids' ring of one past each tile reaches out on the near sides, for the normals there.)
    assert_eq!(x1, hi);
    assert_eq!(z1, hi);
    assert!(x0 >= lo - TILE / 64.0);
    assert!(z0 >= lo - TILE / 64.0);
}

#[test]
fn samples_on_a_tiles_edge_draw_both_tiles_at_the_worlds_edge_the_tiles_past_it_too() {
    let world = plain();
    let (mut layout, mut tiles) = shaped(&world);
    let count = tiles.frame.expect("laid").count;
    let before = drawn(&tiles);
    // x 124 m is where tiles 2 and 3 meet (-260 + 3 × 128).
    tiles.reground(&mut layout, rect(62.0, 130.0, 63.0, 131.0));
    assert_eq!(
        changed(&before, &drawn(&tiles)),
        vec![4 * count + 2, 4 * count + 3]
    );
    let edge = drawn(&tiles);
    tiles.reground(&mut layout, rect(0.0, 130.0, 1.0, 131.0));
    // (The edge's land carries 60 m past it: tile 1 (-132..-4) and tile 2 (-4..124).)
    assert_eq!(
        changed(&edge, &drawn(&tiles)),
        vec![4 * count + 1, 4 * count + 2]
    );
}

#[test]
fn a_road_taken_on_draws_all_the_pads_again_for_its_later_blocks_too_a_stroke_only_those_round_it()
{
    let world = plain();
    let (mut layout, mut tiles) = shaped(&world);
    let frame = tiles.frame.expect("laid");
    // (No town on the fixture's land: only the pads' choice is looked at, the pads' own change none.)
    let mut dirties: Vec<PadRedraw> = Vec::new();
    let mut done = |tiles: &mut Tiles, layout: &mut LandscapeLayout, r: LandRect, solved: bool| {
        let (bx, moved) = tiles.land_done(layout, r, solved).expect("a height field");
        if moved {
            dirties.push(pads_to_redraw(
                &frame,
                (!solved).then_some(bx),
                Some(BTreeSet::new()),
            ));
        }
    };
    // (The roads laid again: the surface solved whole, its blocks drawn one by one, the first drawing the pads.)
    layout.built_moved = true;
    done(&mut tiles, &mut layout, rect(10.0, 10.0, 20.0, 20.0), true);
    done(
        &mut tiles,
        &mut layout,
        rect(150.0, 150.0, 160.0, 160.0),
        true,
    );
    // A stroke: the tiles round it only.
    layout.built_moved = true;
    done(&mut tiles, &mut layout, rect(90.0, 90.0, 91.0, 91.0), false);
    assert_eq!(dirties.len(), 2);
    assert_eq!(dirties[0], PadRedraw::All);
    match &dirties[1] {
        PadRedraw::Tiles(set) => {
            assert!(!set.is_empty());
            assert!(set.len() < frame.count * frame.count);
        }
        PadRedraw::All => panic!("a stroke draws the pads round it only"),
    }
}

/// The `land-shade` job: the tiles shaded in a job worker from `land_world`'s JSON, taken by `shade_from`, are
/// the ones the client shades from its own layout (its woods and lawns grown), to the byte, levels and all.
#[test]
fn the_land_shade_jobs_tiles_are_the_clients() {
    let world = plain();
    let mut page = LandscapeLayout::new(&world, Growth::default());
    page.woods();
    page.lawns(&world);
    let mut own = Tiles::new(&page, [150.0, 350.0]);
    for k in 0..own.tiles.len() {
        own.shade_tile(&page, k);
    }
    let input = serde_json::to_vec(&client_scene::nature::render_data::land_world(&world)).unwrap();
    let shaded = crate::ground::shade_job(&input).unwrap();
    let mut taken = Tiles::new(&page, [150.0, 350.0]);
    assert!(taken.shade_from(&shaded));
    assert!(!own.tiles.is_empty());
    for (a, b) in own.tiles.iter().zip(&taken.tiles) {
        assert_eq!(a.kept, b.kept);
        assert_eq!(
            a.heights
                .as_ref()
                .map(|h| h.iter().map(|v| v.to_bits()).collect::<Vec<_>>()),
            b.heights
                .as_ref()
                .map(|h| h.iter().map(|v| v.to_bits()).collect::<Vec<_>>())
        );
        assert_eq!(format!("{:?}", a.levels), format!("{:?}", b.levels));
    }
    // (Not this frame's tiles: nothing taken.)
    assert!(!Tiles::new(&page, [150.0, 350.0]).shade_from(&shaded[..shaded.len() - 1]));
}

/// The `land-shade` job reads no lot's house (`land_world` leaves it out so a wall built keeps the land): the same tiles
/// with every plot's walls' box, front door, roof and storeys given.
#[test]
fn the_land_shade_job_reads_no_house() {
    let mut world = plain();
    for p in &mut world.plots {
        (p.entry, p.house) = (
            Some([p.x + 1.5, p.z]),
            Some([p.x, p.z, p.x + 4.0, p.z + 3.0]),
        );
        (p.roof, p.storeys) = (Some([1.0, 2.0]), Some(2.0));
    }
    let land = client_scene::nature::render_data::land_world(&world);
    let mut with_house = serde_json::to_value(&land).unwrap();
    with_house["plots"] = serde_json::to_value(&world.plots).unwrap();
    let job =
        |v: &serde_json::Value| crate::ground::shade_job(&serde_json::to_vec(v).unwrap()).unwrap();
    assert_eq!(job(&with_house), job(&serde_json::to_value(&land).unwrap()));
}

/// A ground kept for another lot on the same land (`Ground::unattached`, a focus switch) is the one made for that
/// lot's slots and pad: its tiles, pads and mask as made afresh.
#[test]
fn a_ground_copied_for_another_lot_is_the_one_made_for_it() {
    use crate::ground::{Ground, Looks};
    // (A land its town follows, so the lots have pads: `golden.rs`' "follow".)
    let mut world = plain();
    let mut baked = bake_land(&LandscapeLayout::new(&world, Growth::default()), SIDE, SIDE);
    let cols = baked.cols as usize;
    for j in 0..baked.rows as usize {
        for i in 0..cols {
            baked.h[j * cols + i] += (i as f64 * 2.0 + j as f64 * 1.5).round() as i16;
        }
    }
    baked.seeded = "follow".into();
    world.meta.as_mut().unwrap().land = Some(client_worldgen::land::encode_land(&baked, None));
    let looks = |slot: u16, stone: u16, datum: f64| Looks {
        slot,
        stone,
        datum,
        reach: [150.0, 350.0],
    };
    let first = Ground::new(
        LandscapeLayout::new(&world, Growth::default()),
        looks(3, 4, 0.0),
    );
    let copy = first.unattached(looks(7, 9, 1.5));
    let fresh = Ground::new(
        LandscapeLayout::new(&world, Growth::default()),
        looks(7, 9, 1.5),
    );
    assert_eq!(format!("{:?}", copy.tiles), format!("{:?}", fresh.tiles));
    assert_eq!(format!("{:?}", copy.pads), format!("{:?}", fresh.pads));
    assert_eq!(format!("{:?}", copy.looks), format!("{:?}", fresh.looks));
    assert_eq!(copy.mask, fresh.mask);
    assert!(!fresh.pads.tiles.is_empty());
}
