//! The landscape against its golden (`golden.json`, recorded once): a big world as
//! drawn, drawn from its land surveyed (woods and flowers in squares), a land its town follows (the surface, pads and the
//! grass on them), a relief world among mountains and an island: the terrain's heights and colours, `height_at`, the
//! woods, the lawns, the grass field and the farmland's key; the garden dressing, the wind and the gusts' noise.

use super::fixtures::{SIDE, digest, island_world, plain, relief_world};
use super::relief::woods_digest;
use crate::land_bake::bake_land;
use crate::nature::grass::{GrassField, grass_field, gust_noise};
use crate::nature::{Growth, LandscapeLayout, nature_decor, wind_direction, wind_sway_at};
use client_base::protocol_world::WorldStructure;
use client_base::testing::check_golden;
use client_worldgen::land::encode_land;
use serde_json::{Value, json};

const GOLDEN: &str = "crates/client/scene/src/nature/tests/golden.json";

/// `a` and `b` the same, their numbers to 1e-12 relative.
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 1e-12 * x.abs().max(y.abs()).max(1.0)
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(a, b)| same(a, b))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

fn bytes(v: &[u8]) -> String {
    digest(v.iter().map(|&b| f32::from(b)))
}

fn terrain(land: &LandscapeLayout, from: f64, to: f64, step: f64) -> Value {
    let n = ((to - from) / step).floor() as usize + 1;
    let mut positions = vec![0f32; n * n * 3];
    for v in 0..n * n {
        positions[v * 3] = (from + (v % n) as f64 * step) as f32;
        positions[v * 3 + 2] = (from + (v / n) as f64 * step) as f32;
    }
    let mut colors = vec![0f32; n * n * 4];
    land.painter().shade_terrain(&mut positions, &mut colors);
    let heights: Vec<f32> = (0..n * n)
        .map(|v| {
            land.height_at(f64::from(positions[v * 3]), f64::from(positions[v * 3 + 2])) as f32
        })
        .collect();
    json!({ "terrain": digest(positions), "colours": digest(colors), "heights": digest(heights) })
}

fn grass(field: &GrassField) -> Value {
    json!({
        "w": field.w, "d": field.d, "pw": field.pw, "pd": field.pd, "colour": bytes(&field.colour), "ground": digest(field.ground.iter().copied()),
        "patches": bytes(&field.patches), "town": bytes(&field.town), "shade": bytes(&field.shade), "lawn": bytes(&field.lawn),
        "uneven": field.uneven.as_deref().map(bytes),
    })
}

/// Everything the golden keeps of a world's landscape, as `GOLDEN`'s `name` parts.
fn check(
    name: &str,
    world: &WorldStructure,
    land: &mut LandscapeLayout,
    from: f64,
    to: f64,
    step: f64,
) -> Vec<(String, Value)> {
    let t = terrain(land, from, to, step);
    let w = land.woods();
    let sectors =
        [(10.0, 20.0), (-300.0, 700.0), (900.0, -50.0)].map(|(x, z)| w.sectors.sector(x, z));
    let lawns: Vec<Value> = land
        .lawns(world)
        .iter()
        .map(|l| json!({ "key": l.key, "n": l.matrices.len(), "m": digest(l.matrices.iter().flatten().copied()), "t": digest(l.tiles.iter().map(|&t| t as f32)), "clear": l.clear, "cell": l.cell_of(70.0, 300.0) }))
        .collect();
    let p = land.painter();
    let farmland = p.farmland().map(|f| json!({ "box": f.bx, "key": f.key }));
    [
        ("terrain", t["terrain"].clone()),
        ("colours", t["colours"].clone()),
        ("heights", t["heights"].clone()),
        ("woods", serde_json::to_value(woods_digest(&w)).unwrap()),
        ("sector", json!(sectors)),
        ("lawns", Value::Array(lawns)),
        ("grass", grass(&grass_field(world, &p, 40.0))),
        ("farmland", farmland.unwrap_or(Value::Null)),
        (
            "flags",
            json!([land.watered(), land.sea_sheet(), land.mountainous()]),
        ),
        ("near", json!(land.woods_near(80.0, 120.0, 60.0).len())),
    ]
    .into_iter()
    .map(|(k, v)| (format!("/{name}/{k}"), v))
    .collect()
}

#[test]
fn a_big_world_as_drawn_matches_the_golden() {
    let world = plain();
    let parts = check(
        "plain",
        &world,
        &mut LandscapeLayout::new(&world, Growth::default()),
        -260.0,
        SIDE + 260.0,
        8.0,
    );
    check_golden(GOLDEN, parts);
}

#[test]
fn a_big_world_drawn_from_its_land_surveyed_matches_the_golden() {
    let world = plain();
    let mut land = LandscapeLayout::new(&world, Growth::default());
    land.set_land(Some(bake_land(
        &LandscapeLayout::new(&world, Growth::default()),
        SIDE,
        SIDE,
    )));
    check_golden(
        GOLDEN,
        check("field", &world, &mut land, -260.0, SIDE + 260.0, 8.0),
    );
}

#[test]
fn a_land_its_town_follows_matches_the_golden() {
    let world = plain();
    let mut baked = bake_land(&LandscapeLayout::new(&world, Growth::default()), SIDE, SIDE);
    let cols = baked.cols as usize;
    for j in 0..baked.rows as usize {
        for i in 0..cols {
            baked.h[j * cols + i] += client_base::js::round(i as f64 * 2.0 + j as f64 * 1.5) as i16;
        }
    }
    baked.seeded = "follow".into();
    let mut follow = world.clone();
    follow.meta.as_mut().unwrap().land = Some(encode_land(&baked, None));
    let mut land = LandscapeLayout::new(&follow, Growth::default());
    assert!(land.surface.is_some());
    let mut parts = check("follow", &follow, &mut land, -100.0, SIDE + 100.0, 7.0);
    let pads = json!([
        land.pad_at(205.0, 230.0),
        land.pad_at(10.0, 10.0),
        land.height_at(256.0, 256.0),
        land.terrain_at(206.0, 226.0)
    ]);
    parts.push(("/follow/pads".into(), pads));
    check_golden(GOLDEN, parts);
}

#[test]
fn a_relief_world_and_an_island_match_the_golden() {
    let world = relief_world(
        140.0,
        json!({ "slope": 0.75, "mountains": 140 }),
        "mountain",
    );
    let mut parts = check(
        "relief",
        &world,
        &mut LandscapeLayout::new(&world, Growth::default()),
        -260.0,
        SIDE + 260.0,
        9.0,
    );
    let island = island_world();
    parts.extend(check(
        "island",
        &island,
        &mut LandscapeLayout::new(&island, Growth::default()),
        -260.0,
        SIDE + 260.0,
        9.0,
    ));
    check_golden(GOLDEN, parts);
}

#[test]
fn the_dressing_the_wind_and_the_gusts_match_the_golden() {
    let trees: Vec<[f64; 4]> = (0..40)
        .map(|k| {
            [
                3.0 + (k % 8) as f64 * 1.3,
                2.0 + (k / 8) as f64 * 1.7,
                0.8 + (k % 5) as f64 * 0.1,
                k as f64 * 0.3,
            ]
        })
        .collect();
    let decor = |key: &str, items: &[[f64; 4]]| json!(nature_decor(key, items, None, None));
    let bushes: Vec<[f64; 4]> = trees
        .iter()
        .map(|&[x, z, s, y]| [x + 0.5, z, s, y])
        .collect();
    let hedge: Vec<[f64; 4]> = trees
        .iter()
        .map(|&[x, z, s, y]| [x * 0.0 + 40.5 + z % 3.0, z, s, y])
        .collect();
    // (The landscape's keys too, though they are only ever compared with themselves.)
    let keys = json!([
        LandscapeLayout::key(&plain()),
        LandscapeLayout::key(&relief_world(120.0, json!({}), "country")),
        LandscapeLayout::relay_key(&plain())
    ]);
    // The dressing and the wind are held to 1e-12 (their sums are an ulp off the recorded ones): not blessed.
    let want: Value = serde_json::from_str(include_str!("golden.json")).unwrap();
    for (k, got) in [
        ("trees", decor("model.tree", &trees)),
        ("bushes", decor("model.bush", &bushes)),
        ("hedge", decor("model.bush", &hedge)),
        ("other", decor("model.rock", &trees[..3])),
    ] {
        assert!(same(&got, &want["decor"][k]), "decor {k}");
    }
    assert!(same(
        &json!([
            wind_sway_at(3.7, 0.8, 12.0, -5.0),
            wind_sway_at(100.0, 1.0, 300.0, 20.0)
        ]),
        &want["wind"]
    ));
    assert!(same(
        &json!(wind_direction(0.7, 1.0, 2.5)),
        &want["windDir"]
    ));
    check_golden(
        GOLDEN,
        [("/gust", json!(bytes(&gust_noise()))), ("/keys", keys)],
    );
}
