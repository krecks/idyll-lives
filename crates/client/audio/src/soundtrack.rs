//! Non-diegetic adaptive background soundtrack for the main menu and Build/Buy mode.
//!
//! Plays gently on `wire::WORLD` / `wire::DIRECT` (so it ducks automatically under resident voices without room
//! reverb or camera-distance attenuation), crossfades cleanly between moods, and yields to diegetic stereos/radios.

use crate::commands::{Mixer, Port, SOUNDTRACK as POOL};
use crate::lifecycle::Lifecycle;
use crate::made::{Maker, Want};
use crate::wire;
use client_base::settings::Settings;

/// Seconds to crossfade between moods or fade out into Live mode.
const FADE: f64 = 1.2;
/// Gentle background level relative to the world music volume.
const LEVEL: f64 = 0.14;

/// Which non-diegetic music mood the game is currently in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Silent,
    Menu,
    Build,
}

impl Mood {
    fn piece(self) -> Option<&'static str> {
        match self {
            Mood::Silent => None,
            Mood::Menu => Some("musicMenu"),
            Mood::Build => Some("musicBuild"),
        }
    }
}

#[derive(Default)]
pub struct Soundtrack {
    current: Option<(&'static str, u16)>,
    retiring: Vec<(u16, f64)>,
}

impl Soundtrack {
    /// Updates the non-diegetic soundtrack for the current `mood`, yielding when `diegetic_music` is active or
    /// world sound/music is turned off.
    pub fn update<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        running: bool,
        settings: &Settings,
        mood: Mood,
        diegetic_music: bool,
    ) {
        let t = mixer.now();
        self.retiring.retain(|&(v, at)| {
            if t >= at {
                mixer.stop(v);
                false
            } else {
                true
            }
        });
        if !running {
            return;
        }
        let music_gain = Lifecycle::music_gain(settings);
        let audible = settings.world_sound && settings.world_volume > 0.0 && music_gain > 0.0;
        let want = if audible { mood.piece() } else { None };

        if let Some((active, v)) = self.current
            && Some(active) != want
        {
            mixer.level(v, 0.0, FADE);
            self.retiring.push((v, t + FADE * 3.0));
            self.current = None;
        }

        if let Some(piece) = want {
            if self.current.is_none()
                && let Some(s) = mixer.sound(&Want::sound(piece))
                && let Some(v) =
                    mixer.play(&POOL, s, wire::WORLD, wire::DIRECT, true, 0.0, 0.0, 1.0)
            {
                mixer.set(v, wire::LEVEL, 0.0, 0.0);
                self.current = Some((piece, v));
            }
            if let Some((_, v)) = self.current {
                let target = if diegetic_music {
                    0.0
                } else {
                    LEVEL * music_gain
                };
                mixer.level(v, target, FADE);
            }
        }
    }

    /// Fades out any playing soundtrack voice.
    pub fn hush<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        if let Some((_, v)) = self.current {
            mixer.level(v, 0.0, FADE);
        }
    }

    pub fn playing(&self) -> Option<&'static str> {
        self.current.map(|(p, _)| p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lifecycle::Lifecycle;
    use crate::testing::{Rig, run};
    use crate::tests::scene::{ops, started};
    use client_base::settings::DEFAULT_SETTINGS;

    fn stage() -> (Rig, Soundtrack) {
        let mut m = started();
        let mut lc = Lifecycle::new(true);
        lc.drain();
        lc.state(crate::lifecycle::Ctx::Running);
        crate::lifecycle::apply(&mut lc, &mut m, &DEFAULT_SETTINGS);
        (m, Soundtrack::default())
    }

    fn pump_for(m: &mut Rig, st: &mut Soundtrack, mood: Mood, diegetic: bool, steps: usize) {
        for _ in 0..steps {
            st.update(m, true, &DEFAULT_SETTINGS, mood, diegetic);
            run(m, 37);
        }
    }

    #[test]
    fn menu_to_build_crossfades_and_silent_fades_out() {
        let (mut m, mut st) = stage();
        pump_for(&mut m, &mut st, Mood::Menu, false, 40);
        assert_eq!(st.playing(), Some("musicMenu"));
        let plays_menu = ops(&m, wire::PLAY).len();
        assert!(plays_menu >= 1);

        // Switching to Build retires Menu and starts Build.
        pump_for(&mut m, &mut st, Mood::Build, false, 40);
        assert_eq!(st.playing(), Some("musicBuild"));
        assert!(ops(&m, wire::PLAY).len() > plays_menu);

        // Switching to Silent fades out and drops current.
        pump_for(&mut m, &mut st, Mood::Silent, false, 5);
        assert_eq!(st.playing(), None);
    }

    #[test]
    fn diegetic_music_ducks_soundtrack_to_zero() {
        let (mut m, mut st) = stage();
        pump_for(&mut m, &mut st, Mood::Build, false, 40);
        assert_eq!(st.playing(), Some("musicBuild"));

        pump_for(&mut m, &mut st, Mood::Build, true, 1);
        let last_level = ops(&m, wire::SET)
            .into_iter()
            .rev()
            .find(|r| r[1] == wire::LEVEL)
            .expect("level set");
        assert_eq!(f32::from_bits(last_level[2]), 0.0);
    }
}
