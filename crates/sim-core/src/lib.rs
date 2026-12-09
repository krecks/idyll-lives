//! Platform-independent simulation core.
//!
//! Rules for this crate:
//! - No rendering, browser, or asset-file knowledge. Visual data (models, icons,
//!   colours) is passed through as opaque strings at most.
//! - Deterministic in a headless run (no view): the same content, lot and seed always produce
//!   the same run. With a view, LOD and the search budget make the run depend on the camera
//!   (`World::view` is not saved).
//! - No allocation in the steady-state tick path where avoidable.

pub mod ai;
pub mod blueprint;
pub mod carry;
pub mod cars;
pub mod clock;
pub mod command;
pub mod content;
pub mod conversation;
pub mod cooking;
pub mod curtains;
pub mod error;
pub mod garages;
pub mod home;
pub mod hosting;
mod index;
pub mod items;
pub mod land;
pub mod life;
pub mod lifecycle;
pub mod lights;
pub mod lod;
pub mod lot;
pub mod machines;
pub mod mesh;
pub mod partners;
pub mod path;
pub mod phone;
pub mod planner;
pub mod porches;
pub mod post;
pub mod privacy;
pub mod profile;
pub(crate) mod ride;
pub mod rng;
pub mod rooms;
pub mod save;
pub mod setup;
pub mod snapshot;
pub mod social;
pub mod staff;
pub mod storeys;
pub mod surface;
pub(crate) mod sweep;
pub mod taxi;
pub mod traffic;
pub mod travel;
pub mod view;
pub mod world;

pub use command::Command;
pub use content::Content;
pub use content_pack as pack;
pub use error::Error;
pub use pack::merge_content;
pub use world::World;

// Three units of time, kept apart:
// - real time, `TICKS_PER_SECOND`: what is seen to move at its own pace whatever the clock does,
//   such as walking, doors and getting in and out of a car;
// - drive time, `DRIVE_TICKS_PER_SECOND`: the traffic's own clock, `DRIVE_SCALE` times as fast as
//   real time: vehicles' speeds (cars, the taxi, bikes and e-scooters), a car's route position,
//   its look-aheads, claims and jams, and the traffic lights, all in step with each other;
// - game time, `TICKS_PER_MINUTE`: the clock, needs, schedules and every duration a resident lives
//   through.
// `secs`, `drive_secs` and `mins` turn them into ticks; never count ticks with a bare number.

pub use sim_types::{TICKS_PER_MINUTE, TICKS_PER_SECOND};
pub const MINUTES_PER_TICK: f32 = 1.0 / TICKS_PER_MINUTE as f32;
/// Game minutes that pass in a real second at normal speed.
pub const GAME_MINUTES_PER_SECOND: f32 = TICKS_PER_SECOND as f32 / TICKS_PER_MINUTE as f32;

/// Ticks in `seconds` of real time (at normal speed), rounded, at least 0.
pub const fn secs(seconds: f32) -> u64 {
    let t = seconds * TICKS_PER_SECOND as f32;
    if t <= 0.0 { 0 } else { (t + 0.5) as u64 }
}

pub use sim_types::DRIVE_SCALE;
/// Ticks in a second of drive time (`DRIVE_SCALE`): a car's route is timed in these, each tick of
/// it a tick of the clock.
pub const DRIVE_TICKS_PER_SECOND: f32 = TICKS_PER_SECOND as f32 / DRIVE_SCALE;

/// Ticks in `seconds` of drive time (`DRIVE_SCALE`), rounded, at least 0.
pub const fn drive_secs(seconds: f32) -> u64 {
    secs(seconds / DRIVE_SCALE)
}

/// Ticks (not rounded: a place along a car's route, a look along it) in `seconds` of drive time.
pub const fn drive_ticks(seconds: f32) -> f32 {
    seconds * DRIVE_TICKS_PER_SECOND
}

/// Ticks in `minutes` of game time, rounded, at least 0.
pub const fn mins(minutes: f32) -> u64 {
    let t = minutes * TICKS_PER_MINUTE as f32;
    if t <= 0.0 { 0 } else { (t + 0.5) as u64 }
}

// A quarter of a second is a whole number of ticks (the lights).
const _: () = assert!(TICKS_PER_SECOND.is_multiple_of(4));
