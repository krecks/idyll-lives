//! Sound, voice and language-model rules ported from web/src/audio, voice, llm and talk. No browser code.
//!
//! Each module is a 1:1 port of the TypeScript it names (`render-plan/wave0.md` has the rules and the list).

pub mod acoustics;
pub mod audio_catalog;
pub mod audio_events;
pub mod audio_kinds;
pub mod busy_share;
pub mod footstep_rules;
pub mod llm_chat;
pub mod llm_sample;
pub mod loudness;
pub mod offline;
pub mod outside_rules;
pub mod supertonic_noise;
pub mod talk_clean;
pub mod talk_prompt;
pub mod visemes;
pub mod voice_lines;
pub mod world_sound_of;
