//! Road meshes: a port of the road files of web/src/render/shared (S-05).
//!
//! `road_meshes` (roads.ts) draws the roads, sidewalks, kerbs and junctions; `markings` the paint on them; `motorway` the
//! carriageways' pairs, barriers, decks and signs; `paving` and `town_paving` the garden paths, drives and the town's
//! paved ground; `street_ground` the paved ground near; `country_roads` the roads out of town; `land_surface` the heights
//! on a land the town follows; `pads` the lots' slabs; `overview_keys` what the menus' town is built from.

// The port keeps the TS's nested ifs and its caches' shapes.
#![allow(
    clippy::collapsible_if,
    clippy::type_complexity,
    clippy::large_enum_variant
)]

pub mod country_roads;
pub mod land_surface;
pub mod markings;
pub mod motorway;
pub mod overview_keys;
pub mod pads;
pub mod paving;
pub mod road_meshes;
pub mod street_ground;
pub mod town_paving;

/// The generator's road helpers the renderer's ground map paints with (client-render has no dependency of its own on
/// the generator: R-13).
pub use client_worldgen::junctions::{carriageway, has_sidewalks, plan_junctions};
pub use client_worldgen::roads_basics::lengths;
pub use client_worldgen::roads_index::{bridge_spans, raised_spans, stretch_of};

#[cfg(test)]
mod tests;
