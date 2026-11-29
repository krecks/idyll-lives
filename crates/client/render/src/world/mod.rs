//! The world build pipeline (RUST-PLAN.md R-19; `render-plan/inventory/interface.md` 6, 9, 10, 11, 13): what
//! `PlayCanvasRenderer.ts` decided round `setWorld`, as CPU rules with no GPU and no engine, each tested by driving
//! it. Clocks are passed in (ms), never read.
//!
//! - `ladder`: what a new world costs: patched in place (a door opened, a crop grew), its residents built again, or
//!   built; the builds one after the other, only the newest waiting, a roaming build given up for a newer lot.
//! - `jobs`: the slices of thread time a build takes before it gives the frames a turn (4, 8, 32 or 40 ms), the
//!   turn itself, and the loading screen's steps.
//! - `datum`: the viewed lot's pad as the height everything handed out is relative to.
//! - `watch`: the plot under the roaming camera, the rectangle the simulation keeps in full detail, and the sun
//!   map's square following the camera off the lot.
//! - `lighting`: how often the hour's light is worked out again.
//!
//! The owner (the session, G-10; until then the app's lot view) holds the world, asks `ladder::Builds` what to do
//! with each one the simulation sends, and runs the builds it starts.

pub mod datum;
pub mod jobs;
pub mod ladder;
pub mod lighting;
pub mod watch;
