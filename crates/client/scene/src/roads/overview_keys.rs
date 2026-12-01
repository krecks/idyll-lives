//! What the menus' town is built from, as keys: a port of web/src/render/shared/overviewKeys.ts (S-05).
//!
//! The overview builds again only when one changes, and keeps the draws whose own key is the same. Engine-neutral, so the
//! tests can check them. (`surface`: the built surface of the world, if its town follows its land: `land_surface::surface_of`.)

use super::road_meshes::town_roads;
use client_base::chunks::{FNV_OFFSET, hash_string};
use client_base::js::{number_to_string as num, stringify};
use client_base::protocol_world::WorldStructure;
use client_worldgen::built_surface::BuiltSurface;
use serde_json::json;

fn sig(surface: Option<&BuiltSurface>) -> String {
    surface.map_or("-".to_string(), |s| s.roads_sig().to_string())
}

/// What the town's road mesh is made from (`town_road_mesh`): its roads and junctions, and on a land the town follows their heights.
pub fn road_key(world: &WorldStructure, surface: Option<&BuiltSurface>) -> String {
    let roads = town_roads(world);
    let text = stringify(&json!([&*roads, world.junctions]));
    format!("{}|{}", hash_string(&text, FNV_OFFSET), sig(surface))
}

/// Identity of a town layout: the overview builds again only when it changes. Its roads are in it (`road_key`): a road
/// drawn with no lot along it changes nothing else, and the town would keep its old road mesh while the land under it was
/// graded for the new one. `roads`: its `road_key`.
pub fn town_key(world: &WorldStructure, roads: &str) -> String {
    let meta = world.meta.as_ref();
    let objects = world
        .objects
        .iter()
        .fold(0.0, |a, o| a + o.x * 31.0 + o.z * 7.0 + o.rot);
    let paths = meta
        .and_then(|m| m.paths.as_ref())
        .map(|ps| {
            ps.iter()
                .map(|r| format!("{},{},{}", num(r.x), num(r.z), num(r.w)))
                .collect::<Vec<_>>()
                .join(";")
        })
        .unwrap_or_default();
    let home = match meta.and_then(|m| m.home) {
        Some(Some(h)) => num(h),
        _ => "-".to_string(),
    };
    [
        num(meta.and_then(|m| m.seed).unwrap_or(0.0)),
        num(world.width),
        num(world.depth),
        world
            .plots
            .iter()
            .map(|p| {
                p.house.map_or("-".to_string(), |h| {
                    h.iter().map(|v| num(*v)).collect::<Vec<_>>().join(",")
                })
            })
            .collect::<Vec<_>>()
            .join(";"),
        world.openings.len().to_string(),
        world.objects.len().to_string(),
        num(objects),
        paths,
        stringify(&meta.and_then(|m| m.world.as_ref())),
        home,
        roads.to_string(),
    ]
    .join("|")
}

/// What a town's lots with a look are drawn closed from (`lotLookBuilding`): their looks, their places' hours and the flats
/// on them, and on a land it follows the surface's roads (as the road mesh is keyed: `road_key`).
pub fn looks_key(world: &WorldStructure, surface: Option<&BuiltSurface>) -> String {
    let meta = world.meta.as_ref();
    let hours: Vec<_> = meta
        .and_then(|m| m.places.as_ref())
        .into_iter()
        .flatten()
        .map(|p| json!(p.hours))
        .collect();
    let flats: Vec<_> = world.flats.iter().flatten().map(|f| json!(f.of)).collect();
    let text = stringify(&json!([
        hours,
        meta.and_then(|m| m.lot_looks.as_ref()),
        flats
    ]));
    format!("{}|{}", hash_string(&text, FNV_OFFSET), sig(surface))
}
