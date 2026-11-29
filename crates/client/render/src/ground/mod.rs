//! The ground (RUST-PLAN.md R-13): a big world's terrain tiles with their three levels and skirts (`tiles`), the lots'
//! pads and the pad mask, the land editing paths (a brush's stamp touches only its tiles), and the town view's ground
//! map and the farmland's map drawn on the GPU by a path renderer (`paths`, `maps`), all drawn through the lot's core
//! with `wgsl/ground.wgsl`.

pub mod pads;
pub mod tiles;

#[cfg(test)]
mod tests;
