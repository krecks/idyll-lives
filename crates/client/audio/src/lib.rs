//! The sound directors: what plays when, as commands to the mixer in the audio worklet (RUST-PLAN.md 5; AU-03).
//!
//! `commands` is the producer's end of the mixer (voices, buffers, uploads, the mix); `made` makes and carries the
//! sounds; the directors read the game through `feed` and play through the mixer: `world` (things in use,
//! ambience, events, the birds in `birds`), `footsteps` (on what `ground` says), `outside` (cars, town, wind),
//! `sfx` (the interface's blips) and `voices` (the residents' clips); `lifecycle` is the context's rules (unlock,
//! hide, blur, resume). All of it runs natively: the browser gives it a ring and a stage.

#[allow(dead_code)]
#[path = "../../audio-engine/src/wire.rs"]
pub mod wire;

pub mod birds;
pub mod commands;
pub mod feed;
pub mod footsteps;
pub mod ground;
pub mod hooks;
pub mod lifecycle;
pub mod made;
pub mod outside;
pub mod sfx;
pub mod voices;
pub mod world;

#[cfg(test)]
mod testing;
#[cfg(test)]
mod tests;

/// A small seeded generator for the directors' own chances (the TS used `Math.random`; a seed makes a run repeat).
#[derive(Clone, Debug)]
pub struct Rand(u32);

impl Rand {
    pub fn new(seed: u32) -> Rand {
        Rand(if seed == 0 { 1 } else { seed })
    }

    /// 0 up to (not including) 1.
    pub fn float(&mut self) -> f64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        f64::from(self.0) / 4_294_967_296.0
    }
}
