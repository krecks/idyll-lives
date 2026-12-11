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
use sound::music::{PIECES, Style};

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

    /// The pieces' style this mood plays.
    fn style(self) -> Option<Style> {
        match self {
            Mood::Silent => None,
            Mood::Menu => Some(Style::Menu),
            Mood::Neighbourhood => Some(Style::Neighbourhood),
            Mood::Buy => Some(Style::Buy),
            Mood::Build => Some(Style::Build),
        }
    }

    /// This mood's pieces (those of its style in `PIECES`), in their order: none for `Silent`.
    fn tracks(self) -> impl Iterator<Item = &'static str> {
        let style = self.style();
        PIECES
            .iter()
            .filter(move |p| Some(p.1) == style)
            .map(|p| p.0)
    }

    /// The `i`th piece of a mood with pieces, round and round.
    fn track(self, i: usize) -> &'static str {
        let n = self.tracks().count();
        self.tracks().nth(i % n).expect("a mood with pieces")
    }

    fn is_build_tab(self) -> bool {
        matches!(self, Mood::Buy | Mood::Build)
    }
}

/// A section playing, or queued to start at its frame.
#[derive(Clone, Copy)]
struct Playing {
    mood: Mood,
    piece: &'static str,
    section: usize,
    sections: usize,
    voice: u16,
    /// The section's sound in the mixer: freed once its voice is done, as each section is a new one.
    sound: u16,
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
    queued: Option<Playing>,
    /// Sections done with, and the audio time its fade or its last sample is over.
    retiring: Vec<(Playing, f64)>,
    heard: bool,
    /// The section last asked for (piece, section): its `Want` kept, as it is asked for each frame until made.
    asking: Option<(&'static str, usize, Want)>,
    /// When diegetic music last ducked the soundtrack to 0 (audio time), while it does.
    ducked_at: Option<f64>,
}

impl Soundtrack {
    /// Whether the player's settings allow non-diegetic music to play (independent of `world_sound`).
    fn audible(settings: &Settings) -> bool {
        Lifecycle::music_gain(settings) > 0.0
    }

    /// Whether a section has started and plays at a level above 0 (not before the first starts, not while ducked
    /// under diegetic music, not once it fades out for another mood, silence or a hush).
    pub fn heard(&self) -> bool {
        self.heard
    }

    /// The first section of the piece each Build tab (Furnish, Construct) plays next, with music on: asked for once
    /// the game's first sounds are in (`Hub::warm`, not waited for), so Build mode's music starts at once.
    pub fn ahead(&self, settings: &Settings) -> Vec<Want> {
        if !Self::audible(settings) {
            return Vec::new();
        }
        [Mood::Buy, Mood::Build]
            .into_iter()
            .filter_map(|m| Some(Want::music_part(m.track(self.index[m.slot()?]), 0)))
            .collect()
    }

    /// A section done with: its sound is freed (which stops its voice), unless another section plays the same
    /// sound (a mood left and come back to within its fade; `keep` is one about to start), or the mixer already
    /// freed it to make room (`Mixer::free_want`), when only its voice stops (unless a live section's voice is the
    /// same one again).
    fn release<P: Port, M: Maker>(&self, mixer: &mut Mixer<P, M>, p: Playing, keep: Option<u16>) {
        let live = [self.current, self.queued];
        let shared = keep == Some(p.sound)
            || live.iter().flatten().any(|l| l.sound == p.sound)
            || self.retiring.iter().any(|r| r.0.sound == p.sound);
        if (shared || !mixer.free_want(&Want::music_part(p.piece, p.section), p.sound))
            && !live.iter().flatten().any(|l| l.voice == p.voice)
        {
            mixer.stop(p.voice);
        }
    }

    /// Frees the oldest retiring voice if the soundtrack voice pool is momentarily full (e.g. rapid mood toggles).
    fn ensure_voice<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>, keep: u16) {
        if mixer.voice(&POOL).is_none() && !self.retiring.is_empty() {
            let (p, _) = self.retiring.remove(0);
            self.release(mixer, p, Some(keep));
        }
    }

    /// Section `section` of `piece` played from `starts_frame` (at once if that has passed) at `level`; None while
    /// its sound is still being made or no voice is free.
    fn start<P: Port, M: Maker>(
        &mut self,
        mixer: &mut Mixer<P, M>,
        mood: Mood,
        piece: &'static str,
        section: usize,
        starts_frame: u64,
        level: f64,
    ) -> Option<Playing> {
        let want = match &mut self.asking {
            Some((p, n, w)) if *p == piece && *n == section => w,
            asking => {
                &asking
                    .insert((piece, section, Want::music_part(piece, section)))
                    .2
            }
        };
        let s = mixer.sound(want)?;
        self.ensure_voice(mixer, s.id);
        let ahead = starts_frame.saturating_sub(mixer.frames()) as f64 / mixer.rate().max(1.0);
        let voice = mixer.play(&POOL, s, wire::MUSIC, wire::DIRECT, false, ahead, 0.0, 1.0)?;
        mixer.set(voice, wire::LEVEL, level, 0.0);
        Some(Playing {
            mood,
            piece,
            section,
            sections: sound::music::sections(piece).unwrap_or(1),
            voice,
            sound: s.id,
            starts_frame,
            ends_frame: starts_frame + u64::from(s.frames),
        })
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
        while let Some(i) = self.retiring.iter().position(|r| t >= r.1) {
            let (p, _) = self.retiring.remove(i);
            self.release(mixer, p, None);
        }
        self.heard = false;
        if !running {
            return;
        }
        let wanted = if Self::audible(settings) {
            mood
        } else {
            Mood::Silent
        };
        let target = if diegetic_music { 0.0 } else { LEVEL };
        // Faded out under diegetic music: no next section made or queued (the playing one runs out), and none
        // started, until it stops; then the piece starts again.
        if !diegetic_music {
            self.ducked_at = None;
        }
        let silent = diegetic_music && t - *self.ducked_at.get_or_insert(t) >= FADE;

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
                && let Some(cur) = self.current
                && (cur.section > 0 || t - self.track_started >= ROTATE_AFTER)
                // (The next piece queued already moved the rotation on to it: it is not skipped unheard.)
                && !self.queued.is_some_and(|q| q.section == 0)
            {
                self.index[prev_slot] =
                    (self.index[prev_slot] + 1) % self.last_mood.tracks().count();
            }
            self.last_mood = active_mood;
        }

        // Mood changed or silenced: cancel any unstarted queued section silently and fade out the playing voice.
        if let Some(cur) = self.current
            && cur.mood != active_mood
        {
            self.current = None;
            if let Some(q) = self.queued.take() {
                self.release(mixer, q, None);
            }
            mixer.level(cur.voice, 0.0, FADE);
            self.retiring.push((cur, t + FADE * 3.0));
        }

        let Some(slot) = active_mood.slot() else {
            return;
        };

        // Hand off seamlessly to a scheduled next section once its exact start frame has arrived; the section
        // before it is done once its voice has run out.
        if let Some(q) = self.queued.take_if(|q| now_frame >= q.starts_frame) {
            if q.section == 0 {
                self.track_started = t;
            }
            if let Some(old) = self.current.replace(q) {
                self.retiring.push((old, mixer.ends(old.voice)));
            }
        }

        // Prefetch and sample-accurately schedule the next 8-bar section (or the next track in the rotation).
        if let Some(cur) = self.current {
            let ahead = cur.ends_frame.saturating_sub(now_frame) as f64 / rate;
            if self.queued.is_none() && ahead <= PREFETCH && !silent {
                let (next_piece, next_section, rotated_idx) = if cur.section + 1 < cur.sections {
                    (cur.piece, cur.section + 1, None)
                } else {
                    let next_idx = (self.index[slot] + 1) % active_mood.tracks().count();
                    (active_mood.track(next_idx), 0, Some(next_idx))
                };
                // Match the current level immediately so there is zero volume dip at the section seam.
                let starts_frame = cur.ends_frame.max(now_frame);
                if let Some(q) = self.start(
                    mixer,
                    active_mood,
                    next_piece,
                    next_section,
                    starts_frame,
                    target,
                ) {
                    if let Some(idx) = rotated_idx {
                        self.index[slot] = idx;
                    }
                    self.queued = Some(q);
                }
            }
            // If the current section somehow ran out before the next arrived (slow worker), allow fresh start.
            if self.queued.is_none() && now_frame > cur.ends_frame + (0.2 * rate) as u64 {
                self.current = None;
                self.release(mixer, cur, None);
            }
        }

        // Launch section 0 when starting a mood (or recovering after a stalled worker).
        if self.current.is_none() && !diegetic_music {
            let piece = active_mood.track(self.index[slot]);
            let starts_frame = now_frame + (LAUNCH_AHEAD * rate) as u64;
            if let Some(p) = self.start(mixer, active_mood, piece, 0, starts_frame, 0.0) {
                self.track_started = t;
                self.current = Some(p);
            }
        }

        if let Some(cur) = self.current {
            mixer.level(cur.voice, target, FADE);
            self.heard = target > 0.0 && now_frame >= cur.starts_frame;
        }
        if let Some(q) = self.queued {
            mixer.level(q.voice, target, FADE);
        }
    }

    /// Fades out any playing soundtrack voice and cancels any queued section.
    pub fn hush<P: Port, M: Maker>(&mut self, mixer: &mut Mixer<P, M>) {
        if let Some(q) = self.queued.take() {
            self.release(mixer, q, None);
        }
        if let Some(cur) = self.current {
            mixer.level(cur.voice, 0.0, FADE);
        }
        self.heard = false;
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

    #[test]
    fn ahead_are_each_build_tabs_next_first_section_and_nothing_with_music_off() {
        let mut t = Soundtrack::default();
        let want = |a: &str, b: &str| vec![Want::music_part(a, 0), Want::music_part(b, 0)];
        assert_eq!(t.ahead(&DEFAULT_SETTINGS), want("musicBuy1", "musicBuild1"));
        t.index[Mood::Buy.slot().unwrap()] = 1;
        assert_eq!(t.ahead(&DEFAULT_SETTINGS), want("musicBuy2", "musicBuild1"));
        let off = Settings {
            music_volume: 0.0,
            ..DEFAULT_SETTINGS.clone()
        };
        assert!(t.ahead(&off).is_empty());
    }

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
        // The menu's section, faded out, is freed.
        assert!(!m.wanted(&Want::music_part("musicMenu1", 0)));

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
        assert!(st.heard());
        pump_for(&mut m, &mut st, &s, Mood::Silent, false, 5);
        assert_eq!(st.playing(), None);
        assert!(!st.heard());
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
        let part = |section| Want::music_part("musicBuy1", section);
        // A second on, section 0's voice has run out and its sound is freed; the playing section's is kept.
        st.update(&mut m, true, &s, Mood::Buy, false);
        run(&mut m, 375);
        assert!(!m.wanted(&part(0)));
        assert!(m.wanted(&part(1)));
        // Within the prefetch the next section is queued: its sound is kept too.
        let mut steps = 1;
        while st.queued.is_none() {
            st.update(&mut m, true, &s, Mood::Buy, false);
            run(&mut m, 375);
            steps += 1;
        }
        assert!(m.wanted(&part(1)) && m.wanted(&part(2)));

        // Advance through the rest of the ~3-minute track (~165 s more) and verify rotation to musicBuy2.
        for _ in steps..170 {
            st.update(&mut m, true, &s, Mood::Buy, false);
            run(&mut m, 375);
        }
        assert_eq!(st.playing(), Some("musicBuy2"));
        assert_eq!(st.section(), Some(0));
        // Every section played is freed once its voice is done (else the arena fills and evicts the world's).
        for section in 0..sound::music::sections("musicBuy1").unwrap() {
            assert!(!m.wanted(&part(section)), "{section}");
        }
        assert!(m.wanted(&Want::music_part("musicBuy2", 0)));
    }

    #[test]
    fn diegetic_music_ducks_soundtrack_to_zero() {
        let (mut m, mut st) = stage();
        let s = DEFAULT_SETTINGS;
        assert!(!st.heard());
        pump_for(&mut m, &mut st, &s, Mood::Build, false, 40);
        assert_eq!(st.playing(), Some("musicBuild1"));
        assert!(st.heard());

        pump_for(&mut m, &mut st, &s, Mood::Build, true, 1);
        assert!(!st.heard());
        let last_level = ops(&m, wire::SET)
            .into_iter()
            .rev()
            .find(|r| r[1] == wire::LEVEL)
            .expect("level set");
        assert_eq!(f32::from_bits(last_level[2]), 0.0);
    }

    #[test]
    fn ducked_to_zero_it_makes_no_more_sections_and_starts_again_after() {
        let (mut m, mut st) = stage();
        let s = DEFAULT_SETTINGS;
        pump_for(&mut m, &mut st, &s, Mood::Build, false, 40);
        assert_eq!(st.section(), Some(0));
        // Ducked for ~45 s (past section 0's end, and section 1's): only the playing section's made, then none.
        for _ in 0..45 {
            st.update(&mut m, true, &s, Mood::Build, true);
            run(&mut m, 375);
        }
        assert!(st.queued.is_none() && st.playing().is_none());
        assert!(!m.wanted(&Want::music_part("musicBuild1", 2)));
        // Diegetic music over: the piece starts again.
        pump_for(&mut m, &mut st, &s, Mood::Build, false, 40);
        assert_eq!((st.playing(), st.section()), (Some("musicBuild1"), Some(0)));
        assert!(st.heard());
    }
}
