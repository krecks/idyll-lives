//! The residents' voices (RUST-PLAN.md 5, `web/src/voice/index.ts`, `web/src/talk/`): `player` plays the clips
//! (AU-03), `director` decides who says what and when, `writer` asks the language model for a line, `context` puts
//! the moment in words for it.
//!
//! The director runs on the client's thread and owns no worker: the speech and the model are the ML worker's
//! (`client_ml::service`), reached through `Speech`; clips, mouths, subtitles and toasts go out through `Out`. Both
//! are traits so the director runs natively in the tests.

pub mod context;
pub mod director;
pub mod player;
#[cfg(test)]
mod tests;
pub mod writer;

use client_base::voices::VoiceParams;
use client_media::llm_chat::{ChatMessage, GenParams};
use client_media::visemes::VisemeTrack;

use crate::commands::Place;

/// One piece of a line, spoken: 24 kHz mono and its mouth shapes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clip {
    pub samples: Vec<f32>,
    pub visemes: VisemeTrack,
}

/// A reply asked of the language model.
#[derive(Clone, Debug)]
pub struct Ask {
    pub messages: Vec<ChatMessage>,
    pub params: GenParams,
    /// Its first words, written for the model, and the start of the last message (whose state is kept too).
    pub reply: String,
    pub lead: String,
    /// How long it may take from now, ms (then it stops with what is written).
    pub budget_ms: f64,
}

/// What a reply came to, as the writer reads it (`GenResult`'s text, `nonFinite`, `cutShort`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub non_finite: bool,
    /// Stopped by its token limit or its deadline, not at its end.
    pub cut: bool,
}

/// The speech and the language model (`voice/service.svelte.ts`, `llm/`, `ml/schedule.svelte.ts`): the ML worker's
/// services as the client holds them. Jobs are ids; what they gave comes out of `take_clips` and `take_replies`.
pub trait Speech {
    /// The voice engine is loaded and takes lines.
    fn voice_ready(&self) -> bool;
    /// It runs on the graphics card (Auto may step it down to the processor).
    fn voice_on_gpu(&self) -> bool;
    /// The clip for this text and voice was made before.
    fn has_clip(&self, text: &str, voice: &VoiceParams) -> bool;
    fn cached_clip(&mut self, text: &str, voice: &VoiceParams) -> Option<Clip>;
    /// Makes a clip (kept in the clip cache once made).
    fn speak(&mut self, text: &str, voice: &VoiceParams) -> u32;
    fn take_clips(&mut self) -> Vec<(u32, Option<Clip>)>;
    fn llm_ready(&self) -> bool;
    /// The model is loaded or loading.
    fn llm_on(&self) -> bool;
    fn generate(&mut self, ask: Ask) -> u32;
    fn abort(&mut self, job: u32);
    fn take_replies(&mut self) -> Vec<(u32, Option<Reply>)>;
    fn unload_llm(&mut self);
    /// Auto's step from the graphics card to the processor: false if that cannot start either.
    fn step_down(&mut self) -> bool;
    /// Voices held off for the game's session, and let go again.
    fn pause(&mut self);
    fn resume(&mut self);
    /// Share of the last few seconds the speech and model workers were busy (`busy` of both).
    fn busy(&self) -> f64;
    /// The game holds inference off now (a scene being built, a focus switch), or did at `since` or later.
    fn held(&self) -> bool;
    fn held_since(&self, since: f64) -> bool;
    /// The device test runs (it measures the voices and the model itself).
    fn testing(&self) -> bool;
}

/// Where the director's lines go: the voices' bus, the residents' mouths, the speech bubbles, the toasts.
pub trait Out {
    /// Plays a clip at `place`: its handle, None when no sound can play.
    fn play(&mut self, samples: Vec<f32>, place: Place) -> Option<u32>;
    fn set_place(&mut self, clip: u32, place: Place);
    /// When the clip's first sample is heard, on the frames' clock (s), once it started.
    fn started(&self, clip: u32) -> Option<f64>;
    fn stop(&mut self, clip: u32);
    /// The clips that ended since last asked.
    fn take_ended(&mut self) -> Vec<u32>;
    /// Where resident row `row`'s voice comes from (the pan on screen, their room, a wall between), standing at
    /// tile point (`x`, `z`).
    fn place_for(&self, row: usize, x: f64, z: f64) -> Place;
    /// Lip sync on resident row `row` from `start` (s, the frames' clock); None stops it.
    fn set_speech(&mut self, row: usize, track: Option<&VisemeTrack>, start: f64);
    /// The speech bubble shows `text` over resident `id` for `ms`.
    fn subtitle(&mut self, id: f64, text: &str, ms: f64);
    fn toast(&mut self, text: &str, ms: f64);
}
