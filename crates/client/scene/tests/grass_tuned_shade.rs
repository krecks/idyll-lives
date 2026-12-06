//! Ported from web/tests/grass.test.ts "a wall whose shade is tuned to reach further": made again as far, as grown
//! afresh. Its own test binary: the tune (`?tune=shade.wall:0.65,3.5`, as the bench's look sheets ask) is read once per
//! process, before anything reads the ground's shade.

use client_base::protocol_world::WorldStructure;
use client_scene::environment::RGB;
use client_scene::nature::grass::{GRASS, GrassLand, grass_field, town_grass};
use client_scene::nature::{BareTiles, LawnChange, lawn_changes, lawn_mask};
use serde_json::json;

struct Flat;

impl GrassLand for Flat {
    fn height_at(&self, _: f64, _: f64) -> f64 {
        0.0
    }
    fn terrain_colour(&self, _: f64, _: f64, _: f64, out: &mut RGB) -> f64 {
        *out = RGB {
            r: 0.5,
            g: 0.7,
            b: 0.3,
        };
        1.0
    }
    fn distance_to_town(&self, x: f64, z: f64) -> f64 {
        libm::hypot((-x).max(0.0).max(x - 12.0), (-z).max(0.0).max(z - 10.0))
    }
}

/// The TS test's two-storey town (`grass.test.ts` `town()`), as far as its walls and rooms go.
fn town() -> WorldStructure {
    let (width, sd) = (40usize, 30usize);
    let mut rooms = vec![0; width * sd * 2];
    for storey in 0..2 {
        for z in 5..9 {
            for x in 5..10 {
                rooms[(z + storey * sd) * width + x] = storey + 1;
            }
        }
    }
    let mut walls = Vec::new();
    for x in 5..10 {
        walls.push(json!({ "axis": "h", "x": x, "z": 5 }));
        walls.push(json!({ "axis": "h", "x": x, "z": 9 }));
    }
    for z in 5..9 {
        walls.push(json!({ "axis": "v", "x": 5, "z": z }));
        walls.push(json!({ "axis": "v", "x": 10, "z": z }));
    }
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    serde_json::from_value(json!({
        "version": 1, "lotVersion": 1, "mode": "living", "width": width, "depth": sd * 2, "storeys": 2, "storeyDepth": sd,
        "objects": [], "sims": [], "households": [], "plots": [], "exits": [], "rooms": rooms, "walls": walls, "openings": [],
        "meta": { "seed": 3 }, "meshes": { "walls": m, "wallsLow": m, "floors": m },
    }))
    .expect("a world")
}

#[test]
fn a_wall_whose_shade_is_tuned_to_reach_further_made_again_as_far_as_grown_afresh() {
    client_scene::tune::set_tune("shade.wall:0.65,3.5");
    assert_eq!(client_scene::ground_shade::GROUND_SHADE.wall, [0.65, 3.5]);
    let world = town();
    let mut field = grass_field(&world, &Flat, GRASS.margin);
    let mask = lawn_mask(&world, None, None);
    let mut cache = BareTiles::new();
    cache.keep(&world, &mask, None);
    let mut next = world.clone();
    next.walls
        .push(serde_json::from_value(json!({ "axis": "h", "x": 25, "z": 8 })).unwrap());
    let rects = lawn_changes(&world, &next).expect("some");
    let change = LawnChange {
        was: &world,
        rects: &rects,
    };
    let now = lawn_mask(&next, Some(mask), Some(&rects));
    let bare = cache.keep(&next, &now, Some(&change));
    town_grass(&mut field, &next, Some(&now), Some(&bare), Some(&change));
    let fresh = grass_field(&next, &Flat, GRASS.margin);
    assert_eq!(field.shade, fresh.shade);
}
