//! The wgpu renderer: buffers, culling, passes, WGSL (RUST-PLAN.md 1.4, sections 2 and 3). WebGPU only in the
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
