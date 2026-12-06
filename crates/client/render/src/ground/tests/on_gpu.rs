//! The ground on this machine's GPU, in a lot: `terrainTiles.test.ts`' first case (the levels not drawn let go, the
//! one drawn kept) as the core's rows have it, a stamp written into the levels in place, and the stamp's time
//! (`land.mjs`' counterpart: `cargo test -p client-render --release --lib -- --ignored ground_stamp --nocapture`).

use super::fixtures::{SIDE, plain};
use crate::frame::Diag;
use crate::gpu::instances::flags::HIDDEN;
use crate::gpu::measure::tests::renderer;
use crate::gpu::meshes::NONE;
use crate::ground::paths::Painter;
use crate::ground::{Ground, Looks};
use crate::lot::{Camera, Light, Lot, Scene, Surface, test_sun};
use crate::pipelines::{How, Key, Layouts, Set};
use client_base::protocol_world::WorldStructure;
use client_base::render_types::{Shading, WallMode};
use client_scene::land_bake::{SampleRect, bake_land};
use client_scene::nature::{Growth, LandscapeLayout};

/// The plain fixture's ground in a lot of nothing else, on the GPU; None without an adapter.
pub(crate) fn grounded(
    world: &WorldStructure,
) -> Option<(crate::frame::Renderer, Lot, Ground<'_>)> {
    let mut renderer = renderer(320, 180)?;
    let layouts = Layouts::new(&renderer.gpu.device);
    let key = Key::new(&renderer.gpu, &renderer.quality.settings);
    let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
    pollster::block_on(fill);
    let mut scene = Scene::default();
    let slot = scene.surface(Surface::plain(0.9, 0.0));
    let stone = scene.surface(Surface::plain(0.8, 0.0));
    let mut layout = LandscapeLayout::new(world, Growth::default());
    layout.set_land(Some(bake_land(&layout, SIDE, SIDE)));
    let sun = test_sun(&mut renderer, [256.0, 0.0, 256.0], 30.0);
    let mut lot = Lot::new(
        &renderer.gpu,
        &layouts,
        &set,
        &scene,
        &[],
        [256.0, 0.0, 256.0],
        30.0,
        sun,
    )
    .ok()?;
    let mut ground = Ground::new(
        layout,
        Looks {
            slot,
            stone,
            datum: 0.0,
            reach: [150.0, 350.0],
        },
    );
    let (painter, fill) = Painter::start(&renderer.gpu);
    pollster::block_on(fill);
    ground.attach(&mut lot, &renderer.gpu, &layouts, &painter);
    Some((renderer, lot, ground))
}

fn draw(renderer: &mut crate::frame::Renderer, lot: &mut Lot, now: f64) {
    let camera = Camera {
        eye: [256.0, 120.0, 100.0],
        target: [256.0, 0.0, 256.0],
        fov: 0.7,
        near: 0.3,
        far: 2000.0,
    };
    let light = Light {
        minute: 600.0,
        shading: Shading::Soft,
        diag: Diag::default(),
        fog: None,
        walls: WallMode::Cutaway,
        page: false,
    };
    lot.plan(&mut renderer.budget, &light);
    renderer.gate.scene_changed();
    renderer.frame(now, 0.0, |frame| {
        lot.draw(frame, &camera, &light, (320, 180))
    });
}

#[test]
fn the_levels_not_drawn_are_let_go_the_one_drawn_is_kept() {
    let world = plain();
    let Some((mut renderer, mut lot, mut ground)) = grounded(&world) else {
        return;
    };
    let count = ground.tiles.tiles.len();
    // Every tile drawn by one instance at its middle level; the two coarser made, the finest not.
    draw(&mut renderer, &mut lot, 16.0);
    assert!(lot.draws.0 >= 9, "the tiles in view drawn: {:?}", lot.draws);
    let g = ground.gpu.as_ref().expect("attached");
    assert!(g.instances.iter().all(|&i| i != NONE));
    assert!(
        g.meshes
            .iter()
            .all(|m| m[0] == NONE && m[1] != NONE && m[2] != NONE)
    );
    // Near: the finest made where the camera's target is; far off: let go again, the one drawn kept.
    ground.frame(&mut lot, &renderer.gpu, (256.0, 256.0), (0.0, 0.0), 0.0);
    let g = ground.gpu.as_ref().expect("attached");
    let near: Vec<usize> = (0..count).filter(|&k| g.meshes[k][0] != NONE).collect();
    assert!(!near.is_empty() && near.len() < count);
    for &k in &near {
        assert_eq!(lot.core.instances.get(g.instances[k]).mesh, g.meshes[k][0]);
    }
    draw(&mut renderer, &mut lot, 33.0);
    ground.frame(&mut lot, &renderer.gpu, (9000.0, 9000.0), (0.0, 0.0), 0.0);
    let g = ground.gpu.as_ref().expect("attached");
    assert!(g.meshes.iter().all(|m| m[0] == NONE));
    assert!(g.free.len() >= near.len(), "their rows given back");
    for k in 0..count {
        assert_eq!(lot.core.instances.get(g.instances[k]).mesh, g.meshes[k][2]);
    }
    draw(&mut renderer, &mut lot, 50.0);
}

#[test]
fn a_block_of_far_tiles_is_drawn_whole_and_cut_again_near() {
    let world = plain();
    let Some((mut renderer, mut lot, mut ground)) = grounded(&world) else {
        return;
    };
    // Far off: every tile draws its coarsest level, which lies in its block's room; every block drawn in their stead.
    ground.frame(&mut lot, &renderer.gpu, (9000.0, 9000.0), (0.0, 0.0), 0.0);
    draw(&mut renderer, &mut lot, 16.0);
    let joined = lot.draws.0;
    let g = ground.gpu.as_ref().expect("attached");
    let per = crate::ground::tiles::level_vertices(crate::ground::tiles::TILE_LODS[2]) as u32;
    for b in &g.blocks {
        assert!(b.joined);
        assert!(!(lot.core.instances.get(b.instance).flags & HIDDEN != 0));
        for (t, &k) in b.tiles.iter().enumerate() {
            assert_eq!(
                lot.core.meshes.row(g.meshes[k][2]).base_vertex,
                b.base + t as u32 * per
            );
            assert!((lot.core.instances.get(g.instances[k]).flags & HIDDEN != 0));
        }
    }
    // Near: the blocks round the target cut into their tiles again, the rest stay whole.
    ground.frame(&mut lot, &renderer.gpu, (256.0, 256.0), (0.0, 0.0), 0.0);
    draw(&mut renderer, &mut lot, 33.0);
    let g = ground.gpu.as_ref().expect("attached");
    let cut: Vec<&super::super::Block> = g.blocks.iter().filter(|b| !b.joined).collect();
    assert!(!cut.is_empty());
    for b in cut {
        assert!((lot.core.instances.get(b.instance).flags & HIDDEN != 0));
        assert!(
            b.tiles
                .iter()
                .all(|&k| !(lot.core.instances.get(g.instances[k]).flags & HIDDEN != 0))
        );
    }
    assert!(
        lot.draws.0 > joined,
        "more draws near: {:?} against {joined}",
        lot.draws
    );
}

#[test]
fn a_stamp_writes_only_its_tiles_rows_in_place() {
    let world = plain();
    let Some((mut renderer, mut lot, mut ground)) = grounded(&world) else {
        return;
    };
    ground.frame(&mut lot, &renderer.gpu, (180.0, 180.0), (0.0, 0.0), 0.0);
    draw(&mut renderer, &mut lot, 16.0);
    let before = ground.gpu.as_ref().expect("attached").meshes.clone();
    let rows: Vec<_> = (0..before.len())
        .map(|k| {
            lot.core
                .meshes
                .row(before[k][0].min(before[k][1]))
                .base_vertex
        })
        .collect();
    let cols = ground.layout.height_field().expect("a field").cols as usize;
    ground.layout.height_field_mut().expect("a field").h[90 * cols + 90] += 200;
    let tiles = ground.stamp(
        &mut lot,
        &renderer.gpu,
        SampleRect {
            i0: 90.0,
            j0: 90.0,
            i1: 91.0,
            j1: 91.0,
        },
    );
    assert_eq!(tiles.len(), 1);
    let g = ground.gpu.as_ref().expect("attached");
    // (Written into the same rows of the core's buffer: no mesh made, none moved.)
    assert_eq!(g.meshes, before);
    for k in 0..before.len() {
        assert_eq!(
            lot.core
                .meshes
                .row(before[k][0].min(before[k][1]))
                .base_vertex,
            rows[k]
        );
    }
    let k = tiles[0];
    let level = ground.tiles.drawn(k).expect("drawn");
    let h = ground.tiles.drawn_at(180.0, 180.0).expect("a tile there");
    assert!(
        (h - ground.layout.height_at(180.0, 180.0)).abs() < 1e-4,
        "{h}"
    );
    assert_eq!(
        ground.tiles.tiles[k].levels[level].map(|l| l.dirty),
        Some(crate::ground::tiles::Dirty::No)
    );
    draw(&mut renderer, &mut lot, 33.0);
}

/// A brush's stamp as `land.mjs` strokes them (a point a frame, 9 samples across: an 18 m brush), timed: the heights
/// of the tiles round it worked out again and the rows of the levels they draw written into the core's buffer.
#[test]
#[ignore]
fn ground_stamp_timing() {
    let world = plain();
    let Some((mut renderer, mut lot, mut ground)) = grounded(&world) else {
        return;
    };
    ground.frame(&mut lot, &renderer.gpu, (256.0, 256.0), (0.0, 0.0), 0.0);
    draw(&mut renderer, &mut lot, 16.0);
    let cols = ground.layout.height_field().expect("a field").cols as usize;
    let mut times = Vec::new();
    let mut tiles = 0;
    for step in 0..120 {
        let (ci, cj) = (60 + step, 128);
        let field = ground.layout.height_field_mut().expect("a field");
        for j in cj - 4..=cj + 4 {
            for i in ci - 4..=ci + 4 {
                field.h[j * cols + i] += 10;
            }
        }
        let t = std::time::Instant::now();
        let rect = SampleRect {
            i0: (ci - 4) as f64,
            j0: (cj - 4) as f64,
            i1: (ci + 5) as f64,
            j1: (cj + 5) as f64,
        };
        tiles += ground.stamp(&mut lot, &renderer.gpu, rect).len();
        times.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    times.sort_by(f64::total_cmp);
    let mean = times.iter().sum::<f64>() / times.len() as f64;
    eprintln!(
        "ground stamp: {} stamps, {:.2} tiles each; ms mean {mean:.3}, median {:.3}, p95 {:.3}, max {:.3}",
        times.len(),
        tiles as f64 / times.len() as f64,
        times[times.len() / 2],
        times[times.len() * 95 / 100],
        times[times.len() - 1]
    );
    let t = std::time::Instant::now();
    let rect = SampleRect {
        i0: 100.0,
        j0: 120.0,
        i1: 109.0,
        j1: 129.0,
    };
    ground.stroke_done(&mut lot, &renderer.gpu, rect, false);
    eprintln!(
        "ground stroke done: {:.1} ms",
        t.elapsed().as_secs_f64() * 1000.0
    );
}
