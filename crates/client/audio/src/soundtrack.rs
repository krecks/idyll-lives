//! Non-diegetic adaptive background soundtrack for the main menu, neighbourhood/new-game setup, Build › Furnish,
//! and Build › Construct/Land.
//!
//! Plays on `wire::MUSIC` / `wire::DIRECT` (so it obeys Master and Music volume independently of World sound,
//! ducks automatically under resident voices without room reverb or camera-distance attenuation), streams each
//! ~3-minute composition gaplessly in 8-bar sections (~16–22 s each) to stay well within the audio worklet's
//! fixed staging and arena memory, debounces rapid Furnish ↔ Construct tab flips, rotates across each mood's
//! tracks once heard, and yields to diegetic stereos/radios in Live mode.

use crate::commands::{Mixer, Port, SOUNDTRACK as POOL};
use crate::lifecycle::Lifecycle;
use crate::made::{Maker, Want};
use crate::wire;
use client_base::settings::Settings;
use client_media::audio_catalog::SOUNDTRACK_LEVEL as LEVEL;

/// Seconds to crossfade between moods or fade out into Live mode.
const FADE: f64 = 1.2;
/// Seconds before a section ends to prefetch and schedule the next 8-bar section.
const PREFETCH: f64 = 6.0;
/// Short lookahead when launching a fresh track so its start frame is pinned for sample-accurate stitching.
const LAUNCH_AHEAD: f64 = 0.025;
/// Seconds a Furnish ↔ Construct tab switch must settle before crossfading moods (avoids chatter on quick peeks).
const TAB_DWELL: f64 = 1.5;
/// Minimum seconds a track must play before leaving its mood advances the rotation to the next piece.
const ROTATE_AFTER: f64 = 15.0;

const MENU_TRACKS: [&str; 3] = ["musicMenu1", "musicMenu2", "musicMenu3"];
const NEIGHBOURHOOD_TRACKS: [&str; 3] = [
    "musicNeighbourhood1",
    "musicNeighbourhood2",
    "musicNeighbourhood3",
];
const BUY_TRACKS: [&str; 3] = ["musicBuy1", "musicBuy2", "musicBuy3"];
const BUILD_TRACKS: [&str; 3] = ["musicBuild1", "musicBuild2", "musicBuild3"];

/// Which non-diegetic music mood the game is currently in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mood {
    #[default]
    Silent,
    Menu,
    Neighbourhood,
    Buy,
    Build,
}

impl Mood {
    fn slot(self) -> Option<usize> {
        match self {
            Mood::Silent => None,
            Mood::Menu => Some(0),
            Mood::Neighbourhood => Some(1),
            Mood::Buy => Some(2),
            Mood::Build => Some(3),
        }
    }

    fn tracks(self) -> Option<&'static [&'static str]> {
        match self {
            Mood::Silent => None,
            Mood::Menu => Some(&MENU_TRACKS),
            Mood::Neighbourhood => Some(&NEIGHBOURHOOD_TRACKS),
            Mood::Buy => Some(&BUY_TRACKS),
            Mood::Build => Some(&BUILD_TRACKS),
        }
    }

    fn is_build_tab(self) -> bool {
        matches!(self, Mood::Buy | Mood::Build)
    }
}

#[derive(Clone, Copy)]
struct Playing {
    mood: Mood,
    piece: &'static str,
    section: usize,
    sections: usize,
    voice: u16,
    ends_frame: u64,
}

#[derive(Clone, Copy)]
struct Queued {
    mood: Mood,
    piece: &'static str,
    section: usize,
    sections: usize,
    voice: u16,
    starts_frame: u64,
    ends_frame: u64,
}

#[derive(Default)]
pub struct Soundtrack {
    last_mood: Mood,
    pending: Option<(Mood, f64)>,
    index: [usize; 4],
    track_started: f64,
    current: Option<Playing>,
    queued: Option<Queued>,
    retiring: Vec<(u16, f64)>,
}

impl Soundtrack {
    /// Whether the player's settings allow non-diegetic music to play (independent of `world_sound`).
    pub fn audible(settings: &Settings) -> bool {
        Lifecycle::music_gain(settings) > 0.0
    }

    /// Frees the oldest retiring voice if the soundtrack voice pool is momentarily full (e.g. rapid mood toggles).
    fn ensure_voice<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        if mixer.voice(&POOL).is_none() && !self.retiring.is_empty() {
            let (v, _) = self.retiring.remove(0);
            mixer.stop(v);
        }
    }

    /// Updates the non-diegetic soundtrack for the current `mood`, yielding when `diegetic_music` is active or
    /// music volume is turned off.
    pub fn update<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        running: bool,
        settings: &Settings,
        mood: Mood,
        diegetic_music: bool,
    ) {
        let t = mixer.now();
        let now_frame = mixer.frames();
        let rate = mixer.rate().max(1.0);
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
        let wanted = if Self::audible(settings) {
            mood
        } else {
            Mood::Silent
        };
        let target = if diegetic_music { 0.0 } else { LEVEL };

        // Debounce rapid Furnish ↔ Construct tab flips so quick checks don't restart the soundtrack.
        let active_mood = if wanted != self.last_mood
            && wanted.is_build_tab()
            && self.last_mood.is_build_tab()
            && self.current.is_some()
        {
            match self.pending {
                Some((m, since)) if m == wanted && t - since >= TAB_DWELL => {
                    self.pending = None;
                    wanted
                }
                Some((m, _)) if m == wanted => self.last_mood,
                _ => {
                    self.pending = Some((wanted, t));
                    self.last_mood
                }
            }
        } else {
            self.pending = None;
            wanted
        };

        if active_mood != self.last_mood {
            if let Some(prev_slot) = self.last_mood.slot()
                && let Some(prev_tracks) = self.last_mood.tracks()
                && let Some(cur) = self.current
                && (cur.section > 0 || t - self.track_started >= ROTATE_AFTER)
            {
                self.index[prev_slot] = (self.index[prev_slot] + 1) % prev_tracks.len();
            }
            self.last_mood = active_mood;
        }

        // Mood changed or silenced: cancel any unstarted queued section silently and fade out the playing voice.
        if let Some(cur) = self.current
            && cur.mood != active_mood
        {
            if let Some(q) = self.queued.take() {
                mixer.stop(q.voice);
            }
            mixer.level(cur.voice, 0.0, FADE);
            self.retiring.push((cur.voice, t + FADE * 3.0));
            self.current = None;
        }

        let (Some(slot), Some(tracks)) = (active_mood.slot(), active_mood.tracks()) else {
            return;
        };

        // Hand off seamlessly to a scheduled next section once its exact start frame has arrived.
        if let Some(q) = self.queued
            && now_frame >= q.starts_frame
        {
            if q.section == 0 {
                self.track_started = t;
            }
            self.current = Some(Playing {
                mood: q.mood,
                piece: q.piece,
                section: q.section,
                sections: q.sections,
                voice: q.voice,
                ends_frame: q.ends_frame,
            });
            self.queued = None;
        }

        // Prefetch and sample-accurately schedule the next 8-bar section (or the next track in the rotation).
        if let Some(cur) = self.current {
            let remaining_s = cur.ends_frame.saturating_sub(now_frame) as f64 / rate;
            if self.queued.is_none() && remaining_s <= PREFETCH {
                let (next_piece, next_section, rotated_idx) = if cur.section + 1 < cur.sections {
                    (cur.piece, cur.section + 1, None)
                } else {
                    let next_idx = (self.index[slot] + 1) % tracks.len();
                    (tracks[next_idx], 0, Some(next_idx))
                };
                if let Some(s) = mixer.sound(&Want::music_part(next_piece, next_section)) {
                    self.ensure_voice(mixer);
                    let ahead = if cur.ends_frame > now_frame {
                        (cur.ends_frame - now_frame) as f64 / rate
                    } else {
                        0.0
                    };
                    if let Some(v) =
                        mixer.play(&POOL, s, wire::MUSIC, wire::DIRECT, false, ahead, 0.0, 1.0)
                    {
                        // Match the current level immediately so there is zero volume dip at the section seam.
                        mixer.set(v, wire::LEVEL, target, 0.0);
                        let starts_frame = if ahead > 0.0 {
                            cur.ends_frame
                        } else {
                            now_frame
                        };
                        let next_sections = sound::music::sections(next_piece).unwrap_or(1);
                        if let Some(idx) = rotated_idx {
                            self.index[slot] = idx;
                        }
                        self.queued = Some(Queued {
                            mood: active_mood,
                            piece: next_piece,
                            section: next_section,
                            sections: next_sections,
                            voice: v,
                            starts_frame,
                            ends_frame: starts_frame + u64::from(s.frames),
                        });
                    }
                }
            }
            // If the current section somehow ran out before the next arrived (slow worker), allow fresh start.
            if self.queued.is_none() && now_frame > cur.ends_frame + (0.2 * rate) as u64 {
                self.current = None;
            }
        }

        // Launch section 0 when starting a mood (or recovering after a stalled worker).
        if self.current.is_none() {
            let piece = tracks[self.index[slot] % tracks.len()];
            if let Some(s) = mixer.sound(&Want::music_part(piece, 0)) {
                self.ensure_voice(mixer);
                let ahead_frames = (LAUNCH_AHEAD * rate) as u64;
                if let Some(v) = mixer.play(
                    &POOL,
                    s,
                    wire::MUSIC,
                    wire::DIRECT,
                    false,
                    LAUNCH_AHEAD,
                    0.0,
                    1.0,
                ) {
                    mixer.set(v, wire::LEVEL, 0.0, 0.0);
                    let sections = sound::music::sections(piece).unwrap_or(1);
                    self.track_started = t;
                    self.current = Some(Playing {
                        mood: active_mood,
                        piece,
                        section: 0,
                        sections,
                        voice: v,
                        ends_frame: now_frame + ahead_frames + u64::from(s.frames),
                    });
                }
            }
        }

        if let Some(cur) = self.current {
            mixer.level(cur.voice, target, FADE);
        }
        if let Some(q) = self.queued {
            mixer.level(q.voice, target, FADE);
        }
    }

    /// Fades out any playing soundtrack voice and cancels any queued section.
    pub fn hush<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        if let Some(q) = self.queued.take() {
            mixer.stop(q.voice);
        }
        if let Some(cur) = self.current {
            mixer.level(cur.voice, 0.0, FADE);
        }
    }

    pub fn playing(&self) -> Option<&'static str> {
        self.current.map(|c| c.piece)
    }

    /// The currently playing 8-bar section index (`0..sections`), if any.
    pub fn section(&self) -> Option<usize> {
        self.current.map(|c| c.section)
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

    fn pump_for(
        m: &mut Rig,
        st: &mut Soundtrack,
        settings: &Settings,
        mood: Mood,
        diegetic: bool,
        steps: usize,
    ) {
        for _ in 0..steps {
            st.update(m, true, settings, mood, diegetic);
            run(m, 37);
        }
    }

    #[test]
    fn moods_crossfade_rotate_after_listening_and_silent_fades_out() {
        let (mut m, mut st) = stage();
        let s = DEFAULT_SETTINGS;
        // Main Menu starts on golden-hour Menu1.
        pump_for(&mut m, &mut st, &s, Mood::Menu, false, 40);
        assert_eq!(st.playing(), Some("musicMenu1"));
        assert_eq!(st.section(), Some(0));

        // Listen for >15 s so leaving Menu advances rotation to Menu2.
        for _ in 0..16 {
            st.update(&mut m, true, &s, Mood::Menu, false);
            run(&mut m, 375);
        }

        // Entering New Game / Neighbourhood switches immediately to Neighbourhood1.
        pump_for(&mut m, &mut st, &s, Mood::Neighbourhood, false, 40);
        assert_eq!(st.playing(), Some("musicNeighbourhood1"));

        // Entering Build › Furnish starts Buy1.
        pump_for(&mut m, &mut st, &s, Mood::Buy, false, 40);
        assert_eq!(st.playing(), Some("musicBuy1"));

        // Quick glance (<1.5 s) to Construct does NOT interrupt Buy1.
        pump_for(&mut m, &mut st, &s, Mood::Build, false, 8);
        assert_eq!(st.playing(), Some("musicBuy1"));
        pump_for(&mut m, &mut st, &s, Mood::Buy, false, 5);
        assert_eq!(st.playing(), Some("musicBuy1"));

        // Staying in Construct past TAB_DWELL (1.5 s) crossfades cleanly to Build1.
        pump_for(&mut m, &mut st, &s, Mood::Build, false, 60);
        assert_eq!(st.playing(), Some("musicBuild1"));

        // Returning to Menu after listening >15 s earlier rotates to Menu2.
        pump_for(&mut m, &mut st, &s, Mood::Menu, false, 40);
        assert_eq!(st.playing(), Some("musicMenu2"));

        // Returning quickly (<15 s) to Buy keeps Buy1 without skipping it.
        pump_for(&mut m, &mut st, &s, Mood::Buy, false, 40);
        assert_eq!(st.playing(), Some("musicBuy1"));

        // Switching to Silent fades out and drops current.
        pump_for(&mut m, &mut st, &s, Mood::Silent, false, 5);
        assert_eq!(st.playing(), None);
    }

    #[test]
    fn plays_even_when_world_sound_is_disabled() {
        let (mut m, mut st) = stage();
        let mut s = DEFAULT_SETTINGS;
        s.world_sound = false;
        s.world_volume = 0.0;
        pump_for(&mut m, &mut st, &s, Mood::Menu, false, 40);
        assert_eq!(st.playing(), Some("musicMenu1"));

        s.music_volume = 0.0;
        pump_for(&mut m, &mut st, &s, Mood::Menu, false, 5);
        assert_eq!(st.playing(), None);
    }

    #[test]
    fn streams_sections_gaplessly_through_full_three_minute_track_and_rotates() {
        let (mut m, mut st) = stage();
        let s = DEFAULT_SETTINGS;
        pump_for(&mut m, &mut st, &s, Mood::Buy, false, 40);
        assert_eq!(st.playing(), Some("musicBuy1"));
        assert_eq!(st.section(), Some(0));

        // Advance ~20 seconds: section 0 hands off seamlessly to section 1 of the same piece.
        for _ in 0..22 {
            st.update(&mut m, true, &s, Mood::Buy, false);
            run(&mut m, 375);
        }
        assert_eq!(st.playing(), Some("musicBuy1"));
        assert_eq!(st.section(), Some(1));

        // Advance through the rest of the ~3-minute track (~165 s more) and verify rotation to musicBuy2.
        for _ in 0..170 {
            st.update(&mut m, true, &s, Mood::Buy, false);
            run(&mut m, 375);
        }
        assert_eq!(st.playing(), Some("musicBuy2"));
        assert_eq!(st.section(), Some(0));
        // Every section played is freed once its voice is done (else the arena fills and evicts the world's).
        for section in 0..sound::music::sections("musicBuy1").unwrap() {
            assert!(!m.wanted(&Want::music_part("musicBuy1", section)), "{section}");
        }
    }

    #[test]
    fn diegetic_music_ducks_soundtrack_to_zero() {
        let (mut m, mut st) = stage();
        let s = DEFAULT_SETTINGS;
        pump_for(&mut m, &mut st, &s, Mood::Build, false, 40);
        assert_eq!(st.playing(), Some("musicBuild1"));

        pump_for(&mut m, &mut st, &s, Mood::Build, true, 1);
        let last_level = ops(&m, wire::SET)
            .into_iter()
            .rev()
            .find(|r| r[1] == wire::LEVEL)
            .expect("level set");
        assert_eq!(f32::from_bits(last_level[2]), 0.0);
    }
}
