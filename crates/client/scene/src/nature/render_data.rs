//! The landscape's data as a job worker builds it: a port of web/src/render/shared/renderData.ts (S-07).
//!
//! The grass field's land part (`land_grass`, a texel a metre over the land: seconds of work round a big world), the
//! terrain's heights and colours (`Painter::shade_terrain`) and the land surveyed as a height field (`bake_land`). The
//! job lays the land out again from the same world (`land_world`: deterministic, the same numbers as the client's) and
//! sends back arrays; the client only builds buffers and textures from them, and makes the town's mask itself
//! (`with_town_grass`). The TS's worker plumbing (`LazyWorker`, `OffThreadLand`, the message types) is the job
//! worker's (A-04); the town's road mesh it also made is `roads::road_meshes::town_road_mesh`.

use super::grass::{GrassField, land_grass, town_grass};
use super::{Growth, LandscapeLayout, ground_depth};
use crate::land_bake::bake_land;
use client_base::protocol_world::WorldStructure;
use client_worldgen::land::Land as HeightField;

/// What of a world the land is laid out from: its size, its lots, its meta (seed, landscape, roads, zones) and its
/// junctions. The town's own contents (rooms, walls, furniture: millions of tiles in a big world) stay with the client:
/// the town's lawn mask is made there (`with_town_grass`).
pub fn land_world(world: &WorldStructure) -> WorldStructure {
    let mut out = world_defaults();
    out.version = world.version;
    out.lot_version = world.lot_version;
    out.mode = world.mode;
    out.width = world.width;
    out.depth = world.depth;
    out.storey_depth = world.storey_depth;
    out.plots = world.plots.clone();
    out.meta = world.meta.clone();
    out.junctions = world.junctions.clone();
    out
}

/// A world with nothing in it (the fields `land_world` leaves out).
fn world_defaults() -> WorldStructure {
    let m = serde_json::json!({ "positions": [], "normals": [], "uvs": [], "indices": [] });
    serde_json::from_value(serde_json::json!({
        "version": 0, "lotVersion": 0, "mode": "living", "width": 0, "depth": 0, "objects": [], "sims": [], "households": [],
        "plots": [], "exits": [], "rooms": [], "walls": [], "openings": [], "meta": null, "meshes": { "walls": m, "wallsLow": m, "floors": m }
    }))
    .expect("an empty world")
}

/// The land as the job lays it out: the landscape without what it draws (the lawn's density and the woods' squares
/// change neither the ground nor its colours).
pub struct Land<'w> {
    pub layout: LandscapeLayout<'w>,
}

impl<'w> Land<'w> {
    pub fn new(world: &'w WorldStructure) -> Self {
        Land {
            layout: LandscapeLayout::new(world, Growth::default()),
        }
    }

    /// The grass field's land part (`land_grass`; its town mask is left to the client).
    pub fn grass(&self, world: &WorldStructure, margin: f64) -> GrassField {
        land_grass(world, &self.layout.painter(), margin)
    }

    /// The land surveyed as drawn (`bake_land`).
    pub fn bake(&self, world: &WorldStructure) -> HeightField {
        bake_land(&self.layout, world.width, ground_depth(world))
    }

    /// The terrain's heights (into `positions`) and colours.
    pub fn shade(&self, positions: &mut [f32]) -> Vec<f32> {
        let mut colors = vec![0f32; positions.len() / 3 * 4];
        self.layout.painter().shade_terrain(positions, &mut colors);
        colors
    }

    /// The land drawn from a height field from now on (None: from the world's own again).
    pub fn set_field(&mut self, field: Option<HeightField>) {
        self.layout.set_land(field);
    }
}

/// A grass field from its land part (the job's) and the town's mask made here, as `grass_field` makes it whole.
pub fn with_town_grass(mut land: GrassField, world: &WorldStructure) -> GrassField {
    land.patches = vec![0; land.pw * land.pd];
    town_grass(&mut land, world, None, None, None);
    land
}
