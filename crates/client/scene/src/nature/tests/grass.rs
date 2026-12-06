//! Ported from web/tests/grass.test.ts: where the grass grows on a small lot (none indoors, on the indoor half of a split
//! tile, under furniture, on patios and paths, nor right by a wall), made again only round what changed into the same
//! bytes as grown afresh, the field built the same twice from the same town, the gusts carried along the wind as the
//! shader reads them, and the draws' blade counts covering the share asked for at every distance.

use crate::environment::RGB;
use crate::nature::grass::{
    GRASS, GrassField, GrassLand, grass_at, grass_field, grass_lod, grass_lods, grass_share,
    gust_at, gust_noise, sample_gust, town_grass,
};
use crate::nature::{
    BareTiles, Growth, LandscapeLayout, LawnChange, WIND, lawn_changes, lawn_mask, relaid_changes,
};
use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};
use std::rc::Rc;

fn world_of(v: Value) -> WorldStructure {
    let m = json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    let mut v = v;
    v["meshes"] = json!({ "walls": m, "wallsLow": m, "floors": m });
    for k in ["sims", "households", "exits"] {
        v[k] = json!([]);
    }
    v["version"] = json!(1);
    v["lotVersion"] = json!(1);
    v["mode"] = json!("living");
    serde_json::from_value(v).expect("a world")
}

fn thing(id: u32, def: &str, x: f64, z: f64, w: f64, d: f64) -> Value {
    json!({ "id": id, "def": def, "x": x, "z": z, "rot": 0, "w": w, "d": d, "quality": 0 })
}

/// A 12 × 10 lot: a 3 × 3 room (walls round it) at (2, 2), a sofa at (8, 2), a patio tile, a path, and a split tile.
fn lot() -> WorldStructure {
    let (width, depth) = (12, 10);
    let mut rooms = vec![0; width * depth];
    for z in 2..5 {
        for x in 2..5 {
            rooms[z * width + x] = 1;
        }
    }
    let mut walls = Vec::new();
    for x in 2..5 {
        walls.push(json!({ "axis": "h", "x": x, "z": 2 }));
        walls.push(json!({ "axis": "h", "x": x, "z": 5 }));
    }
    for z in 2..5 {
        walls.push(json!({ "axis": "v", "x": 2, "z": z }));
        walls.push(json!({ "axis": "v", "x": 5, "z": z }));
    }
    world_of(json!({
        "width": width, "depth": depth, "objects": [thing(1, "sofa", 8.0, 2.0, 2.0, 1.0)], "plots": [], "rooms": rooms, "walls": walls,
        "openings": [], "diagonals": [{ "axis": "dp", "x": 9, "z": 7, "kind": "wall", "rooms": [0, 2] }], "floors": [[6, 7, 1]],
        "meta": { "paths": [{ "x": 0, "z": 8, "w": 4, "d": 1 }] },
    }))
}

/// Flat land, all lawn, one green, a town `w` × `d`.
struct Flat {
    w: f64,
    d: f64,
}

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
        libm::hypot((-x).max(0.0).max(x - self.w), (-z).max(0.0).max(z - self.d))
    }
}

const LAND: Flat = Flat { w: 12.0, d: 10.0 };

#[test]
fn none_indoors_under_furniture_on_patios_and_paths_nor_by_a_wall_the_rest_is_lawn() {
    let field = grass_field(&lot(), &LAND, GRASS.margin);
    assert_eq!(field.town_w, 12 * GRASS.town_texels as usize);
    assert_eq!(grass_at(&field, 7.5, 5.5), 1.0);
    assert_eq!(grass_at(&field, -5.0, -5.0), 1.0);
    for (x, z) in [(3.5, 3.5), (8.5, 2.5), (9.5, 2.5), (6.5, 7.5), (1.5, 8.5)] {
        assert_eq!(grass_at(&field, x, z), 0.0, "{x} {z}");
    }
    assert_eq!(grass_at(&field, 5.1, 3.5), 0.0);
    assert_eq!(grass_at(&field, 5.6, 3.5), 1.0);
    assert_eq!(grass_at(&field, 9.8, 7.2), 1.0);
    assert_eq!(grass_at(&field, 9.2, 7.8), 0.0);
}

#[test]
fn a_room_built_on_the_lawn_clears_it_and_taking_it_down_brings_it_back() {
    let mut world = lot();
    let mut field = grass_field(&world, &LAND, GRASS.margin);
    let mut mask = lawn_mask(&world, None, None);
    let mut bare = BareTiles::new();
    bare.keep(&world, &mask, None);
    let mut refresh = |field: &mut GrassField, world: &mut WorldStructure, room: u16| {
        let mut next = world.clone();
        next.rooms[5 * 12 + 7] = room;
        let rects = lawn_changes(world, &next);
        mask = lawn_mask(
            &next,
            Some(std::mem::replace(&mut mask, lawn_mask(&next, None, None))),
            rects.as_deref(),
        );
        let change = rects.as_deref().map(|r| LawnChange {
            was: world,
            rects: r,
        });
        let tiles = bare.keep(&next, &mask, change.as_ref());
        town_grass(field, &next, Some(&mask), Some(&tiles), change.as_ref());
        *world = next;
    };
    assert_eq!(grass_at(&field, 7.5, 5.5), 1.0);
    refresh(&mut field, &mut world, 2);
    assert_eq!(grass_at(&field, 7.5, 5.5), 0.0);
    refresh(&mut field, &mut world, 0);
    assert_eq!(grass_at(&field, 7.5, 5.5), 1.0);
}

fn patch_at(field: &GrassField, x: f64, z: f64) -> u8 {
    field.patches[((z - field.z0) / GRASS.patch).floor() as usize * field.pw
        + ((x - field.x0) / GRASS.patch).floor() as usize]
}

#[test]
fn a_patch_with_any_grass_is_drawn_one_all_indoors_is_not() {
    let field = grass_field(&lot(), &LAND, GRASS.margin);
    assert_eq!(patch_at(&field, 7.0, 6.0), 1);
    assert_eq!(patch_at(&field, -10.0, -10.0), 1);
    assert_eq!(patch_at(&field, 3.0, 3.0), 0);
}

#[test]
fn the_same_town_grows_the_same_field() {
    let (a, b) = (
        grass_field(&lot(), &LAND, GRASS.margin),
        grass_field(&lot(), &LAND, GRASS.margin),
    );
    assert_eq!(a.colour, b.colour);
    assert_eq!(a.town, b.town);
    assert_eq!(a.patches, b.patches);
}

#[test]
fn no_grass_on_the_roads_out_of_town_nor_on_the_side_roads_joining_the_streets_past_its_ends() {
    let (width, depth) = (60, 40);
    let world = world_of(json!({
        "width": width, "depth": depth, "objects": [], "plots": [], "rooms": vec![0; width * depth], "walls": [], "openings": [],
        "diagonals": [], "floors": [], "meta": { "seed": 7, "streets": [{ "x": 0, "z": 6, "w": width, "d": 6 }, { "x": 0, "z": 28, "w": width, "d": 6 }], "paths": [] },
    }));
    let layout = LandscapeLayout::new(&world, Growth::default());
    let field = grass_field(&world, &layout.painter(), GRASS.margin);
    assert_eq!(layout.roads.links.len(), 2);
    for r in &layout.roads.links {
        let mut z = r.z;
        while z <= r.z + r.d {
            let mut x = r.x;
            while x <= r.x + r.w {
                assert_eq!(grass_at(&field, x, z), 0.0);
                x += 1.5;
            }
            z += 2.0;
        }
    }
    for road in &layout.roads.roads {
        for p in road {
            assert_eq!(grass_at(&field, p[0], p[1]), 0.0);
        }
    }
    assert!(grass_at(&field, -15.0, 20.0) > 0.0);
}

#[test]
fn the_noise_tiles_read_a_tile_over_it_is_the_same() {
    let noise = gust_noise();
    for (u, v) in [(0.13, 0.71), (0.5, 0.02), (0.99, 0.99)] {
        assert!((sample_gust(&noise, u + 1.0, v) - sample_gust(&noise, u, v)).abs() < 5e-10);
        assert!((sample_gust(&noise, u, v - 1.0) - sample_gust(&noise, u, v)).abs() < 5e-10);
    }
}

#[test]
fn a_gust_rolls_along_the_wind_what_is_here_now_is_downwind_a_second_later() {
    let noise = gust_noise();
    let v = GRASS.gust.speed;
    for (x, z, t) in [(3.0, 4.0, 0.0), (-20.0, 15.0, 7.5), (60.0, -2.0, 123.0)] {
        assert!(
            (gust_at(&noise, t + 1.0, x + WIND.dir[0] * v, z + WIND.dir[1] * v)
                - gust_at(&noise, t, x, z))
            .abs()
                < 5e-7
        );
    }
}

#[test]
fn calm_and_strong_gusts_both_blow_over_a_lawn() {
    let noise = gust_noise();
    let (mut lo, mut hi) = (1f64, 0f64);
    let mut z = 0.0;
    while z < 120.0 {
        let mut x = 0.0;
        while x < 120.0 {
            let g = gust_at(&noise, 0.0, x, z);
            lo = lo.min(g);
            hi = hi.max(g);
            x += 1.5;
        }
        z += 1.5;
    }
    assert!(lo < 0.05);
    assert!(hi > 0.95);
}

#[test]
fn every_draw_has_the_blades_its_share_asks_for_and_not_many_more() {
    let lods = grass_lods();
    for density in [1.0, 0.5] {
        let mut d = 0.0;
        while d < 200.0 {
            let want = grass_share(d, density) * GRASS.per_patch;
            let lod = grass_lod(d, density);
            let have = lods[lod].blades;
            assert!(have >= want.min(lods[0].blades) - 1e-9);
            if lod < lods.len() - 1 {
                assert!(have <= want * std::f64::consts::SQRT_2 + 1.0);
            }
            d += 0.25;
        }
    }
}

#[test]
fn the_share_falls_as_near_over_d_past_near_and_with_the_presets_density() {
    assert_eq!(grass_share(5.0, 1.0), 1.0);
    assert!((grass_share(GRASS.near * 2.0, 1.0) - 0.5).abs() < 5e-10);
    assert!((grass_share(GRASS.near * 2.0, 0.5) - 0.25).abs() < 5e-10);
}

/// A 40 × 30 town of two storeys: two plots, a house with a door, a split tile and a patio on the first, a fence and a
/// gate, a path, a bench, a tree and a bed.
pub(super) fn town() -> WorldStructure {
    let (width, sd) = (40usize, 30usize);
    let mut rooms = vec![0; width * sd * 2];
    let mut room = |x0: usize, z0: usize, x1: usize, z1: usize, id: u16, storey: usize| {
        for z in z0..z1 {
            for x in x0..x1 {
                rooms[(z + storey * sd) * width + x] = id;
            }
        }
    };
    room(5, 5, 10, 9, 1, 0);
    room(5, 5, 10, 9, 2, 1);
    let mut walls = Vec::new();
    for x in 5..10 {
        walls.push(json!({ "axis": "h", "x": x, "z": 5 }));
        walls.push(json!({ "axis": "h", "x": x, "z": 9 }));
    }
    for z in 5..9 {
        walls.push(json!({ "axis": "v", "x": 5, "z": z }));
        walls.push(json!({ "axis": "v", "x": 10, "z": z }));
    }
    let mut bed = thing(4, "raisedBed", 6.0, 12.0, 2.0, 1.0);
    bed["offset"] = json!([30, -20]);
    let plot = |x: f64, w: f64| json!({ "id": 0, "name": "", "x": x, "z": 2, "w": w, "d": 14, "public": false, "entry": null, "house": null });
    world_of(json!({
        "width": width, "depth": sd * 2, "storeys": 2, "storeyDepth": sd,
        "objects": [thing(1, "sofa", 6.0, 6.0, 2.0, 1.0), thing(2, "parkBench", 12.0, 6.0, 2.0, 1.0), thing(3, "garden.maple", 14.0, 10.0, 2.0, 2.0), bed],
        "plots": [plot(2.0, 16.0), plot(22.0, 14.0)], "rooms": rooms, "walls": walls,
        "openings": [{ "kind": "door", "axis": "h", "x": 7, "z": 9 }, { "kind": "window", "axis": "v", "x": 10, "z": 6 }],
        "diagonals": [{ "axis": "dp", "x": 11, "z": 8, "kind": "wall", "rooms": [0, 1] }],
        "fences": (0..6).map(|k| json!({ "axis": "v", "x": 18, "z": 4 + k, "kind": if k == 2 { "gate" } else { "fence" } })).collect::<Vec<_>>(),
        "floors": [[11, 10, 1], [12, 10, 1]],
        "meta": { "seed": 3, "paths": [{ "x": 7, "z": 10, "w": 1, "d": 5 }] },
    }))
}

fn obj(o: Value) -> client_base::protocol_build::ObjectPlacement {
    let mut t = json!({ "rot": 0, "w": 1, "d": 1, "quality": 0 });
    for (k, v) in o.as_object().unwrap() {
        t[k] = v.clone();
    }
    serde_json::from_value(t).unwrap()
}

#[test]
fn a_thing_bought_moved_and_sold_a_wall_a_room_another_lot_and_a_first_build_each_as_grown_afresh()
{
    let wide = Flat { w: 40.0, d: 30.0 };
    let mut world = town();
    let mut field = grass_field(&world, &wide, GRASS.margin);
    let mut mask = Some(lawn_mask(&world, None, None));
    let mut cache = BareTiles::new();
    cache.keep(&world, mask.as_ref().unwrap(), None);
    let area = |rects: &[[f64; 4]]| {
        rects
            .iter()
            .map(|r| (r[2] - r[0] + 1.0) * (r[3] - r[1] + 1.0))
            .sum::<f64>()
    };
    let w = world.clone();
    let mut step = |what: &str, next: WorldStructure, most: f64| {
        let rects = lawn_changes(&world, &next);
        let said = match &rects {
            None => "all",
            Some(r) if r.is_empty() => "none",
            _ => "some",
        };
        assert_eq!(said, "some", "{what}");
        let rects = rects.unwrap();
        assert!(area(&rects) <= most, "{what}: {}", area(&rects));
        let change = LawnChange {
            was: &world,
            rects: &rects,
        };
        let m = lawn_mask(&next, mask.take(), Some(&rects));
        let bare = cache.keep(&next, &m, Some(&change));
        town_grass(&mut field, &next, Some(&m), Some(&bare), Some(&change));
        let fresh_mask = lawn_mask(&next, None, None);
        let fresh = grass_field(&next, &wide, GRASS.margin);
        assert_eq!(m.hidden, fresh_mask.hidden, "{what} hidden");
        assert_eq!(
            *bare,
            *BareTiles::new().bare_tiles(&next, Some(&fresh_mask)),
            "{what} bare"
        );
        assert_eq!(field.town, fresh.town, "{what} town");
        assert_eq!(field.shade, fresh.shade, "{what} shade");
        assert_eq!(field.lawn, fresh.lawn, "{what} lawn");
        assert_eq!(field.patches, fresh.patches, "{what} patches");
        assert_eq!(m.split_axis, fresh_mask.split_axis, "{what} split");
        // (And the birds' bare tiles, asked again of the same world: kept.)
        assert!(
            Rc::ptr_eq(&cache.bare_tiles(&next, None), &bare),
            "{what} kept"
        );
        mask = Some(m);
        world = next;
        world.clone()
    };
    let mut objects = w.objects.clone();
    objects.insert(
        2,
        obj(json!({ "id": 10, "def": "parkBench", "x": 3, "z": 12, "w": 2 })),
    );
    let w = step("bought", WorldStructure { objects, ..w }, 200.0);
    let objects = w.objects.iter().map(|o| if o.id == 10.0 { obj(json!({ "id": 10, "def": "parkBench", "x": 25, "z": 20, "rot": 1, "w": 1, "d": 2 })) } else { o.clone() }).collect();
    let w = step("moved", WorldStructure { objects, ..w }, 400.0);
    let objects = w.objects.iter().filter(|o| o.id != 10.0).cloned().collect();
    let w = step("sold", WorldStructure { objects, ..w }, 200.0);
    let mut objects = w.objects.clone();
    objects.push(obj(
        json!({ "id": 15, "def": "stool", "x": 20, "z": 18, "size": [40, 90] }),
    ));
    let w = step("stool", WorldStructure { objects, ..w }, 200.0);
    let objects = w
        .objects
        .iter()
        .map(|o| {
            if o.id == 15.0 {
                client_base::protocol_build::ObjectPlacement {
                    rot: 1.0,
                    ..o.clone()
                }
            } else {
                o.clone()
            }
        })
        .collect();
    let w = step("turned", WorldStructure { objects, ..w }, 200.0);
    let objects = w
        .objects
        .iter()
        .map(|o| {
            if o.id == 15.0 {
                client_base::protocol_build::ObjectPlacement {
                    offset: Some([400.0, 0.0]),
                    ..o.clone()
                }
            } else {
                o.clone()
            }
        })
        .collect();
    let w = step("off its tile", WorldStructure { objects, ..w }, 300.0);
    let mut floors = w.floors.clone().unwrap();
    floors.push([20.0, 24.0, 1.0]);
    let w = step(
        "patio",
        WorldStructure {
            floors: Some(floors),
            ..w
        },
        100.0,
    );
    let mut openings = w.openings.clone();
    openings.push(
        serde_json::from_value(json!({ "kind": "door", "axis": "v", "x": 10, "z": 7 })).unwrap(),
    );
    let w = step("door", WorldStructure { openings, ..w }, 100.0);
    let mut objects = w.objects.clone();
    objects.push(obj(
        json!({ "id": 16, "def": "picnicTable", "x": 20, "z": 26, "w": 7 }),
    ));
    let w = step("table", WorldStructure { objects, ..w }, 300.0);
    let mut rooms = w.rooms.clone();
    rooms[26 * 40 + 20] = 5;
    let w = step("under the table", WorldStructure { rooms, ..w }, 300.0);
    let mut objects = w.objects.clone();
    objects.push(obj(
        json!({ "id": 11, "def": "chairGarden", "x": 13, "z": 7 }),
    ));
    let w = step("chair", WorldStructure { objects, ..w }, 200.0);
    let (a, b) = (
        w.objects.iter().position(|o| o.id == 2.0).unwrap(),
        w.objects.iter().position(|o| o.id == 11.0).unwrap(),
    );
    let mut objects = w.objects.clone();
    objects.swap(a, b);
    let w = step("swapped", WorldStructure { objects, ..w }, 1000.0);
    let mut walls = w.walls.clone();
    walls.push(serde_json::from_value(json!({ "axis": "h", "x": 12, "z": 5 })).unwrap());
    walls.push(serde_json::from_value(json!({ "axis": "h", "x": 13, "z": 5 })).unwrap());
    let w = step("wall", WorldStructure { walls, ..w }, 300.0);
    let mut rooms = w.rooms.clone();
    for z in 5..8 {
        for x in 12..14 {
            rooms[z * 40 + x] = 3;
        }
    }
    let mut walls = w.walls.clone();
    walls.push(serde_json::from_value(json!({ "axis": "v", "x": 14, "z": 5 })).unwrap());
    walls.push(serde_json::from_value(json!({ "axis": "v", "x": 14, "z": 6 })).unwrap());
    let mut openings = w.openings.clone();
    openings.push(
        serde_json::from_value(json!({ "kind": "door", "axis": "h", "x": 12, "z": 8 })).unwrap(),
    );
    let mut floors = w.floors.clone().unwrap();
    floors.push([12.0, 7.0, 2.0]);
    let w = step(
        "room",
        WorldStructure {
            rooms,
            walls,
            openings,
            floors: Some(floors),
            ..w
        },
        400.0,
    );
    let diagonals = Some(vec![
        serde_json::from_value(
            json!({ "axis": "dn", "x": 11, "z": 8, "kind": "wall", "rooms": [1, 0] }),
        )
        .unwrap(),
    ]);
    let w = step("diagonal", WorldStructure { diagonals, ..w }, 100.0);
    let mut rooms = w.rooms.clone();
    rooms[36 * 40 + 10] = 2;
    let w = step("upstairs", WorldStructure { rooms, ..w }, 100.0);
    let mut objects = w.objects.clone();
    objects.push(obj(json!({ "id": 12, "def": "tree", "x": 28, "z": 6 })));
    let mut fences = w.fences.clone().unwrap();
    fences.push(
        serde_json::from_value(json!({ "axis": "h", "x": 25, "z": 12, "kind": "fence" })).unwrap(),
    );
    fences.push(
        serde_json::from_value(json!({ "axis": "h", "x": 26, "z": 12, "kind": "gate" })).unwrap(),
    );
    let w = step(
        "other lot",
        WorldStructure {
            objects,
            fences: Some(fences),
            ..w
        },
        500.0,
    );
    // A first build on it: walls, rooms on both storeys, floors, a door, a diagonal and things, all at once.
    let mut built = w.rooms.clone();
    for z in 3..7 {
        for x in 30..34 {
            built[z * 40 + x] = 4;
            built[(z + 30) * 40 + x] = 4;
        }
    }
    let mut new_walls = Vec::new();
    for x in 30..34 {
        new_walls.push(json!({ "axis": "h", "x": x, "z": 3 }));
        new_walls.push(json!({ "axis": "h", "x": x, "z": 7 }));
    }
    for z in 3..7 {
        new_walls.push(json!({ "axis": "v", "x": 30, "z": z }));
        new_walls.push(json!({ "axis": "v", "x": 34, "z": z }));
    }
    let new_walls: Vec<client_base::protocol_build::WallEdge> =
        serde_json::from_value(Value::Array(new_walls)).unwrap();
    let walls = [&new_walls[..4], &w.walls[..], &new_walls[4..]].concat();
    let mut openings = w.openings.clone();
    openings.push(
        serde_json::from_value(json!({ "kind": "door", "axis": "h", "x": 31, "z": 7 })).unwrap(),
    );
    let mut diagonals = w.diagonals.clone().unwrap();
    diagonals.push(
        serde_json::from_value(
            json!({ "axis": "dp", "x": 34, "z": 8, "kind": "wall", "rooms": [4, 0] }),
        )
        .unwrap(),
    );
    let mut floors = w.floors.clone().unwrap();
    floors.extend([[31.0, 4.0, 1.0], [32.0, 4.0, 1.0]]);
    let mut objects = w.objects.clone();
    objects.push(obj(
        json!({ "id": 13, "def": "sofa", "x": 31, "z": 4, "w": 2 }),
    ));
    objects.push(obj(
        json!({ "id": 14, "def": "swingSet", "x": 31, "z": 10, "w": 2, "d": 2 }),
    ));
    let w = step(
        "first build",
        WorldStructure {
            rooms: built,
            walls,
            openings,
            diagonals: Some(diagonals),
            floors: Some(floors),
            objects,
            ..w
        },
        1200.0,
    );
    // Nothing the lawn grows round changed (a new world, its parts the same): nothing to do.
    assert_eq!(
        lawn_changes(
            &w,
            &WorldStructure {
                version: 2.0,
                ..w.clone()
            }
        ),
        Some(Vec::new())
    );
    // Its plots or its paths changed: all of it. (The TS's meta copied as a new object is the same meta here: by value.)
    let mut plots = w.plots.clone();
    plots[1].w = 15.0;
    assert_eq!(
        lawn_changes(&w, &WorldStructure { plots, ..w.clone() }),
        None
    );
    let mut meta = w.meta.clone();
    meta.as_mut().unwrap().paths.as_mut().unwrap()[0].w = 2.0;
    assert_eq!(
        lawn_changes(&w, &WorldStructure { meta, ..w.clone() }),
        None
    );
}

#[test]
fn another_town_taken_on_in_place_grows_as_grown_afresh_made_again_only_round_what_changed() {
    let wide = Flat { w: 40.0, d: 30.0 };
    let world = town();
    // The same town as a new game numbers it (its things and rooms afresh): nothing to do.
    let mut renumbered = world.clone();
    for o in &mut renumbered.objects {
        o.id += 100.0;
    }
    for r in &mut renumbered.rooms {
        *r = if *r == 0 { 0 } else { *r + 5 };
    }
    assert_eq!(relaid_changes(&world, &renumbered), Some(Vec::new()));
    // A lot moved, its tree with it, a path made longer and the things renumbered: round those only, as grown afresh.
    let mut next = renumbered;
    next.plots[1].x = 24.0;
    for o in &mut next.objects {
        if o.def == "garden.maple" {
            o.x = 26.0;
        }
    }
    next.meta.as_mut().unwrap().paths.as_mut().unwrap()[0].d = 8.0;
    let rects = relaid_changes(&world, &next).expect("the same size");
    let area: f64 = rects
        .iter()
        .map(|r| (r[2] - r[0] + 1.0) * (r[3] - r[1] + 1.0))
        .sum();
    assert!(!rects.is_empty() && area < 40.0 * 30.0 * 0.75, "{rects:?}");
    let mut field = grass_field(&world, &wide, GRASS.margin);
    let change = LawnChange {
        was: &world,
        rects: &rects,
    };
    town_grass(&mut field, &next, None, None, Some(&change));
    let fresh = grass_field(&next, &wide, GRASS.margin);
    assert_eq!(field.town, fresh.town);
    assert_eq!(field.shade, fresh.shade);
    assert_eq!(field.lawn, fresh.lawn);
    assert_eq!(field.patches, fresh.patches);
}
