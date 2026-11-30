//! Little interface sounds (`ui/sfx.ts`): picking things up, putting them down, money changing hands, walls going
//! up; and in Live a pie menu opening and an item chosen, the clock's speed, money in and out and the household's
//! milestones. Quiet by design, and off with the "Sound effects" setting (at the "Effects volume" when on).
//! `crates/sound/src/blips.rs` makes them.

use crate::commands::{BLIPS as POOL, Mixer, Port};
use crate::made::{Maker, Want};
use crate::wire;
use client_base::settings::Settings;
use std::collections::HashMap;

/// The same sound again within this many ms is skipped (a burst of hover moves, a held key).
const DEBOUNCE_MS: f64 = 45.0;
/// Seconds ahead of now a blip is started.
const AHEAD: f64 = 0.005;

/// Sounds that would nag if they came often: skipped (never queued) within this many ms of the last.
fn gap(name: &str) -> f64 {
    match name {
        "moneyIn" | "moneyOut" => 1500.0,
        "notify" | "notifyLow" => 4000.0,
        _ => DEBOUNCE_MS,
    }
}

/// Sounds that share another's clock for the gap: money in and out, the two chimes.
fn clock(name: &str) -> &str {
    match name {
        "moneyOut" => "moneyIn",
        "notifyLow" => "notify",
        n => n,
    }
}

#[derive(Default)]
pub struct Sfx {
    last: HashMap<String, f64>,
    /// Blips started so far.
    pub played: u32,
}

impl Sfx {
    /// Plays `name` (one of `audio_kinds::BLIPS`) at `now` (ms): false if skipped (off, too soon, nothing runs, not
    /// made yet: it is asked for, so the next one sounds).
    pub fn play<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        running: bool,
        settings: &Settings,
        name: &str,
        now: f64,
    ) -> bool {
        if !settings.sound {
            return false;
        }
        let key = clock(name);
        let at = self.last.get(key).copied().unwrap_or(f64::NEG_INFINITY);
        if now - at < gap(name) {
            return false;
        }
        self.last.insert(key.to_string(), now);
        if !running {
            return false;
        }
        let Some(s) = mixer.sound(&Want::blip(name)) else {
            return false;
        };
        let Some(v) = mixer.play(
            &POOL,
            s,
            wire::EFFECTS,
            wire::DIRECT,
            false,
            AHEAD,
            0.0,
            1.0,
        ) else {
            return false;
        };
        let _ = v;
        self.played += 1;
        true
    }
}
