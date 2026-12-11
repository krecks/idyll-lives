//! The wgpu renderer: buffers, culling, passes, WGSL. WebGPU only in the
//! browser; natively too, for tests and offline bakes.

pub mod assets;
pub mod budget;
pub mod contents;
pub mod device;
pub mod frame;
pub mod gpu;
pub mod grass;
pub mod ground;
pub mod haze;
pub mod interact;
pub mod lamp_shadow;
pub mod lamps;
pub mod lawn;
pub mod lot;
pub mod mirrors;
pub mod movers;
pub mod overview;
pub mod pipelines;
pub mod plants;
pub mod policy;
pub mod post;
pub mod preview;
pub mod residents;
pub mod rooms;
pub mod signal_draw;
pub mod sky;
pub mod stats;
pub mod street;
pub mod sun_shadow;
pub mod timing;
pub mod town_view;
pub mod units;
pub mod water;
pub mod world;

/// Whether (x, z) stands inside `r` (x0, z0, x1, z1, game space, edges out): the ground dug away over a basement in
/// view, which the plants, cars and rides on it go with.
pub(crate) fn in_rect(r: [f64; 4], x: f64, z: f64) -> bool {
    x > r[0] && x < r[2] && z > r[1] && z < r[3]
}
