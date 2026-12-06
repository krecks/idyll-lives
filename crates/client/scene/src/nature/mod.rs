//! Nature (S-07): a port of web/src/render/shared/nature.ts, grass.ts, renderData.ts and render/landFixture.ts.
//!
//! The engine-neutral half of the landscape round the town: the land's shape, the terrain's colours, where the woods
//! and the lawn's flowers grow (`layout`), the lawn hidden indoors (`lawn_mask`), the garden dressing and the wind
//! (`decor`), the lawn's grass as the GPU reads it (`grass`), the landscape's data as the job worker builds it
//! (`render_data`), and the land's debug fixture (`fixture`). Nothing here draws.
//!
//! The TS's async `pace` callbacks are gone (the job worker runs these to the end); its module caches (`bareTiles`'s
//! last answer, `townGrass`'s world per field, `patchwork`'s per land version) are kept by their callers (`BareTiles`,
//! `GrassField::made_for`, `Painter`).

// The port keeps the TS's shapes: its nested ifs, its long argument lists and its tuples of state.
#![allow(
    clippy::collapsible_if,
    clippy::type_complexity,
    clippy::collapsible_else_if
)]

pub mod decor;
pub mod fixture;
pub mod grass;
pub mod lawn_mask;
pub mod layout;
pub mod render_data;

pub use crate::roads::street_ground::lots_filled;
pub use decor::*;
pub use lawn_mask::*;
pub use layout::*;

use client_base::protocol_world::WorldStructure;

/// `groundDepth(world)`: the rows of the town itself (its ground storey).
pub(crate) fn ground_depth(world: &WorldStructure) -> f64 {
    world.storey_depth.unwrap_or(world.depth)
}

/// A placement's matrix: 16 floats (`Float32Array`), the layout of `math.rs`.
pub type Matrix = [f32; 16];

#[cfg(test)]
mod tests;
