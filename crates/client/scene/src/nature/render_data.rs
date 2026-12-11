//! The landscape's data as a job worker builds it.
//!
//! The grass field's land part (`land_grass`, a texel a metre over the land: seconds of work round a big world), the
//! terrain's heights and colours (`Painter::shade_terrain`) and the land surveyed as a height field (`bake_land`). The
//! job lays the land out again from the same world (`land_world`: deterministic, the same numbers as the client's) and
//! sends back arrays; the client only builds buffers and textures from them, and makes the town's mask itself
//! (`with_town_grass`). The worker plumbing is the job worker's; the town's road mesh is
//! `roads::road_meshes::town_road_mesh`.

use super::grass::{GrassField, land_grass, town_grass};
use super::{Growth, LandscapeLayout, ground_depth};
use crate::land_bake::bake_land;
use client_base::protocol_town::PlotInfo;
use client_base::protocol_world::WorldStructure;
use client_worldgen::land::Land as HeightField;

/// What of a world the land is laid out from: its size, its lots, its meta (seed, landscape, roads, zones) and its
/// junctions. The town's own contents (rooms, walls, furniture: millions of tiles in a big world) stay with the client:
/// the town's lawn mask is made there (`with_town_grass`). Neither the versions nor what a lot's house is (its walls'
/// box, front door, roof, storeys): the land reads none of them (a lot's way in is found from its rectangle and the
/// roads, `surface_plots`), and the client keeps the land made from this JSON (`land_parts`), so a wall or door
/// built leaves it the same land.
pub fn land_world(world: &WorldStructure) -> WorldStructure {
    let mut out = world_defaults();
    out.mode = world.mode;
    out.width = world.width;
    out.depth = world.depth;
    out.storey_depth = world.storey_depth;
    out.plots = (world.plots.iter())
        .map(|p| PlotInfo {
            entry: None,
            house: None,
            roof: None,
            storeys: None,
            ..p.clone()
        })
        .collect();
    out.meta = world.meta.clone();
    out.junctions = world.junctions.clone();
    out
}

/// A world with nothing in it (the fields `land_world` leaves out; a house shot's lot fills in its own).
pub(crate) fn world_defaults() -> WorldStructure {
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
}

/// A grass field from its land part (the job's) and the town's mask made here, as `grass_field` makes it whole.
pub fn with_town_grass(mut land: GrassField, world: &WorldStructure) -> GrassField {
    land.patches = vec![0; land.pw * land.pd];
    town_grass(&mut land, world, None, None, None);
    land
}

/// The `land-grass` job (`job_main`'s `run`): `input` is `land_world`'s JSON; the answer is the grass field's
/// land part (`land_grass` with the layout's own margin, `ring`) as `grass_bytes` writes it.
pub fn grass_job(input: &[u8]) -> Result<Vec<u8>, String> {
    let world: WorldStructure = serde_json::from_slice(input).map_err(|e| e.to_string())?;
    let land = Land::new(&world);
    Ok(grass_bytes(&land.grass(&world, land.layout.ring)))
}

/// A grass field's land part on the wire: x0, z0, margin (f64), w, d, pw, pd (u32), whether it has `uneven` (u8), then
/// the colour bytes, the patches' ground (f32), `uneven`. (Its town mask, shade and lawn map are made on the client.)
pub fn grass_bytes(f: &GrassField) -> Vec<u8> {
    let mut out = Vec::with_capacity(45 + f.colour.len() + f.ground.len() * 4 + f.pw * f.pd);
    for v in [f.x0, f.z0, f.margin] {
        out.extend(v.to_le_bytes());
    }
    for v in [f.w, f.d, f.pw, f.pd] {
        out.extend((v as u32).to_le_bytes());
    }
    out.push(u8::from(f.uneven.is_some()));
    out.extend(&f.colour);
    for v in &f.ground {
        out.extend(v.to_le_bytes());
    }
    out.extend(f.uneven.iter().flatten());
    out
}

/// `grass_bytes` read back (None: not one).
pub fn grass_of_bytes(b: &[u8]) -> Option<GrassField> {
    let f64_at = |k: usize| {
        Some(f64::from_le_bytes(
            b.get(k * 8..k * 8 + 8)?.try_into().ok()?,
        ))
    };
    let u32_at = |k: usize| {
        Some(u32::from_le_bytes(b.get(24 + k * 4..28 + k * 4)?.try_into().ok()?) as usize)
    };
    let (w, d, pw, pd) = (u32_at(0)?, u32_at(1)?, u32_at(2)?, u32_at(3)?);
    let has_uneven = *b.get(40)? != 0;
    let (c0, g0) = (41, 41 + w * d * 4);
    let u0 = g0 + pw * pd * 12;
    let end = u0 + if has_uneven { pw * pd } else { 0 };
    if b.len() != end {
        return None;
    }
    Some(GrassField {
        x0: f64_at(0)?,
        z0: f64_at(1)?,
        margin: f64_at(2)?,
        w,
        d,
        colour: b[c0..g0].to_vec(),
        town_w: 0,
        town_d: 0,
        town: Vec::new(),
        shade: Vec::new(),
        lawn: Vec::new(),
        pw,
        pd,
        patches: vec![0; pw * pd],
        ground: b[g0..u0]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect(),
        uneven: has_uneven.then(|| b[u0..end].to_vec()),
        made_for: None,
    })
}
