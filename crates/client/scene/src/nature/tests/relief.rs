//! Ported from web/tests/landRelief.test.ts: a world without a relief grid draws exactly as it did (the TS's goldens);
//! one with it stands in its valley, flat by what is built and no steeper from it than its `slope`, its mountains
//! carried on past the world's edge; its trees, bushes and beaches follow `scatter`, `scrub` and `beach`; and the
//! landscape's key tells such worlds apart.

use super::fixtures::{SIDE, digest, mountains, plain, plain_world, relief_world};
use crate::environment::RGB;
use crate::nature::{APRON, Growth, LandscapeLayout, Woods};
use client_base::protocol_world::WorldStructure;
use serde_json::{Value, json};
use std::collections::BTreeMap;

fn layout(world: &WorldStructure) -> LandscapeLayout<'_> {
    LandscapeLayout::new(world, Growth::default())
}

/// Heights on a grid over the world and its ring (every `step` m), and the terrain's colours there.
pub fn terrain(land: &LandscapeLayout, from: f64, to: f64, step: f64) -> (String, String) {
    let n = ((to - from) / step).floor() as usize + 1;
    let mut positions = vec![0f32; n * n * 3];
    for v in 0..n * n {
        positions[v * 3] = (from + (v % n) as f64 * step) as f32;
        positions[v * 3 + 2] = (from + (v / n) as f64 * step) as f32;
    }
    let mut colors = vec![0f32; n * n * 4];
    land.painter().shade_terrain(&mut positions, &mut colors);
    (digest(positions), digest(colors))
}

/// The woods' placements, model by model.
pub fn woods_digest(w: &Woods) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (part, map) in [("near", &w.near), ("far", &w.far)] {
        for (key, list) in map {
            out.insert(
                format!("{part}:{key}"),
                format!("{}:{}", list.len(), digest(list.iter().flatten().copied())),
            );
        }
    }
    out
}

/// An older town (before worlds): one street, no `world` look.
fn classic_town() -> WorldStructure {
    let mut world = plain();
    world.width = 64.0;
    world.depth = 40.0;
    world.rooms = vec![0; 64 * 40];
    world.plots = Vec::new();
    world.meta = serde_json::from_value(
        json!({ "seed": 9, "name": "Oldton", "streets": [{ "x": 0, "z": 18, "w": 64, "d": 6 }] }),
    )
    .expect("a meta");
    world
}

fn golden(v: Value) -> BTreeMap<String, String> {
    v.as_object()
        .expect("an object")
        .iter()
        .map(|(k, v)| (k.clone(), v.as_str().expect("a string").to_string()))
        .collect()
}

#[test]
fn a_big_world_with_zones_no_relief() {
    let world = plain();
    let mut land = layout(&world);
    let (heights, colours) = terrain(&land, -260.0, SIDE + 260.0, 6.0);
    let w = woods_digest(&land.woods());
    let lawns = land.lawns(&world);
    let lawns = digest(
        lawns
            .iter()
            .flat_map(|l| l.matrices.iter().flatten().copied()),
    );
    assert_eq!(
        (heights.as_str(), colours.as_str()),
        ("cc4631e9", "6f62ea28")
    );
    assert_eq!(
        w,
        golden(
            json!({"far:model.bush":"1201:71e33ff6","far:model.bush.small":"487:52bbe0d0","far:model.farm.hayBale":"7:205a2dea","far:model.pine":"488:68c582b7","far:model.rock":"656:10660c70","far:model.spruce":"335:f54922f5","far:model.tree":"3171:3020b443","far:model.tree.birch":"261:209f8e7e","far:model.tree.fruit":"28:4c72c889","far:model.tree.maple":"1736:8d54ba9b"})
        )
    );
    assert_eq!(lawns, "4b71cdc7");
}

#[test]
fn a_big_world_among_mountains_no_relief() {
    let world = plain_world(mountains(), "mountain");
    let mut land = layout(&world);
    let (heights, colours) = terrain(&land, -260.0, SIDE + 260.0, 6.0);
    assert_eq!(
        (heights.as_str(), colours.as_str()),
        ("99aa25fc", "63b95b90")
    );
    assert_eq!(
        woods_digest(&land.woods()),
        golden(
            json!({"far:model.bush":"359:63a80636","far:model.bush.small":"200:d758ce5a","far:model.pine":"1045:6a45873b","far:model.rock":"271:28fb031c","far:model.spruce":"629:f7a4db69","far:model.tree":"399:353b5678","far:model.tree.birch":"36:d9a2a06e","far:model.tree.fruit":"28:220213d6","far:model.tree.maple":"214:8aa06b91"})
        )
    );
}

#[test]
fn an_older_town() {
    let world = classic_town();
    let mut land = layout(&world);
    let (heights, colours) = terrain(&land, -150.0, 214.0, 3.0);
    assert_eq!(
        (heights.as_str(), colours.as_str()),
        ("f391c28a", "8c5a0ae9")
    );
    assert_eq!(
        woods_digest(&land.woods()),
        golden(
            json!({"near:model.bush":"2:c5faa332","near:model.bush.small":"5:6bb28f64","near:model.spruce":"1:b1c81838","near:model.tree":"11:ae55fa60","near:model.tree.birch":"3:5440220c","near:model.tree.maple":"8:e7c6ae","far:model.bush":"205:852147cf","far:model.bush.small":"105:f84ed439","far:model.pine":"251:e78b8c23","far:model.rock":"155:2ae41767","far:model.spruce":"153:89be27b5","far:model.tree":"560:e6daf014","far:model.tree.birch":"54:461e762d","far:model.tree.maple":"313:d3e19b5e"})
        )
    );
}

/// The valley with no swell or rim (`hills`, `rim` 0): its land is the relief's alone.
fn bare(top: f64, extra: Value, kind: &str) -> WorldStructure {
    let mut land = json!({ "hills": 0, "rim": 0, "slope": 0.4 });
    for (k, v) in extra.as_object().into_iter().flatten() {
        land[k] = v.clone();
    }
    relief_world(top, land, kind)
}

#[test]
fn the_land_stands_as_the_grid_has_it_flat_by_what_is_built_and_no_steeper_from_it_than_its_slope()
{
    let world = bare(150.0, json!({}), "country");
    let land = layout(&world);
    let (mut highest, mut free) = (0f64, 0);
    let mut z = 4.0;
    while z < SIDE {
        let mut x = 4.0;
        while x < SIDE {
            let h = land.ground(x, z);
            let dist = land.distance_to_town(x, z);
            if land.water_edge(x, z) <= -12.0 {
                highest = highest.max(h);
                if dist <= APRON {
                    assert_eq!(h, 0.0);
                }
                assert!(h <= 0.4 * (dist - APRON).max(0.0) + 1e-9);
                let r = land.relief_at(x, z);
                if 0.4 * (dist - APRON) > r * 1.2 + 8.0 {
                    assert!(h >= r * 0.85 - 1e-6);
                    assert!(h <= r * 1.15 + 1e-6);
                    free += 1;
                }
            }
            x += 7.0;
        }
        z += 7.0;
    }
    assert!(free > 500, "{free}");
    assert!(highest > 80.0, "{highest}");
}

#[test]
fn the_grid_is_read_between_its_cells_and_past_the_world_edge_as_at_the_edge() {
    let world = bare(120.0, json!({}), "country");
    let land = layout(&world);
    let r = world.meta.as_ref().unwrap().relief.as_ref().unwrap();
    let cols = r.cols as usize;
    assert!(
        (land.relief_at(8.0 + 16.0 * 3.0, 8.0 + 16.0 * 30.0) - r.h[30 * cols + 3] / 10.0).abs()
            < 5e-6
    );
    assert!(
        (land.relief_at(16.0 * 4.0, 8.0 + 16.0 * 30.0)
            - (r.h[30 * cols + 3] + r.h[30 * cols + 4]) / 20.0)
            .abs()
            < 5e-6
    );
    for z in [20.0, 300.0, 500.0] {
        assert_eq!(land.relief_at(-80.0, z), land.relief_at(0.0, z));
        assert_eq!(land.relief_at(SIDE + 80.0, z), land.relief_at(SIDE, z));
    }
    assert_eq!(land.relief_at(-50.0, -50.0), land.relief_at(0.0, 0.0));
}

#[test]
fn a_world_among_mountains_ridges_on_its_high_ground_and_the_range_carried_on_past_its_edge() {
    let (pw, aw) = (
        bare(140.0, json!({ "slope": 3 }), "country"),
        bare(140.0, json!({ "slope": 3, "mountains": 140 }), "mountain"),
    );
    let (plain, alpine) = (layout(&pw), layout(&aw));
    let mut rough = 0f64;
    let mut x = 10.0;
    while x < SIDE {
        if plain.ground(x, 260.0) < 12.0 {
            assert_eq!(alpine.ground(x, 260.0), plain.ground(x, 260.0));
        }
        rough = rough.max((alpine.ground(x, 505.0) - plain.ground(x, 505.0)).abs());
        x += 9.0;
    }
    assert!(rough > 5.0);
    let mean = |f: &dyn Fn(f64) -> (f64, f64)| {
        let mut sum = 0.0;
        let mut t = 0.0;
        while t < 1.0 {
            let (x, z) = f(t);
            sum += alpine.ground(x, z);
            t += 0.01;
        }
        sum / 100.0
    };
    let north = [
        mean(&|t| (t * SIDE, SIDE)),
        mean(&|t| (t * SIDE, SIDE + 180.0)),
    ];
    let west = [
        mean(&|t| (0.0, SIDE / 2.0 + (t * SIDE) / 2.0)),
        mean(&|t| (-180.0, SIDE / 2.0 + (t * SIDE) / 2.0)),
    ];
    assert!(north[0] > 100.0);
    assert!(north[1] > north[0] + 4.0);
    assert!(north[1] < north[0] + 60.0);
    assert!(west[1] > west[0] + 50.0);
    assert_eq!(alpine.ground(256.0, 256.0), 0.0);
}

#[test]
fn a_treeline_at_about_0_3_of_the_mountains_not_the_classic_12_m() {
    let world = bare(
        150.0,
        json!({ "mountains": 150, "forest": 0.1 }),
        "mountain",
    );
    let mut land = layout(&world);
    let w = land.woods();
    let ys: Vec<f32> = w
        .far
        .iter()
        .filter(|(k, _)| *k != "model.tree.fruit")
        .flat_map(|(_, list)| list.iter().map(|m| m[13]))
        .collect();
    assert!(ys.iter().copied().fold(f32::NEG_INFINITY, f32::max) < 150.0 * 0.3 + 10.0);
    assert!(ys.iter().filter(|&&y| y > 12.0 + 10.0).count() > 20);
}

#[test]
fn without_a_slope_given_the_grid_rises_no_steeper_than_0_5_from_what_is_built() {
    let world = relief_world(150.0, json!({ "hills": 0, "rim": 0 }), "country");
    let land = layout(&world);
    let mut z = 4.0;
    while z < SIDE {
        let mut x = 4.0;
        while x < SIDE {
            if land.water_edge(x, z) < -12.0 {
                assert!(
                    land.ground(x, z)
                        <= 0.5 * (land.distance_to_town(x, z) - APRON).max(0.0) + 1e-9
                );
            }
            x += 11.0;
        }
        z += 11.0;
    }
}

fn count(extra: Value) -> (usize, usize) {
    let world = plain_world(extra, "country");
    let w = layout(&world).woods();
    let n = |k: &str| w.far.get(k).map_or(0, |l| l.len());
    let all = w.far.values().map(|l| l.len()).sum();
    (all, n("model.bush") + n("model.bush.small"))
}

#[test]
fn scatter_thins_or_thickens_the_trees_out_on_open_land() {
    let (few, usual, many) = (
        count(json!({ "scatter": 0.5 })),
        count(json!({})),
        count(json!({ "scatter": 2 })),
    );
    assert!((few.0 as f64) < usual.0 as f64 * 0.85);
    assert!((many.0 as f64) > usual.0 as f64 * 1.15);
}

#[test]
fn scrub_is_the_share_of_bushes() {
    let (usual, heath) = (count(json!({})), count(json!({ "scrub": 0.6 })));
    assert!((usual.1 as f64) / (usual.0 as f64) < 0.3);
    assert!((heath.1 as f64) / (heath.0 as f64) > 0.5);
}

#[test]
fn beach_how_far_the_sand_reaches_from_the_shore() {
    let (ww, nw) = (
        plain_world(json!({ "beach": 8 }), "country"),
        plain_world(json!({ "beach": 3 }), "country"),
    );
    let (wide, narrow) = (layout(&ww), layout(&nw));
    let (wp, np) = (wide.painter(), narrow.painter());
    let mut out = RGB::default();
    let mut tried = 0;
    let mut a = 0.0;
    while a < std::f64::consts::PI * 2.0 {
        let mut r = 20.0;
        while r < 70.0 {
            let (x, z) = (60.0 + libm::cos(a) * r, 300.0 + libm::sin(a) * r);
            let e = wide.water_edge(x, z);
            if !(e > -5.5 || e < -6.0) {
                assert!(wp.terrain_colour(x, z, wide.height_at(x, z), &mut out) < 0.6);
                assert!(np.terrain_colour(x, z, narrow.height_at(x, z), &mut out) > 0.6);
                tried += 1;
                break;
            }
            r += 0.5;
        }
        a += 0.2;
    }
    assert!(tried > 10, "{tried}");
}

#[test]
fn the_key_tells_apart_worlds_that_differ_only_in_their_options_zones_or_relief() {
    let plain_w = plain();
    let mut keys = std::collections::HashSet::from([LandscapeLayout::key(&plain_w)]);
    let mut with_options = plain();
    with_options
        .meta
        .as_mut()
        .unwrap()
        .world
        .as_mut()
        .unwrap()
        .options = serde_json::from_value(
        json!({ "town": "town", "villages": "few", "hills": "rolling", "woods": "wooded" }),
    )
    .unwrap();
    keys.insert(LandscapeLayout::key(&with_options));
    let mut fewer = plain();
    fewer
        .meta
        .as_mut()
        .unwrap()
        .zones
        .as_mut()
        .unwrap()
        .remove(0);
    keys.insert(LandscapeLayout::key(&fewer));
    let relief = relief_world(120.0, json!({}), "country");
    keys.insert(LandscapeLayout::key(&relief));
    let mut other = relief_world(120.0, json!({}), "country");
    other.meta.as_mut().unwrap().relief.as_mut().unwrap().h[500] += 1.0;
    keys.insert(LandscapeLayout::key(&other));
    assert_eq!(keys.len(), 5);
    assert_eq!(
        LandscapeLayout::key(&relief_world(120.0, json!({}), "country")),
        LandscapeLayout::key(&relief)
    );
}
