//! The audio context's rules (`mixer.ts`, RUST-PLAN.md 5 "Audio lifecycle"): it starts with the player's first click
//! or key press (at once when the page has had one already, a reload's), stops while the tab is hidden after the
//! voices have ended their clips, starts again with the next gesture when the browser stopped it (Safari's
//! `interrupted`), the master volume fades out in 150 ms while another window has focus (with "Mute in
//! background"), and while it is not running nothing is written, so nothing is left queued to play all at once on
//! return. The shell owns the `AudioContext` (the main thread's) and does what `drain` says; it tells this what
//! happened.

use crate::commands::{Mixer, Port};
use crate::made::Maker;
use crate::wire;
use client_base::settings::{DEFAULT_SETTINGS, Settings};

/// Seconds the master volume takes to fade out or back in as the window loses or gets focus.
pub const FOCUS_FADE: f64 = 0.15;
/// The interface's bus level (`catalog.ts` `EFFECTS_LEVEL`).
pub use client_media::audio_catalog::EFFECTS_LEVEL;

/// What the context is doing (`AudioContext.state`; `None`: not made yet).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ctx {
    None,
    Suspended,
    Running,
    Interrupted,
    Closed,
}

impl Ctx {
    pub fn of(state: &str) -> Ctx {
        match state {
            "running" => Ctx::Running,
            "suspended" => Ctx::Suspended,
            "interrupted" => Ctx::Interrupted,
            "closed" => Ctx::Closed,
            _ => Ctx::None,
        }
    }
}

/// What the shell does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Make the context (inside the gesture's handler).
    Start,
    /// `resume()`, inside the handler.
    Resume,
    /// Voices end their clips (the tab goes hidden): `Lifecycle::before_hide` has been run; then `Suspend` follows.
    Hide,
    Suspend,
}

pub struct Lifecycle {
    ctx: Ctx,
    hidden: bool,
    away: bool,
    started: bool,
    actions: Vec<Action>,
    /// The master volume last asked for.
    master: f64,
    levels: [f64; 3],
}

/// `v` held within 0..1 (1 if it isn't a number).
fn clamp01(v: f64) -> f64 {
    if v.is_finite() {
        v.clamp(0.0, 1.0)
    } else {
        1.0
    }
}

impl Lifecycle {
    /// `active`: the page has had a gesture already (`navigator.userActivation.hasBeenActive`): it starts at once.
    pub fn new(active: bool) -> Lifecycle {
        let mut l = Lifecycle {
            ctx: Ctx::None,
            hidden: false,
            away: false,
            started: false,
            actions: Vec::new(),
            master: -1.0,
            levels: [-1.0; 3],
        };
        if active {
            l.start();
        }
        l
    }

    fn start(&mut self) {
        if !self.started {
            self.started = true;
            self.actions.push(Action::Start);
        }
    }

    /// A click or key press: sound may start (or start again).
    pub fn gesture(&mut self) {
        self.away = false;
        if self.ctx == Ctx::None {
            self.start();
        } else if self.ctx != Ctx::Running && self.ctx != Ctx::Closed && !self.hidden {
            self.actions.push(Action::Resume);
        }
    }

    /// The tab hidden or shown.
    pub fn visibility(&mut self, hidden: bool) {
        self.hidden = hidden;
        if self.ctx == Ctx::None || self.ctx == Ctx::Closed {
            return;
        }
        if hidden {
            self.actions.push(Action::Hide);
            self.actions.push(Action::Suspend);
        } else {
            self.actions.push(Action::Resume);
        }
    }

    /// Another window has focus (`blur`), or this one again.
    pub fn focus(&mut self, blur: bool) {
        self.away = blur;
    }

    /// The context made (`Suspended`, or `Running` when it started at once) or its state changed.
    pub fn state(&mut self, ctx: Ctx) {
        self.ctx = ctx;
        // (Made in a gesture's handler it runs at once; one made on the page's own load waits to be resumed.)
        if ctx == Ctx::Suspended && !self.hidden && self.started {
            self.actions.push(Action::Resume);
        }
    }

    /// What the shell is to do now.
    pub fn drain(&mut self) -> Vec<Action> {
        std::mem::take(&mut self.actions)
    }

    /// Whether sound can play now: the context runs and the tab is shown (`audioContext()`).
    pub fn running(&self) -> bool {
        self.ctx == Ctx::Running && !self.hidden
    }

    pub fn ctx(&self) -> Ctx {
        self.ctx
    }

    pub fn away(&self) -> bool {
        self.away
    }

    /// The master volume: the setting, or nothing while another window has focus (with "Mute in background").
    pub fn master_level(&self, s: &Settings) -> f64 {
        clamp01(if self.away && s.mute_in_background {
            0.0
        } else {
            s.master_volume
        })
    }

    /// The buses' levels (effects, voices, world) by the settings (`mixer.ts` `level`).
    pub fn bus_levels(s: &Settings) -> [f64; 3] {
        [
            EFFECTS_LEVEL * clamp01(s.effects_volume),
            s.voice_volume,
            if s.world_sound { s.world_volume } else { 0.0 },
        ]
    }

    /// The music's share of its catalogue level: 1 at the default setting, 0 off, 1.67 (+4.4 dB) at full.
    pub fn music_gain(s: &Settings) -> f64 {
        let v = s.music_volume;
        if v.is_finite() {
            clamp01(v) / DEFAULT_SETTINGS.music_volume
        } else {
            1.0
        }
    }

    /// Writes the volumes the settings ask for, only what changed: the buses at once, the master as a 150 ms fade.
    pub fn apply<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, s: &Settings) {
        let levels = Self::bus_levels(s);
        for (bus, level) in levels.iter().enumerate() {
            if self.levels[bus] != *level {
                self.levels[bus] = *level;
                mixer.mix(wire::BUS_GAIN + bus as u32, *level, 0.0);
            }
        }
        let target = self.master_level(s);
        if target != self.master {
            self.master = target;
            mixer.mix(wire::MASTER, target, FOCUS_FADE / 3.0);
        }
    }

    /// The master volume as last written (-1: none yet).
    pub fn master(&self) -> f64 {
        self.master
    }

    /// The bus levels as last written (`__bench.mix()`).
    pub fn written(&self) -> [f64; 3] {
        self.levels
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sound_starts_with_the_first_gesture_and_once() {
        let mut l = Lifecycle::new(false);
        assert!(l.drain().is_empty());
        assert!(!l.running());
        l.gesture();
        l.gesture();
        assert_eq!(l.drain(), vec![Action::Start]);
        l.state(Ctx::Running);
        assert!(l.running());
    }

    #[test]
    fn a_page_that_has_had_a_gesture_starts_at_once() {
        let mut l = Lifecycle::new(true);
        assert_eq!(l.drain(), vec![Action::Start]);
        l.state(Ctx::Suspended);
        assert_eq!(l.drain(), vec![Action::Resume]);
    }

    #[test]
    fn a_hidden_tab_ends_clips_then_stops_and_a_shown_one_resumes() {
        let mut l = Lifecycle::new(true);
        l.drain();
        l.state(Ctx::Running);
        l.visibility(true);
        assert_eq!(l.drain(), vec![Action::Hide, Action::Suspend]);
        assert!(!l.running());
        l.state(Ctx::Suspended);
        assert!(l.drain().is_empty(), "no resume while hidden");
        l.visibility(false);
        assert_eq!(l.drain(), vec![Action::Resume]);
    }

    #[test]
    fn safaris_interrupted_context_starts_again_with_the_next_gesture() {
        let mut l = Lifecycle::new(true);
        l.drain();
        l.state(Ctx::Interrupted);
        assert!(!l.running());
        l.gesture();
        assert_eq!(l.drain(), vec![Action::Resume]);
        // A running context is left alone; a closed one too.
        l.state(Ctx::Running);
        l.gesture();
        l.state(Ctx::Closed);
        l.gesture();
        assert!(l.drain().is_empty());
    }

    #[test]
    fn the_master_fades_out_while_another_window_has_focus_with_mute_in_background() {
        let mut l = Lifecycle::new(false);
        let mut s = DEFAULT_SETTINGS;
        s.master_volume = 0.7;
        assert_eq!(l.master_level(&s), 0.7);
        l.focus(true);
        assert_eq!(l.master_level(&s), 0.0);
        s.mute_in_background = false;
        assert_eq!(l.master_level(&s), 0.7);
        s.mute_in_background = true;
        l.gesture();
        assert!(!l.away(), "a click is focus");
        assert_eq!(l.master_level(&s), 0.7);
        s.master_volume = f64::NAN;
        assert_eq!(l.master_level(&s), 1.0);
    }

    #[test]
    fn levels_follow_the_settings() {
        let mut s = DEFAULT_SETTINGS;
        s.world_sound = false;
        s.effects_volume = 0.5;
        let [e, v, w] = Lifecycle::bus_levels(&s);
        assert_eq!((e, w), (0.25, 0.0));
        assert_eq!(v, s.voice_volume);
        s.music_volume = 0.6;
        assert!((Lifecycle::music_gain(&s) - 1.0).abs() < 1e-12);
        s.music_volume = 1.0;
        assert!((Lifecycle::music_gain(&s) - 1.0 / 0.6).abs() < 1e-12);
        s.music_volume = 0.0;
        assert_eq!(Lifecycle::music_gain(&s), 0.0);
    }
}
