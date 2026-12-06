//! The built surface the renderer draws a world on (engine-neutral): a port of web/src/render/shared/landSurface.ts (S-05).
//!
//! A world whose land its town follows (`meta.land` seeded `follow`) has its roads, lots and the land round them worked out
//! (`built_surface_of`); any other world has none, and everything on it stands at 0 as it always has. `Levels` answers the
//! heights the street's meshes take, by road (found in `meta.roads` by identity: the same slice) and by junction.
//!
//! The TS makes one surface per land file in a `WeakMap` (`surfaceOf`) and lets the landscape hand its own over
//! (`shareSurface`); here the caller keeps the surface it made, so neither is ported.

use super::road_meshes::RoadLevels;
use client_base::protocol_town::RoadPlan;
use client_base::protocol_world::{JunctionInfo, WorldStructure};
use client_base::{js, pmath};
use client_worldgen::built_surface::{
    BuiltSurface, SurfaceJunction, SurfaceWorld, built_surface_of,
};
use client_worldgen::land::{Land, decode_land};
use serde_json::json;
use std::cell::OnceCell;

/// Whether a world's land is one its town follows (it has a surface).
pub fn follows(world: Option<&WorldStructure>) -> bool {
    world
        .and_then(|w| w.meta.as_ref())
        .and_then(|m| m.land.as_ref())
        .is_some_and(|l| l.seeded == "follow")
}

/// The junctions' identity for a cache (a world message may bring the same ones as a new array).
pub fn junction_key(junctions: Option<&[JunctionInfo]>) -> String {
    match junctions {
        Some(js) if !js.is_empty() => js::stringify(&json!(
            js.iter()
                .map(|j| json!([
                    j.x,
                    j.z,
                    j.arms
                        .iter()
                        .map(|a| json!([a.road, a.walk_to]))
                        .collect::<Vec<_>>()
                ]))
                .collect::<Vec<_>>()
        )),
        _ => String::new(),
    }
}

/// The surface of `world`'s built land, made on `land` if given (a land the brushes change in place), else on the world's
/// own (None: not a land its town follows).
pub fn surface_of(world: &WorldStructure, land: Option<Land>) -> Option<BuiltSurface<'_>> {
    let sw = SurfaceWorld::of(world);
    if let Some(land) = land {
        return (land.seeded == "follow").then(|| built_surface_of(&sw, land));
    }
    let file = world.meta.as_ref()?.land.as_ref()?;
    (file.seeded == "follow").then(|| built_surface_of(&sw, decode_land(file)))
}

/// A junction the surface solved is the one drawn within this (m).
const JUNCTION_MATCH: f64 = 6.0;

/// The heights the street's meshes take on a surface: a road's at `s` m along it (any list of the world's road objects: they
/// are found in `meta.roads` by identity), a junction's, and the surface anywhere (`at`).
pub struct Levels<'a> {
    pub surface: BuiltSurface<'a>,
    roads: &'a [RoadPlan],
    junction_list: OnceCell<Vec<SurfaceJunction>>,
}

impl<'a> Levels<'a> {
    pub fn new(surface: BuiltSurface<'a>, roads: &'a [RoadPlan]) -> Self {
        Levels {
            surface,
            roads,
            junction_list: OnceCell::new(),
        }
    }

    fn index(&self, road: &RoadPlan) -> Option<usize> {
        self.roads.iter().position(|r| std::ptr::eq(r, road))
    }

    /// The surface (m) at (`x`, `z`): a lot's pad, a road's height, else the graded land.
    pub fn at(&self, x: f64, z: f64) -> f64 {
        self.surface.at(x, z)
    }

    /// The ground (m) at (`x`, `z`) with every deck taken away: what a pier or an abutment stands on.
    pub fn ground_under(&self, x: f64, z: f64) -> f64 {
        self.surface.ground_under(x, z)
    }

    /// Whether `road` is on a deck (over water, or an overpass) `s` m along it; a road not among the world's: no.
    pub fn on_deck(&self, road: &RoadPlan, s: f64) -> bool {
        self.index(road).is_some_and(|i| self.surface.on_deck(i, s))
    }
}

impl RoadLevels for Levels<'_> {
    /// Road `road`'s surface (m) `s` m along it; a road not among the world's: the surface under its first point.
    fn road(&self, road: &RoadPlan, s: f64) -> f64 {
        match self.index(road) {
            Some(i) => self.surface.road_y(i, s),
            None => road
                .points
                .first()
                .map_or(0.0, |p| self.surface.at(p[0], p[1])),
        }
    }

    /// A junction's one height (m): the surface's junction there, else the road under its middle.
    fn junction(&self, x: f64, z: f64) -> f64 {
        let mut best: Option<(f64, f64)> = None;
        for h in self
            .junction_list
            .get_or_init(|| self.surface.junction_heights())
        {
            let d = pmath::hypot(h.x - x, h.z - z);
            if d <= JUNCTION_MATCH && best.is_none_or(|(_, bd)| d < bd) {
                best = Some((h.y, d));
            }
        }
        match best {
            Some((y, _)) => y,
            None => self.surface.at(x, z),
        }
    }
}

/// The levels of `world`'s surface over its roads (None: none, the world stands at 0).
pub fn levels_of<'a>(world: &'a WorldStructure, roads: &'a [RoadPlan]) -> Option<Levels<'a>> {
    surface_of(world, None).map(|s| Levels::new(s, roads))
}
