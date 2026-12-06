//! Ported from web/tests/renderData.slow.test.ts: the landscape's data made in the job worker (`render_data.rs`) is the
//! client's, to the byte: the world goes over as the job gets it (`land_world`, through its wire form: JSON here), the
//! land is laid out there again, and the grass field (its town mask made on the client, `with_town_grass`) and the
//! terrain's heights and colours come back as the client's own layout makes them after it has grown its woods and lawns.
//!
//! The TS takes four generated worlds (`generateWorld` + `previewWorld`, G-06/G-08: not ported yet); here the hand-made
//! fixtures stand in for them, and the relief case is the TS's own.

use super::fixtures::{island_world, plain, relief_world};
use crate::nature::grass::grass_field;
use crate::nature::render_data::{
    Land, grass_bytes, grass_job, grass_of_bytes, land_world, with_town_grass,
};
use crate::nature::{Growth, LandscapeLayout};
use client_base::protocol_world::WorldStructure;
use serde_json::json;

/// A terrain tile's grid (as the ground lays one out) at (`x0`, `z0`).
fn grid(x0: f64, z0: f64) -> Vec<f32> {
    let (size, n) = (128.0, 33usize);
    let mut positions = vec![0f32; n * n * 3];
    for v in 0..n * n {
        positions[v * 3] = (x0 + ((v % n) as f64 * size) / (n - 1) as f64) as f32;
        positions[v * 3 + 2] = (z0 + ((v / n) as f64 * size) / (n - 1) as f64) as f32;
    }
    positions
}

/// The world as the job gets it: `land_world`, through the wire.
fn sent(world: &WorldStructure) -> WorldStructure {
    serde_json::from_str(&serde_json::to_string(&land_world(world)).unwrap()).unwrap()
}

/// The client's layout as the ground has it when it asks for the grass: its woods and lawns grown.
fn page(world: &WorldStructure) -> LandscapeLayout<'_> {
    let mut land = LandscapeLayout::new(world, Growth::default());
    land.woods();
    land.lawns(world);
    land
}

fn same_terrain(page: &LandscapeLayout, worker: &Land, at: &[(f64, f64)]) -> Vec<Vec<f32>> {
    at.iter()
        .map(|&(x0, z0)| {
            let mut positions = grid(x0, z0);
            let mut colors = vec![0f32; positions.len() / 3 * 4];
            page.painter().shade_terrain(&mut positions, &mut colors);
            let mut shaded = grid(x0, z0);
            let shaded_colors = worker.shade(&mut shaded);
            assert_eq!(
                shaded.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                positions.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            );
            assert_eq!(
                shaded_colors
                    .iter()
                    .map(|v| v.to_bits())
                    .collect::<Vec<_>>(),
                colors.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            );
            positions
        })
        .collect()
}

#[test]
fn the_workers_grass_field_and_terrain_are_the_pages() {
    for world in [plain(), island_world()] {
        let page = page(&world);
        let wire = sent(&world);
        let worker = Land::new(&wire);
        let field = with_town_grass(worker.grass(&wire, page.ring), &world);
        let direct = grass_field(&world, &page.painter(), page.ring);
        assert!(field.colour.iter().any(|&b| b > 0));
        assert_eq!(field, direct);
        same_terrain(
            &page,
            &worker,
            &[
                (-150.0, -150.0),
                (world.width / 2.0 - 64.0, world.depth / 2.0 - 64.0),
                (world.width + 20.0, -40.0),
            ],
        );
    }
}

/// The `land-grass` job (U-07T): `land_world`'s JSON in, the land part back over the wire, the town mask made here: the
/// page's whole grass field to the byte, a relief land too.
#[test]
fn the_land_grass_job_is_the_pages_grass_field() {
    let relief = relief_world(
        140.0,
        json!({ "slope": 0.75, "mountains": 140 }),
        "mountain",
    );
    for world in [plain(), island_world(), relief] {
        let page = page(&world);
        let input = serde_json::to_vec(&land_world(&world)).unwrap();
        let part = grass_of_bytes(&grass_job(&input).unwrap()).unwrap();
        assert_eq!(grass_bytes(&part), grass_job(&input).unwrap());
        let direct = grass_field(&world, &page.painter(), page.ring);
        assert_eq!(with_town_grass(part, &world), direct);
    }
    assert!(grass_of_bytes(&[0; 40]).is_none());
}

#[test]
fn a_world_with_a_relief_grid_the_workers_terrain_is_the_pages() {
    let world = relief_world(
        140.0,
        json!({ "slope": 0.75, "mountains": 140 }),
        "mountain",
    );
    let page = page(&world);
    let wire = sent(&world);
    let worker = Land::new(&wire);
    let grids = same_terrain(
        &page,
        &worker,
        &[
            (-200.0, -200.0),
            (200.0, 380.0),
            (world.width + 20.0, world.depth - 60.0),
        ],
    );
    // (And the grid's land is there: well above the classic valley's.)
    assert!(
        grids[1]
            .iter()
            .skip(1)
            .step_by(3)
            .copied()
            .fold(f32::NEG_INFINITY, f32::max)
            > 40.0
    );
}

/// What the job's work costs (native; `cargo test --release -- --ignored nature_timing --nocapture`).
#[test]
#[ignore]
fn nature_timing() {
    let world = relief_world(
        140.0,
        json!({ "slope": 0.75, "mountains": 140 }),
        "mountain",
    );
    let t = std::time::Instant::now();
    let mut land = LandscapeLayout::new(&world, Growth::default());
    let laid = t.elapsed();
    let t = std::time::Instant::now();
    land.woods();
    let woods = t.elapsed();
    let t = std::time::Instant::now();
    land.lawns(&world);
    let lawns = t.elapsed();
    let t = std::time::Instant::now();
    let field = grass_field(&world, &land.painter(), land.ring);
    let grass = t.elapsed();
    let t = std::time::Instant::now();
    for (x0, z0) in [(-200.0, -200.0), (200.0, 380.0), (532.0, 452.0), (0.0, 0.0)] {
        let mut p = grid(x0, z0);
        let mut c = vec![0f32; p.len() / 3 * 4];
        land.painter().shade_terrain(&mut p, &mut c);
    }
    let shade = t.elapsed() / 4;
    println!(
        "layout {laid:?} woods {woods:?} lawns {lawns:?} grass {grass:?} ({}x{}) shade a tile {shade:?}",
        field.w, field.d
    );
}
