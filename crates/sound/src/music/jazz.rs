//! Full-length (~3-minute) Sims-inspired jazz, bossa-nova, lounge, and piano-ballad composer for the
//! non-diegetic Menu/Neighborhood, Buy, and Build soundtracks.
//!
//! Each piece is 72–88 bars (176–188 s), structured into clean 8-bar chapters (`Intro -> Theme A1 -> Theme A2 ->
//! Bridge B -> Return A3 -> Improv Solos C1/C2 -> Intimate Breakdown D -> Grand Finale A4 -> Warm Coda`) so the
//! soundtrack engine can stream 8-bar sections (~16–21 s each) gaplessly within the audio worklet's fixed
//! memory budget while `cargo sounds` renders the complete ~3-minute composition.

use super::{MAJOR, MINOR, Note, Score, Style, Voice, nearest};
use crate::dsp::Rng;

/// Every jazz soundtrack piece is divided into 8-bar chapters for gapless section streaming.
pub const SECTION_BARS: usize = 8;

#[derive(Clone, Copy, Debug)]
enum Quality {
    Maj9,
    Maj69,
    Min9,
    Min6,
    Dom9,
    Dom13,
    Sus9,
    HalfDim7,
    Dim7,
}

impl Quality {
    /// Semitone intervals from the chord's root: `[root, 3rd/4th, 5th/6th, 7th/6th, 9th/13th]`.
    fn intervals(self) -> [i64; 5] {
        match self {
            Quality::Maj9 => [0, 4, 7, 11, 14],
            Quality::Maj69 => [0, 4, 7, 9, 14],
            Quality::Min9 => [0, 3, 7, 10, 14],
            Quality::Min6 => [0, 3, 7, 9, 14],
            Quality::Dom9 => [0, 4, 7, 10, 14],
            Quality::Dom13 => [0, 4, 9, 10, 14],
            Quality::Sus9 => [0, 5, 7, 10, 14],
            Quality::HalfDim7 => [0, 3, 6, 10, 13],
            Quality::Dim7 => [0, 3, 6, 9, 12],
        }
    }
}

#[derive(Clone, Copy, Debug)]
struct JazzChord {
    /// Diatonic scale step (0..7) reported in `Score::chords`.
    step: i64,
    /// Root offset in semitones above `key`.
    root: i64,
    quality: Quality,
}

const fn jc(step: i64, root: i64, quality: Quality) -> JazzChord {
    JazzChord {
        step,
        root,
        quality,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Groove {
    Bossa,
    Swing,
    Ballad,
    Waltz,
}

/// Hand-crafted melody event inside an 8-bar section:
/// `(bar_in_section, beat_in_bar, len_beats, semitone_offset_from_key, dynamic_level)`.
type MelEvent = (usize, f64, f64, i64, f64);

/// Arrangement role of an 8-bar chapter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chapter {
    Intro,
    ThemeA1,
    ThemeA2,
    BridgeB1,
    ThemeA3,
    SoloC1,
    SoloC2,
    BreakdownD,
    BridgeB2,
    FinaleA4,
    Coda,
}

/// Dynamic & textural intensity of the rhythm section during a chapter.
#[derive(Clone, Copy, Debug)]
struct Texture {
    bass: f64,
    comp: f64,
    drums: f64,
    strings: f64,
    vibes_pad: f64,
}

struct Blueprint {
    bpm: f64,
    meter: usize,
    key: i64,
    minor: bool,
    groove: Groove,
    comp_voice: Voice,
    lead_primary: Voice,
    lead_secondary: Voice,
    lead_solo: Voice,
    a_chords: [JazzChord; 8],
    b_chords: [JazzChord; 8],
    d_chords: [JazzChord; 8],
    melody_a: &'static [MelEvent],
    melody_b: &'static [MelEvent],
    melody_d: &'static [MelEvent],
    form: &'static [Chapter],
}

// ===========================================================================================================
// Hand-crafted memorable melodic themes (8-bar phrases, semitones relative to `key + 12`)
// ===========================================================================================================

// --- GOLDEN-HOUR MAIN MENU 1: "Golden Hour Over the Valley" (G major, 92 BPM Ballad, 72 bars = 187.8 s) ---
const GOLDEN1_MEL_A: &[MelEvent] = &[
    // Bar 0 (Gmaj9): warm singing golden-hour opening arc
    (0, 0.0, 1.5, 4, 0.50),
    (0, 1.5, 1.0, 7, 0.54),
    (0, 2.5, 1.5, 11, 0.58),
    // Bar 1 (Em9): gentle stepwise sigh
    (1, 0.0, 1.5, 9, 0.54),
    (1, 1.5, 1.0, 7, 0.50),
    (1, 2.5, 1.5, 4, 0.48),
    // Bar 2 (Cmaj9): sunlit lift onto the 9th
    (2, 0.0, 1.0, 5, 0.50),
    (2, 1.0, 1.0, 7, 0.54),
    (2, 2.0, 2.0, 11, 0.56),
    // Bar 3 (D9sus4): peaceful breathing cadence
    (3, 0.0, 1.5, 9, 0.52),
    (3, 1.5, 2.0, 7, 0.48),
    // Bar 4 (Bm9): motif blooms higher over the hills
    (4, 0.0, 1.0, 7, 0.52),
    (4, 1.0, 1.0, 11, 0.56),
    (4, 2.0, 2.0, 14, 0.60),
    // Bar 5 (E9): warm nostalgic secondary-dominant colour
    (5, 0.0, 1.5, 13, 0.56),
    (5, 1.5, 1.0, 11, 0.52),
    (5, 2.5, 1.5, 9, 0.50),
    // Bar 6 (Am9): tender descent home
    (6, 0.0, 1.0, 12, 0.54),
    (6, 1.0, 1.0, 11, 0.50),
    (6, 2.0, 1.0, 9, 0.50),
    (6, 3.0, 1.0, 7, 0.48),
    // Bar 7 (D13): warm suspended landing
    (7, 0.0, 1.5, 4, 0.52),
    (7, 1.5, 2.0, 2, 0.48),
];

const GOLDEN1_MEL_B: &[MelEvent] = &[
    // Bar 0 (Cmaj9): soaring bridge vista
    (0, 0.0, 1.5, 12, 0.56),
    (0, 1.5, 1.0, 14, 0.58),
    (0, 2.5, 1.5, 16, 0.62),
    // Bar 1 (Cm6): bittersweet golden-dusk shadow (Eb=8, C=5)
    (1, 0.0, 1.5, 14, 0.56),
    (1, 1.5, 1.0, 12, 0.52),
    (1, 2.5, 1.5, 8, 0.54),
    // Bar 2 (Bm9): warm reassuring answer
    (2, 0.0, 1.5, 11, 0.54),
    (2, 1.5, 1.0, 9, 0.50),
    (2, 2.5, 1.5, 7, 0.50),
    // Bar 3 (E9): luminous lift
    (3, 0.0, 1.5, 9, 0.54),
    (3, 1.5, 2.0, 11, 0.56),
    // Bar 4 (Am9): gentle reflection
    (4, 0.0, 1.5, 12, 0.56),
    (4, 1.5, 1.0, 9, 0.50),
    (4, 2.5, 1.5, 7, 0.50),
    // Bar 5 (D13): soft lyrical turn
    (5, 0.0, 1.0, 9, 0.54),
    (5, 1.0, 1.0, 11, 0.54),
    (5, 2.0, 2.0, 9, 0.50),
    // Bar 6 (Gmaj69): settled repose
    (6, 0.0, 2.0, 7, 0.52),
    (6, 2.0, 1.5, 4, 0.48),
    // Bar 7 (D9sus4): open invitation back to A
    (7, 0.0, 1.5, 7, 0.50),
    (7, 1.5, 2.0, 2, 0.46),
];

const GOLDEN1_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 7, 0.46),
    (0, 2.0, 1.5, 11, 0.48),
    (1, 0.0, 2.5, 9, 0.46),
    (2, 0.0, 1.5, 7, 0.46),
    (2, 1.5, 2.0, 4, 0.44),
    (3, 0.0, 3.0, 2, 0.46),
    (4, 0.0, 1.5, 4, 0.46),
    (4, 1.5, 2.0, 7, 0.48),
    (5, 0.0, 2.5, 11, 0.50),
    (6, 0.0, 1.5, 9, 0.46),
    (6, 1.5, 1.5, 7, 0.44),
    (7, 0.0, 3.0, 2, 0.46),
];

// --- GOLDEN-HOUR MAIN MENU 2: "Dusk on Linden Lane" (A major, 88 BPM 3/4 Waltz, 88 bars = 180.0 s) ---------
const GOLDEN2_MEL_A: &[MelEvent] = &[
    // Bar 0 (Amaj9): swaying twilight waltz motif
    (0, 0.0, 1.5, 4, 0.50),
    (0, 1.5, 0.5, 7, 0.48),
    (0, 2.0, 1.0, 11, 0.54),
    // Bar 1 (C#m9): floating response
    (1, 0.0, 2.0, 9, 0.52),
    (1, 2.0, 1.0, 7, 0.48),
    // Bar 2 (Dmaj9): warm opening crest
    (2, 0.0, 1.5, 9, 0.54),
    (2, 1.5, 0.5, 11, 0.52),
    (2, 2.0, 1.0, 14, 0.58),
    // Bar 3 (E9sus4): gentle sigh
    (3, 0.0, 2.0, 11, 0.52),
    (3, 2.0, 1.0, 9, 0.48),
    // Bar 4 (F#m9): intimate echo
    (4, 0.0, 1.5, 7, 0.52),
    (4, 1.5, 0.5, 9, 0.50),
    (4, 2.0, 1.0, 11, 0.54),
    // Bar 5 (B9): glowing II7 lift (D#=6, F#=9)
    (5, 0.0, 2.0, 9, 0.54),
    (5, 2.0, 1.0, 6, 0.50),
    // Bar 6 (Bm9): cozy step down
    (6, 0.0, 1.5, 7, 0.52),
    (6, 1.5, 0.5, 4, 0.48),
    (6, 2.0, 1.0, 2, 0.48),
    // Bar 7 (E13): peaceful hover
    (7, 0.0, 2.5, 4, 0.50),
];

const GOLDEN2_MEL_B: &[MelEvent] = &[
    // Bar 0 (Dmaj9): glowing twilight horizon
    (0, 0.0, 1.5, 14, 0.56),
    (0, 1.5, 0.5, 12, 0.52),
    (0, 2.0, 1.0, 11, 0.54),
    // Bar 1 (Dm6): wistful iv6 tint (F=8)
    (1, 0.0, 2.0, 9, 0.54),
    (1, 2.0, 1.0, 8, 0.50),
    // Bar 2 (C#m9): soft resolve
    (2, 0.0, 1.5, 7, 0.52),
    (2, 1.5, 0.5, 9, 0.50),
    (2, 2.0, 1.0, 11, 0.54),
    // Bar 3 (F#9): warm glow (A#=10 -> G#=11 -> C#=4)
    (3, 0.0, 2.0, 9, 0.52),
    (3, 2.0, 1.0, 7, 0.48),
    // Bar 4 (Bm9): gentle rocking waltz
    (4, 0.0, 1.5, 5, 0.50),
    (4, 1.5, 0.5, 7, 0.48),
    (4, 2.0, 1.0, 9, 0.52),
    // Bar 5 (E13): warm turn
    (5, 0.0, 2.0, 11, 0.54),
    (5, 2.0, 1.0, 7, 0.48),
    // Bar 6 (Amaj69): homeward sigh
    (6, 0.0, 2.0, 4, 0.50),
    (6, 2.0, 1.0, 2, 0.46),
    // Bar 7 (E9sus4): expectant poise
    (7, 0.0, 2.5, 4, 0.48),
];

const GOLDEN2_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 4, 0.46),
    (0, 2.0, 1.0, 7, 0.46),
    (1, 0.0, 2.5, 9, 0.48),
    (2, 0.0, 2.0, 11, 0.48),
    (2, 2.0, 1.0, 9, 0.46),
    (3, 0.0, 2.5, 7, 0.46),
    (4, 0.0, 2.0, 4, 0.46),
    (4, 2.0, 1.0, 7, 0.48),
    (5, 0.0, 2.5, 9, 0.48),
    (6, 0.0, 2.0, 7, 0.46),
    (6, 2.0, 1.0, 4, 0.44),
    (7, 0.0, 2.5, 2, 0.46),
];

// --- GOLDEN-HOUR MAIN MENU 3: "Evening Window Light" (F major, 90 BPM Rhodes Ballad, 72 bars = 192.0 s) ----
const GOLDEN3_MEL_A: &[MelEvent] = &[
    // Bar 0 (Fmaj9): hushed Rhodes & piano evening glow
    (0, 0.0, 1.5, 7, 0.50),
    (0, 1.5, 1.0, 9, 0.52),
    (0, 2.5, 1.5, 11, 0.56),
    // Bar 1 (Am9): tender response
    (1, 0.0, 1.5, 12, 0.54),
    (1, 1.5, 1.0, 9, 0.50),
    (1, 2.5, 1.5, 7, 0.48),
    // Bar 2 (Bbmaj9): warm hearth swell
    (2, 0.0, 1.0, 5, 0.50),
    (2, 1.0, 1.5, 9, 0.54),
    (2, 2.5, 1.5, 7, 0.50),
    // Bar 3 (C9sus4): unhurried breath
    (3, 0.0, 2.0, 4, 0.50),
    (3, 2.0, 1.5, 2, 0.46),
    // Bar 4 (Dm9): soaring golden crest
    (4, 0.0, 1.0, 5, 0.52),
    (4, 1.0, 1.0, 9, 0.56),
    (4, 2.0, 2.0, 12, 0.58),
    // Bar 5 (G13): bright evening sky colour
    (5, 0.0, 1.5, 11, 0.56),
    (5, 1.5, 1.0, 9, 0.52),
    (5, 2.5, 1.5, 7, 0.50),
    // Bar 6 (Gm9): smooth step home
    (6, 0.0, 1.5, 10, 0.54),
    (6, 1.5, 1.0, 9, 0.50),
    (6, 2.5, 1.5, 5, 0.48),
    // Bar 7 (C13): warm landing
    (7, 0.0, 1.5, 7, 0.52),
    (7, 1.5, 2.0, 4, 0.48),
];

const GOLDEN3_MEL_B: &[MelEvent] = &[
    // Bar 0 (Bbmaj9): expansive sunset view
    (0, 0.0, 1.5, 14, 0.56),
    (0, 1.5, 1.0, 12, 0.54),
    (0, 2.5, 1.5, 9, 0.52),
    // Bar 1 (Bbm6): dusk shadow (Db=8)
    (1, 0.0, 1.5, 12, 0.54),
    (1, 1.5, 1.0, 9, 0.50),
    (1, 2.5, 1.5, 8, 0.52),
    // Bar 2 (Am9): comforting return
    (2, 0.0, 1.5, 7, 0.52),
    (2, 1.5, 1.0, 9, 0.52),
    (2, 2.5, 1.5, 11, 0.54),
    // Bar 3 (D9): warm harmonic lift
    (3, 0.0, 1.5, 9, 0.54),
    (3, 1.5, 2.0, 12, 0.56),
    // Bar 4 (Gm9): gentle sigh
    (4, 0.0, 1.5, 10, 0.54),
    (4, 1.5, 1.0, 9, 0.50),
    (4, 2.5, 1.5, 7, 0.50),
    // Bar 5 (C13): lyrical turn
    (5, 0.0, 1.5, 9, 0.52),
    (5, 1.5, 2.0, 7, 0.50),
    // Bar 6 (Fmaj69): settled warmth
    (6, 0.0, 2.0, 4, 0.50),
    (6, 2.0, 1.5, 7, 0.48),
    // Bar 7 (C9sus4): calm cadence
    (7, 0.0, 1.5, 5, 0.48),
    (7, 1.5, 2.0, 2, 0.46),
];

const GOLDEN3_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 4, 0.46),
    (0, 2.0, 1.5, 7, 0.48),
    (1, 0.0, 2.5, 9, 0.48),
    (2, 0.0, 1.5, 7, 0.46),
    (2, 1.5, 2.0, 5, 0.44),
    (3, 0.0, 3.0, 4, 0.46),
    (4, 0.0, 1.5, 7, 0.46),
    (4, 1.5, 2.0, 11, 0.48),
    (5, 0.0, 2.5, 9, 0.48),
    (6, 0.0, 1.5, 7, 0.46),
    (6, 1.5, 1.5, 5, 0.44),
    (7, 0.0, 3.0, 2, 0.46),
];

// --- NEIGHBOURHOOD 1: "Sunlit Cul-de-Sac" (F major, 116 BPM Bossa-Pop, 88 bars = 182.1 s) ------------------
const MENU1_MEL_A: &[MelEvent] = &[
    // Bar 0 (Fmaj9): joyful rising bossa hook
    (0, 0.0, 0.75, 4, 0.56),
    (0, 0.75, 0.75, 7, 0.52),
    (0, 1.5, 1.0, 11, 0.60),
    (0, 2.5, 0.75, 9, 0.52),
    (0, 3.25, 0.75, 7, 0.54),
    // Bar 1 (G13): lilting syncopated answer
    (1, 0.5, 0.75, 9, 0.56),
    (1, 1.25, 0.75, 7, 0.50),
    (1, 2.0, 1.5, 4, 0.54),
    // Bar 2 (Gm9): warm ii-chord lift
    (2, 0.0, 0.75, 5, 0.54),
    (2, 0.75, 0.75, 7, 0.52),
    (2, 1.5, 1.0, 10, 0.58),
    (2, 2.5, 0.75, 9, 0.50),
    (2, 3.25, 0.75, 5, 0.52),
    // Bar 3 (C13): playful cadence hovering on 9th->5th
    (3, 0.5, 1.0, 7, 0.56),
    (3, 1.5, 0.75, 4, 0.50),
    (3, 2.25, 1.25, 2, 0.52),
    // Bar 4 (Fmaj9): motif returns soaring higher!
    (4, 0.0, 0.75, 4, 0.56),
    (4, 0.75, 0.75, 7, 0.54),
    (4, 1.5, 1.0, 14, 0.62),
    (4, 2.5, 0.75, 12, 0.56),
    (4, 3.25, 0.75, 11, 0.54),
    // Bar 5 (D9): sunlit secondary dominant color
    (5, 0.5, 0.75, 9, 0.58),
    (5, 1.25, 0.75, 12, 0.56),
    (5, 2.0, 1.5, 11, 0.54),
    // Bar 6 (Gm9): smooth stepwise descent
    (6, 0.0, 0.75, 10, 0.56),
    (6, 0.75, 0.75, 9, 0.52),
    (6, 1.5, 1.0, 7, 0.56),
    (6, 2.5, 0.75, 5, 0.50),
    (6, 3.25, 0.75, 4, 0.52),
    // Bar 7 (C13 -> Fmaj9): sunny resolution
    (7, 0.5, 1.0, 2, 0.54),
    (7, 1.5, 2.0, 0, 0.58),
];

const MENU1_MEL_B: &[MelEvent] = &[
    // Bar 0 (Bbmaj9): warm IVmaj7 soar
    (0, 0.0, 1.5, 9, 0.58),
    (0, 1.5, 0.75, 12, 0.54),
    (0, 2.25, 1.5, 14, 0.60),
    // Bar 1 (Bbm6): bittersweet nostalgic iv6 turn!
    (1, 0.0, 1.25, 13, 0.58),
    (1, 1.25, 0.75, 12, 0.52),
    (1, 2.0, 1.75, 10, 0.56),
    // Bar 2 (Am9): cozy iii-chord sigh
    (2, 0.0, 1.0, 11, 0.56),
    (2, 1.0, 0.75, 9, 0.52),
    (2, 1.75, 1.75, 7, 0.56),
    // Bar 3 (D9): warm turnaround
    (3, 0.5, 1.0, 6, 0.52),
    (3, 1.5, 0.75, 9, 0.56),
    (3, 2.25, 1.5, 12, 0.58),
    // Bar 4 (Gm9): gentle melodic crest
    (4, 0.0, 1.25, 10, 0.56),
    (4, 1.25, 0.75, 12, 0.54),
    (4, 2.0, 1.5, 14, 0.60),
    // Bar 5 (C13): sunny floating descent
    (5, 0.0, 1.0, 12, 0.56),
    (5, 1.0, 0.75, 11, 0.52),
    (5, 1.75, 1.75, 9, 0.54),
    // Bar 6 (Am9 -> Dm9)
    (6, 0.0, 1.0, 7, 0.54),
    (6, 1.0, 1.0, 9, 0.54),
    (6, 2.0, 1.5, 12, 0.58),
    // Bar 7 (C9sus4): open anticipatory suspension
    (7, 0.0, 1.5, 10, 0.54),
    (7, 1.5, 2.0, 7, 0.52),
];

const MENU1_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 9, 0.48),
    (0, 2.0, 1.75, 7, 0.45),
    (1, 0.0, 2.5, 4, 0.48),
    (2, 0.0, 1.5, 5, 0.46),
    (2, 1.5, 1.0, 7, 0.48),
    (2, 2.5, 1.25, 9, 0.50),
    (3, 0.0, 2.75, 7, 0.48),
    (4, 0.0, 1.5, 11, 0.50),
    (4, 1.5, 1.0, 9, 0.46),
    (4, 2.5, 1.25, 7, 0.46),
    (5, 0.0, 2.5, 5, 0.48),
    (6, 0.0, 1.5, 4, 0.46),
    (6, 1.5, 1.5, 7, 0.48),
    (7, 0.0, 3.0, 9, 0.50),
];

// --- MENU 2: "Morning Commute" (C major, 120 BPM Upbeat Jazz-Pop Swing, 88 bars = 176.0 s) -----------------
const MENU2_MEL_A: &[MelEvent] = &[
    // Bar 0 (Cmaj9): bouncy, cheerful Sims Neighborhood swing hook!
    (0, 0.0, 0.66, 7, 0.58),
    (0, 0.66, 0.34, 9, 0.50),
    (0, 1.0, 1.0, 11, 0.60),
    (0, 2.0, 0.66, 14, 0.62),
    (0, 2.66, 1.0, 12, 0.56),
    // Bar 1 (Am9): playful drop & bounce
    (1, 0.66, 0.34, 11, 0.50),
    (1, 1.0, 0.66, 9, 0.56),
    (1, 1.66, 0.34, 7, 0.50),
    (1, 2.0, 1.5, 4, 0.54),
    // Bar 2 (Dm9): perky ii-chord climb
    (2, 0.0, 0.66, 5, 0.56),
    (2, 0.66, 0.34, 7, 0.50),
    (2, 1.0, 0.66, 9, 0.58),
    (2, 1.66, 0.34, 12, 0.54),
    (2, 2.0, 1.25, 11, 0.56),
    // Bar 3 (G13): cheeky turnaround tag
    (3, 0.0, 0.66, 9, 0.54),
    (3, 0.66, 0.34, 7, 0.50),
    (3, 1.0, 1.5, 5, 0.52),
    (3, 3.0, 0.66, 4, 0.50),
    // Bar 4 (Cmaj9): hook returns with sunny optimism
    (4, 0.0, 0.66, 7, 0.58),
    (4, 0.66, 0.34, 9, 0.52),
    (4, 1.0, 1.0, 12, 0.62),
    (4, 2.0, 0.66, 16, 0.64),
    (4, 2.66, 1.0, 14, 0.58),
    // Bar 5 (A9): bright chromatic sparkle
    (5, 0.66, 0.34, 13, 0.56),
    (5, 1.0, 1.0, 11, 0.58),
    (5, 2.0, 1.5, 9, 0.54),
    // Bar 6 (Dm9): smooth jazzy descent
    (6, 0.0, 0.66, 12, 0.58),
    (6, 0.66, 0.34, 11, 0.52),
    (6, 1.0, 0.66, 9, 0.56),
    (6, 1.66, 0.34, 7, 0.50),
    (6, 2.0, 1.25, 5, 0.54),
    // Bar 7 (G13 -> C): joyful landing
    (7, 0.0, 1.0, 4, 0.54),
    (7, 1.0, 0.66, 2, 0.52),
    (7, 1.66, 2.0, 0, 0.60),
];

const MENU2_MEL_B: &[MelEvent] = &[
    // Bar 0 (Fmaj9): lyrical bridge lift
    (0, 0.0, 1.5, 12, 0.58),
    (0, 1.66, 0.34, 11, 0.52),
    (0, 2.0, 1.5, 9, 0.56),
    // Bar 1 (Em9): warm smooth answer
    (1, 0.0, 1.0, 11, 0.56),
    (1, 1.0, 1.0, 14, 0.60),
    (1, 2.0, 1.5, 11, 0.54),
    // Bar 2 (A9): swinging bluesy sparkle
    (2, 0.0, 0.66, 12, 0.56),
    (2, 0.66, 0.34, 13, 0.58),
    (2, 1.0, 1.0, 16, 0.62),
    (2, 2.0, 1.5, 13, 0.56),
    // Bar 3 (Dm9): warm settle
    (3, 0.0, 1.5, 12, 0.58),
    (3, 1.66, 0.34, 9, 0.52),
    (3, 2.0, 1.5, 7, 0.54),
    // Bar 4 (Fmaj9): joyful echo
    (4, 0.0, 1.0, 9, 0.56),
    (4, 1.0, 1.0, 12, 0.58),
    (4, 2.0, 1.5, 16, 0.62),
    // Bar 5 (Fm6): lush minor-IV daydream!
    (5, 0.0, 1.5, 14, 0.58),
    (5, 1.66, 0.34, 12, 0.54),
    (5, 2.0, 1.5, 8, 0.56),
    // Bar 6 (Em9 -> A9)
    (6, 0.0, 1.0, 7, 0.54),
    (6, 1.0, 1.0, 11, 0.56),
    (6, 2.0, 1.5, 13, 0.58),
    // Bar 7 (G9sus4): buoyant setup back to A
    (7, 0.0, 1.5, 12, 0.56),
    (7, 1.5, 2.0, 7, 0.54),
];

const MENU2_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 11, 0.48),
    (0, 2.0, 1.5, 9, 0.46),
    (1, 0.0, 2.5, 7, 0.48),
    (2, 0.0, 1.5, 9, 0.48),
    (2, 1.5, 1.5, 12, 0.50),
    (3, 0.0, 2.5, 11, 0.48),
    (4, 0.0, 2.0, 9, 0.48),
    (4, 2.0, 1.5, 7, 0.45),
    (5, 0.0, 2.5, 5, 0.48),
    (6, 0.0, 1.5, 4, 0.46),
    (6, 1.5, 1.5, 7, 0.48),
    (7, 0.0, 3.0, 9, 0.50),
];

// --- MENU 3: "Garden Promenade" (G major, 114 BPM Breezy Bossa-Lounge, 88 bars = 185.3 s) ------------------
const MENU3_MEL_A: &[MelEvent] = &[
    // Bar 0 (Gmaj9): airy Jobim guitar/flute motif
    (0, 0.0, 1.0, 11, 0.56),
    (0, 1.0, 0.5, 9, 0.50),
    (0, 1.5, 1.0, 7, 0.56),
    (0, 2.5, 0.75, 4, 0.52),
    (0, 3.25, 0.75, 7, 0.54),
    // Bar 1 (E9): sunny chromatic charm
    (1, 0.5, 0.75, 8, 0.56),
    (1, 1.25, 0.75, 11, 0.54),
    (1, 2.0, 1.5, 9, 0.56),
    // Bar 2 (Am9): mellow stepping stones
    (2, 0.0, 0.75, 7, 0.54),
    (2, 0.75, 0.75, 9, 0.52),
    (2, 1.5, 1.0, 12, 0.58),
    (2, 2.5, 1.25, 11, 0.54),
    // Bar 3 (D13): floating breeze
    (3, 0.5, 1.0, 9, 0.54),
    (3, 1.5, 0.75, 7, 0.50),
    (3, 2.25, 1.25, 4, 0.52),
    // Bar 4 (Gmaj9): motif answers higher
    (4, 0.0, 1.0, 11, 0.58),
    (4, 1.0, 0.5, 14, 0.56),
    (4, 1.5, 1.0, 16, 0.62),
    (4, 2.5, 0.75, 14, 0.56),
    (4, 3.25, 0.75, 11, 0.54),
    // Bar 5 (Bm9): lush iii-chord color
    (5, 0.5, 1.0, 12, 0.56),
    (5, 1.5, 0.75, 11, 0.52),
    (5, 2.25, 1.25, 9, 0.54),
    // Bar 6 (Am9): gentle cascade home
    (6, 0.0, 0.75, 7, 0.54),
    (6, 0.75, 0.75, 9, 0.52),
    (6, 1.5, 1.0, 5, 0.54),
    (6, 2.5, 1.0, 4, 0.52),
    // Bar 7 (D13 -> G): warm cadence
    (7, 0.0, 1.0, 2, 0.54),
    (7, 1.0, 2.5, 0, 0.58),
];

const MENU3_MEL_B: &[MelEvent] = &[
    (0, 0.0, 1.5, 12, 0.58),
    (0, 1.5, 0.75, 11, 0.52),
    (0, 2.25, 1.5, 9, 0.56),
    (1, 0.0, 1.25, 11, 0.56),
    (1, 1.25, 0.75, 14, 0.58),
    (1, 2.0, 1.5, 12, 0.56),
    (2, 0.0, 1.5, 11, 0.56),
    (2, 1.5, 0.75, 9, 0.52),
    (2, 2.25, 1.5, 7, 0.54),
    (3, 0.5, 1.0, 8, 0.54),
    (3, 1.5, 2.0, 11, 0.58),
    (4, 0.0, 1.25, 12, 0.58),
    (4, 1.25, 0.75, 14, 0.56),
    (4, 2.0, 1.5, 16, 0.60),
    (5, 0.0, 1.5, 14, 0.58),
    (5, 1.5, 2.0, 11, 0.54),
    (6, 0.0, 1.0, 9, 0.54),
    (6, 1.0, 1.0, 12, 0.56),
    (6, 2.0, 1.5, 11, 0.54),
    (7, 0.0, 1.5, 9, 0.54),
    (7, 1.5, 2.0, 7, 0.52),
];

const MENU3_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 7, 0.48),
    (0, 2.0, 1.5, 11, 0.50),
    (1, 0.0, 2.5, 9, 0.48),
    (2, 0.0, 1.5, 7, 0.46),
    (2, 1.5, 1.5, 4, 0.46),
    (3, 0.0, 2.5, 2, 0.48),
    (4, 0.0, 1.5, 4, 0.48),
    (4, 1.5, 1.5, 7, 0.50),
    (5, 0.0, 2.5, 11, 0.50),
    (6, 0.0, 1.5, 9, 0.48),
    (6, 1.5, 1.5, 7, 0.46),
    (7, 0.0, 3.0, 4, 0.48),
];

// --- BUY 1: "Mid-Century Living" (Bb major, 108 BPM Cozy 50s Lounge Swing, 80 bars = 177.8 s) --------------
const BUY1_MEL_A: &[MelEvent] = &[
    // Bar 0 (Bbmaj9): classic relaxed 50s department-store lounge theme!
    (0, 0.0, 1.0, 7, 0.56),
    (0, 1.0, 0.66, 9, 0.52),
    (0, 1.66, 0.34, 11, 0.50),
    (0, 2.0, 1.5, 14, 0.60),
    // Bar 1 (Gm9): cozy sighing drop
    (1, 0.0, 1.0, 12, 0.56),
    (1, 1.0, 0.66, 10, 0.52),
    (1, 1.66, 0.34, 9, 0.48),
    (1, 2.0, 1.5, 7, 0.54),
    // Bar 2 (Cm9): jaunty strolling phrase
    (2, 0.0, 0.66, 5, 0.54),
    (2, 0.66, 0.34, 7, 0.50),
    (2, 1.0, 1.0, 9, 0.56),
    (2, 2.0, 0.66, 12, 0.58),
    (2, 2.66, 1.0, 10, 0.54),
    // Bar 3 (F13): warm inviting cadence
    (3, 0.66, 0.34, 9, 0.50),
    (3, 1.0, 1.0, 7, 0.54),
    (3, 2.0, 1.5, 4, 0.52),
    // Bar 4 (Bbmaj69): second half smiles brighter
    (4, 0.0, 1.0, 7, 0.56),
    (4, 1.0, 0.66, 9, 0.54),
    (4, 1.66, 0.34, 12, 0.54),
    (4, 2.0, 1.5, 16, 0.62),
    // Bar 5 (G9): retro 50s chromatic charm
    (5, 0.0, 1.0, 14, 0.58),
    (5, 1.0, 0.66, 13, 0.54),
    (5, 1.66, 0.34, 12, 0.52),
    (5, 2.0, 1.5, 11, 0.56),
    // Bar 6 (Cm9): gentle staircase home
    (6, 0.0, 0.66, 10, 0.56),
    (6, 0.66, 0.34, 9, 0.52),
    (6, 1.0, 1.0, 7, 0.54),
    (6, 2.0, 1.5, 5, 0.52),
    // Bar 7 (F13 -> Bb): cozy home landing
    (7, 0.0, 1.0, 4, 0.54),
    (7, 1.0, 0.66, 2, 0.50),
    (7, 1.66, 2.0, 0, 0.58),
];

const BUY1_MEL_B: &[MelEvent] = &[
    // Bar 0 (Ebmaj9): warm nostalgic IVmaj7 lift
    (0, 0.0, 1.5, 12, 0.58),
    (0, 1.66, 0.34, 14, 0.56),
    (0, 2.0, 1.75, 16, 0.60),
    // Bar 1 (Ab9): buttery backdoor dominant!
    (1, 0.0, 1.5, 14, 0.58),
    (1, 1.66, 0.34, 12, 0.54),
    (1, 2.0, 1.75, 10, 0.56),
    // Bar 2 (Dm9): velvet lounge warmth
    (2, 0.0, 1.0, 9, 0.54),
    (2, 1.0, 1.0, 11, 0.56),
    (2, 2.0, 1.75, 14, 0.58),
    // Bar 3 (G9): sly chromatic turn
    (3, 0.0, 1.0, 13, 0.56),
    (3, 1.0, 1.0, 11, 0.54),
    (3, 2.0, 1.75, 9, 0.56),
    // Bar 4 (Cm9): cozy melody bloom
    (4, 0.0, 1.5, 10, 0.56),
    (4, 1.66, 0.34, 12, 0.54),
    (4, 2.0, 1.75, 14, 0.58),
    // Bar 5 (F13): breezy reply
    (5, 0.0, 1.5, 12, 0.56),
    (5, 1.66, 0.34, 11, 0.52),
    (5, 2.0, 1.75, 9, 0.54),
    // Bar 6 (Dm9 -> Gm9)
    (6, 0.0, 1.0, 7, 0.54),
    (6, 1.0, 1.0, 10, 0.56),
    (6, 2.0, 1.5, 12, 0.56),
    // Bar 7 (F9sus4): warm lingering setup
    (7, 0.0, 1.5, 10, 0.54),
    (7, 1.5, 2.0, 7, 0.52),
];

const BUY1_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 9, 0.48),
    (0, 2.0, 1.5, 7, 0.46),
    (1, 0.0, 2.5, 4, 0.48),
    (2, 0.0, 1.5, 5, 0.46),
    (2, 1.5, 1.5, 9, 0.50),
    (3, 0.0, 2.5, 7, 0.48),
    (4, 0.0, 2.0, 11, 0.50),
    (4, 2.0, 1.5, 9, 0.46),
    (5, 0.0, 2.5, 7, 0.48),
    (6, 0.0, 1.5, 5, 0.46),
    (6, 1.5, 1.5, 4, 0.46),
    (7, 0.0, 3.0, 7, 0.48),
];

// --- BUY 2: "Catalog Afternoon" (Eb major, 104 BPM Sunlit Lounge Bossa, 80 bars = 184.6 s) -----------------
const BUY2_MEL_A: &[MelEvent] = &[
    // Bar 0 (Ebmaj9): velvety sunlit bossa melody
    (0, 0.0, 1.25, 11, 0.56),
    (0, 1.25, 0.75, 9, 0.50),
    (0, 2.0, 1.0, 7, 0.54),
    (0, 3.0, 0.75, 4, 0.50),
    // Bar 1 (Cm9): warm nostalgic curve
    (1, 0.5, 1.0, 7, 0.54),
    (1, 1.5, 0.75, 10, 0.56),
    (1, 2.25, 1.5, 9, 0.54),
    // Bar 2 (Fm9): sweet rising step
    (2, 0.0, 0.75, 5, 0.52),
    (2, 0.75, 0.75, 7, 0.52),
    (2, 1.5, 1.25, 12, 0.58),
    (2, 2.75, 1.0, 10, 0.54),
    // Bar 3 (Bb13): relaxed afternoon sigh
    (3, 0.5, 1.0, 9, 0.54),
    (3, 1.5, 0.75, 7, 0.50),
    (3, 2.25, 1.5, 4, 0.52),
    // Bar 4 (Ebmaj9): graceful bloom upward
    (4, 0.0, 1.0, 7, 0.56),
    (4, 1.0, 0.75, 11, 0.56),
    (4, 1.75, 1.25, 14, 0.60),
    (4, 3.0, 0.75, 12, 0.54),
    // Bar 5 (C9): warm sunny twist
    (5, 0.5, 1.0, 11, 0.56),
    (5, 1.5, 0.75, 9, 0.52),
    (5, 2.25, 1.5, 7, 0.54),
    // Bar 6 (Fm9): tender resolution prep
    (6, 0.0, 0.75, 8, 0.54),
    (6, 0.75, 0.75, 7, 0.50),
    (6, 1.5, 1.0, 5, 0.54),
    (6, 2.5, 1.25, 4, 0.52),
    // Bar 7 (Bb13 -> Eb): gentle tonic rest
    (7, 0.0, 1.0, 2, 0.52),
    (7, 1.0, 2.5, 0, 0.58),
];

const BUY2_MEL_B: &[MelEvent] = &[
    (0, 0.0, 1.5, 12, 0.58),
    (0, 1.5, 1.0, 14, 0.56),
    (0, 2.5, 1.25, 16, 0.60),
    (1, 0.0, 1.5, 15, 0.58),
    (1, 1.5, 2.0, 12, 0.56),
    (2, 0.0, 1.5, 11, 0.56),
    (2, 1.5, 1.0, 14, 0.58),
    (2, 2.5, 1.25, 11, 0.54),
    (3, 0.0, 1.5, 9, 0.54),
    (3, 1.5, 2.0, 7, 0.52),
    (4, 0.0, 1.25, 8, 0.54),
    (4, 1.25, 0.75, 10, 0.54),
    (4, 2.0, 1.75, 12, 0.58),
    (5, 0.0, 1.5, 11, 0.56),
    (5, 1.5, 2.0, 9, 0.54),
    (6, 0.0, 1.0, 7, 0.54),
    (6, 1.0, 1.0, 9, 0.54),
    (6, 2.0, 1.5, 12, 0.56),
    (7, 0.0, 1.5, 10, 0.54),
    (7, 1.5, 2.0, 7, 0.52),
];

const BUY2_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 11, 0.48),
    (0, 2.0, 1.5, 9, 0.46),
    (1, 0.0, 2.5, 7, 0.48),
    (2, 0.0, 1.5, 5, 0.46),
    (2, 1.5, 1.5, 8, 0.48),
    (3, 0.0, 2.5, 7, 0.48),
    (4, 0.0, 2.0, 4, 0.46),
    (4, 2.0, 1.5, 7, 0.48),
    (5, 0.0, 2.5, 9, 0.48),
    (6, 0.0, 1.5, 7, 0.46),
    (6, 1.5, 1.5, 4, 0.46),
    (7, 0.0, 3.0, 2, 0.46),
];

// --- BUY 3: "Showroom Stroll" (F major, 112 BPM Perky 60s Boutique Lounge, 80 bars = 171.4 -> 108 BPM = 177.8 s)
const BUY3_MEL_A: &[MelEvent] = &[
    // Bar 0 (Fmaj69): cheeky, charming 60s vibes+piano melody!
    (0, 0.0, 0.66, 9, 0.58),
    (0, 0.66, 0.34, 11, 0.52),
    (0, 1.0, 0.66, 12, 0.58),
    (0, 1.66, 0.34, 14, 0.54),
    (0, 2.0, 1.5, 12, 0.56),
    // Bar 1 (D9): playful chromatic wink
    (1, 0.0, 0.66, 11, 0.54),
    (1, 0.66, 0.34, 9, 0.50),
    (1, 1.0, 1.0, 6, 0.54),
    (1, 2.0, 1.5, 9, 0.56),
    // Bar 2 (Gm9): lighthearted swing step
    (2, 0.0, 0.66, 10, 0.56),
    (2, 0.66, 0.34, 9, 0.52),
    (2, 1.0, 1.0, 7, 0.56),
    (2, 2.0, 0.66, 5, 0.52),
    (2, 2.66, 1.0, 7, 0.54),
    // Bar 3 (C13): breezy question
    (3, 0.66, 0.34, 9, 0.52),
    (3, 1.0, 1.0, 11, 0.56),
    (3, 2.0, 1.5, 7, 0.54),
    // Bar 4 (Fmaj9): motif leaps cheerfully
    (4, 0.0, 0.66, 9, 0.58),
    (4, 0.66, 0.34, 12, 0.54),
    (4, 1.0, 1.0, 16, 0.62),
    (4, 2.0, 0.66, 14, 0.58),
    (4, 2.66, 1.0, 12, 0.56),
    // Bar 5 (D9): warm vintage turnaround
    (5, 0.66, 0.34, 11, 0.54),
    (5, 1.0, 1.0, 12, 0.56),
    (5, 2.0, 1.5, 9, 0.54),
    // Bar 6 (Gm9): graceful cascade
    (6, 0.0, 0.66, 10, 0.56),
    (6, 0.66, 0.34, 9, 0.52),
    (6, 1.0, 0.66, 7, 0.54),
    (6, 1.66, 0.34, 5, 0.50),
    (6, 2.0, 1.25, 4, 0.54),
    // Bar 7 (C13 -> F): tidy charming finish
    (7, 0.0, 1.0, 2, 0.54),
    (7, 1.0, 2.5, 0, 0.58),
];

const BUY3_MEL_B: &[MelEvent] = &[
    (0, 0.0, 1.5, 14, 0.58),
    (0, 1.66, 0.34, 12, 0.54),
    (0, 2.0, 1.5, 9, 0.56),
    (1, 0.0, 1.0, 11, 0.56),
    (1, 1.0, 1.0, 12, 0.58),
    (1, 2.0, 1.5, 14, 0.58),
    (2, 0.0, 1.5, 12, 0.56),
    (2, 1.66, 0.34, 10, 0.52),
    (2, 2.0, 1.5, 7, 0.54),
    (3, 0.0, 1.0, 9, 0.54),
    (3, 1.0, 1.0, 10, 0.56),
    (3, 2.0, 1.5, 12, 0.58),
    (4, 0.0, 1.5, 14, 0.58),
    (4, 1.66, 0.34, 16, 0.60),
    (4, 2.0, 1.5, 12, 0.56),
    (5, 0.0, 1.5, 11, 0.56),
    (5, 1.66, 0.34, 9, 0.52),
    (5, 2.0, 1.5, 7, 0.54),
    (6, 0.0, 1.0, 5, 0.54),
    (6, 1.0, 1.0, 9, 0.56),
    (6, 2.0, 1.5, 12, 0.58),
    (7, 0.0, 1.5, 10, 0.54),
    (7, 1.5, 2.0, 7, 0.52),
];

const BUY3_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 9, 0.48),
    (0, 2.0, 1.5, 7, 0.46),
    (1, 0.0, 2.5, 4, 0.48),
    (2, 0.0, 1.5, 7, 0.48),
    (2, 1.5, 1.5, 10, 0.50),
    (3, 0.0, 2.5, 9, 0.48),
    (4, 0.0, 2.0, 7, 0.48),
    (4, 2.0, 1.5, 5, 0.46),
    (5, 0.0, 2.5, 4, 0.48),
    (6, 0.0, 1.5, 2, 0.46),
    (6, 1.5, 1.5, 4, 0.46),
    (7, 0.0, 3.0, 7, 0.48),
];

// --- BUILD 1: "Blueprints at Dusk" (Eb major, 92 BPM Nostalgic Sims 1 Piano Ballad, 72 bars = 187.8 s) -----
const BUILD1_MEL_A: &[MelEvent] = &[
    // Bar 0 (Ebmaj9): iconic, wistful, singing Jerry Martin solo piano melody!
    (0, 0.0, 1.5, 7, 0.54),
    (0, 1.5, 0.5, 9, 0.46),
    (0, 2.0, 1.75, 11, 0.58),
    // Bar 1 (Gm9): tender arch & sigh
    (1, 0.0, 1.0, 14, 0.60),
    (1, 1.0, 0.5, 12, 0.52),
    (1, 1.5, 0.5, 11, 0.48),
    (1, 2.0, 1.75, 9, 0.54),
    // Bar 2 (Abmaj9): warm heartfelt bloom on IVmaj9
    (2, 0.0, 1.5, 7, 0.54),
    (2, 1.5, 0.5, 8, 0.48),
    (2, 2.0, 1.0, 12, 0.58),
    (2, 3.0, 0.75, 11, 0.52),
    // Bar 3 (Bb9sus4): open breathing pause
    (3, 0.0, 2.25, 9, 0.54),
    (3, 2.5, 1.25, 7, 0.48),
    // Bar 4 (Ebmaj9): returns with gentle yearning higher
    (4, 0.0, 1.5, 7, 0.54),
    (4, 1.5, 0.5, 11, 0.50),
    (4, 2.0, 1.75, 14, 0.60),
    // Bar 5 (Cm9): poignant relative-minor glow
    (5, 0.0, 1.0, 16, 0.62),
    (5, 1.0, 0.5, 14, 0.54),
    (5, 1.5, 0.5, 12, 0.50),
    (5, 2.0, 1.75, 10, 0.56),
    // Bar 6 (Fm9): tender stepwise descent
    (6, 0.0, 1.5, 8, 0.54),
    (6, 1.5, 0.5, 7, 0.48),
    (6, 2.0, 1.5, 5, 0.52),
    // Bar 7 (Bb9sus4 -> Eb): warm comforting home resolution
    (7, 0.0, 1.5, 2, 0.50),
    (7, 1.5, 2.25, 0, 0.56),
];

const BUILD1_MEL_B: &[MelEvent] = &[
    // Bar 0 (Abmaj9): soaring warm sax / strings bridge
    (0, 0.0, 2.0, 12, 0.58),
    (0, 2.0, 1.0, 14, 0.56),
    (0, 3.0, 0.75, 16, 0.60),
    // Bar 1 (Abm6): deeply nostalgic iv6 heartbreak-warmth!
    (1, 0.0, 2.0, 15, 0.58),
    (1, 2.0, 1.75, 12, 0.56),
    // Bar 2 (Gm9): soft velvet landing
    (2, 0.0, 1.5, 14, 0.58),
    (2, 1.5, 0.5, 12, 0.52),
    (2, 2.0, 1.75, 11, 0.56),
    // Bar 3 (C9): glowing secondary dominant
    (3, 0.0, 1.5, 9, 0.54),
    (3, 1.5, 0.5, 11, 0.52),
    (3, 2.0, 1.75, 12, 0.58),
    // Bar 4 (Fm9): singing lyrical crest
    (4, 0.0, 1.5, 10, 0.56),
    (4, 1.5, 0.5, 12, 0.54),
    (4, 2.0, 1.75, 15, 0.60),
    // Bar 5 (Bb13): warm descent
    (5, 0.0, 1.5, 14, 0.58),
    (5, 1.5, 0.5, 12, 0.52),
    (5, 2.0, 1.75, 9, 0.54),
    // Bar 6 (Gm9 -> Cm9)
    (6, 0.0, 1.5, 11, 0.54),
    (6, 1.5, 0.5, 12, 0.52),
    (6, 2.0, 1.75, 14, 0.56),
    // Bar 7 (Bb9sus4): quiet breath before returning home
    (7, 0.0, 2.0, 10, 0.52),
    (7, 2.0, 1.75, 7, 0.48),
];

const BUILD1_MEL_D: &[MelEvent] = &[
    // Intimate hushed solo piano reflection
    (0, 0.0, 2.0, 11, 0.46),
    (0, 2.0, 1.75, 9, 0.42),
    (1, 0.0, 3.0, 7, 0.46),
    (2, 0.0, 1.5, 8, 0.44),
    (2, 1.5, 0.5, 10, 0.42),
    (2, 2.0, 1.75, 12, 0.48),
    (3, 0.0, 3.0, 9, 0.46),
    (4, 0.0, 1.5, 14, 0.48),
    (4, 1.5, 0.5, 12, 0.44),
    (4, 2.0, 1.75, 11, 0.46),
    (5, 0.0, 3.0, 7, 0.46),
    (6, 0.0, 1.5, 5, 0.44),
    (6, 1.5, 2.0, 7, 0.46),
    (7, 0.0, 3.25, 9, 0.48),
];

// --- BUILD 2: "Sunroom Waltz" (D major, 88 BPM 3/4 Bill Evans / Sims Jazz Waltz, 88 bars = 180.0 s) --------
const BUILD2_MEL_A: &[MelEvent] = &[
    // Bar 0 (Dmaj9): graceful 3/4 waltz theme
    (0, 0.0, 1.5, 11, 0.56),
    (0, 1.5, 0.5, 12, 0.48),
    (0, 2.0, 0.9, 14, 0.58),
    // Bar 1 (Bm9): bittersweet descending sigh
    (1, 0.0, 1.5, 11, 0.54),
    (1, 1.5, 0.5, 9, 0.48),
    (1, 2.0, 0.9, 7, 0.52),
    // Bar 2 (Gmaj9): sunlit sway
    (2, 0.0, 2.0, 9, 0.56),
    (2, 2.0, 0.9, 11, 0.52),
    // Bar 3 (A9sus4): gentle float
    (3, 0.0, 2.5, 7, 0.52),
    // Bar 4 (Dmaj9): lifts tenderly
    (4, 0.0, 1.5, 11, 0.56),
    (4, 1.5, 0.5, 14, 0.54),
    (4, 2.0, 0.9, 16, 0.60),
    // Bar 5 (F#m9): poignant upper color
    (5, 0.0, 1.5, 14, 0.58),
    (5, 1.5, 0.5, 12, 0.50),
    (5, 2.0, 0.9, 11, 0.54),
    // Bar 6 (Em9): graceful waltz step home
    (6, 0.0, 1.0, 9, 0.54),
    (6, 1.0, 1.0, 7, 0.50),
    (6, 2.0, 0.9, 4, 0.50),
    // Bar 7 (A13 -> D): gentle landing
    (7, 0.0, 1.0, 2, 0.50),
    (7, 1.0, 1.85, 0, 0.56),
];

const BUILD2_MEL_B: &[MelEvent] = &[
    (0, 0.0, 2.0, 14, 0.58),
    (0, 2.0, 0.9, 16, 0.56),
    (1, 0.0, 2.0, 14, 0.56),
    (1, 2.0, 0.9, 11, 0.52),
    (2, 0.0, 1.5, 12, 0.56),
    (2, 1.5, 0.5, 14, 0.54),
    (2, 2.0, 0.9, 16, 0.58),
    (3, 0.0, 2.5, 13, 0.56),
    (4, 0.0, 1.5, 14, 0.58),
    (4, 1.5, 0.5, 12, 0.52),
    (4, 2.0, 0.9, 11, 0.54),
    (5, 0.0, 2.0, 9, 0.54),
    (5, 2.0, 0.9, 7, 0.50),
    (6, 0.0, 1.5, 9, 0.54),
    (6, 1.5, 0.5, 11, 0.52),
    (6, 2.0, 0.9, 14, 0.56),
    (7, 0.0, 2.5, 9, 0.52),
];

const BUILD2_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.5, 11, 0.46),
    (1, 0.0, 1.5, 9, 0.44),
    (1, 1.5, 1.25, 7, 0.44),
    (2, 0.0, 2.5, 9, 0.46),
    (3, 0.0, 2.5, 4, 0.44),
    (4, 0.0, 1.5, 7, 0.46),
    (4, 1.5, 1.25, 11, 0.48),
    (5, 0.0, 2.5, 9, 0.46),
    (6, 0.0, 1.5, 7, 0.44),
    (6, 1.5, 1.25, 4, 0.44),
    (7, 0.0, 2.5, 2, 0.46),
];

// --- BUILD 3: "Rain on the Porch" (A minor / Dorian glow, 94 BPM Jazz Ballad, 72 bars = 183.8 s) -----------
const BUILD3_MEL_A: &[MelEvent] = &[
    // Bar 0 (Am9): cozy rain-on-windowpane minor-9th melody
    (0, 0.0, 1.5, 7, 0.54),
    (0, 1.5, 0.5, 10, 0.50),
    (0, 2.0, 1.75, 14, 0.58),
    // Bar 1 (D13): sunlit Dorian major-6th shimmer!
    (1, 0.0, 1.0, 12, 0.56),
    (1, 1.0, 0.5, 10, 0.50),
    (1, 1.5, 0.5, 9, 0.50),
    (1, 2.0, 1.75, 7, 0.54),
    // Bar 2 (Gmaj9): warm sunlit break in the clouds
    (2, 0.0, 1.5, 5, 0.52),
    (2, 1.5, 0.5, 7, 0.50),
    (2, 2.0, 1.75, 10, 0.56),
    // Bar 3 (Cmaj9): peaceful exhale
    (3, 0.0, 2.25, 7, 0.54),
    (3, 2.5, 1.25, 5, 0.48),
    // Bar 4 (Fmaj9): heartfelt emotional lift
    (4, 0.0, 1.5, 8, 0.56),
    (4, 1.5, 0.5, 10, 0.52),
    (4, 2.0, 1.75, 12, 0.58),
    // Bar 5 (Bm7b5): bittersweet jazz ballad tension
    (5, 0.0, 1.5, 14, 0.58),
    (5, 1.5, 0.5, 12, 0.52),
    (5, 2.0, 1.75, 10, 0.56),
    // Bar 6 (E9): warm resolving pull
    (6, 0.0, 1.5, 8, 0.54),
    (6, 1.5, 0.5, 7, 0.50),
    (6, 2.0, 1.5, 4, 0.52),
    // Bar 7 (Am9): cozy warm tonic rest
    (7, 0.0, 1.5, 2, 0.50),
    (7, 1.5, 2.25, 0, 0.56),
];

const BUILD3_MEL_B: &[MelEvent] = &[
    // Bar 0 (Cmaj9): warm relative-major sunlight
    (0, 0.0, 2.0, 15, 0.58),
    (0, 2.0, 1.0, 14, 0.56),
    (0, 3.0, 0.75, 12, 0.54),
    // Bar 1 (Fmaj9): rich open glow
    (1, 0.0, 2.0, 14, 0.58),
    (1, 2.0, 1.75, 12, 0.56),
    // Bar 2 (Dm9): reflective turn
    (2, 0.0, 1.5, 10, 0.56),
    (2, 1.5, 0.5, 12, 0.54),
    (2, 2.0, 1.75, 14, 0.58),
    // Bar 3 (G13): warm lift
    (3, 0.0, 1.5, 12, 0.56),
    (3, 1.5, 0.5, 10, 0.52),
    (3, 2.0, 1.75, 9, 0.54),
    // Bar 4 (Cmaj9): gentle climax
    (4, 0.0, 1.5, 10, 0.56),
    (4, 1.5, 0.5, 12, 0.54),
    (4, 2.0, 1.75, 15, 0.60),
    // Bar 5 (Bm7b5): poignant sigh
    (5, 0.0, 1.5, 14, 0.58),
    (5, 1.5, 0.5, 12, 0.52),
    (5, 2.0, 1.75, 10, 0.56),
    // Bar 6 (E9): warm expressive pull back to Am
    (6, 0.0, 1.5, 11, 0.56),
    (6, 1.5, 0.5, 10, 0.52),
    (6, 2.0, 1.75, 8, 0.54),
    // Bar 7 (E9sus4): quiet breath
    (7, 0.0, 2.0, 7, 0.52),
    (7, 2.0, 1.75, 5, 0.48),
];

const BUILD3_MEL_D: &[MelEvent] = &[
    (0, 0.0, 2.0, 10, 0.46),
    (0, 2.0, 1.75, 7, 0.44),
    (1, 0.0, 3.0, 9, 0.46),
    (2, 0.0, 1.5, 7, 0.44),
    (2, 1.5, 2.0, 5, 0.46),
    (3, 0.0, 3.0, 7, 0.46),
    (4, 0.0, 1.5, 12, 0.48),
    (4, 1.5, 2.0, 10, 0.46),
    (5, 0.0, 3.0, 8, 0.46),
    (6, 0.0, 1.5, 7, 0.44),
    (6, 1.5, 2.0, 4, 0.46),
    (7, 0.0, 3.25, 2, 0.46),
];

// Full ~3-minute forms (every chapter is 8 bars):
const FORM_11: &[Chapter] = &[
    Chapter::Intro,      // 0..8
    Chapter::ThemeA1,    // 8..16
    Chapter::ThemeA2,    // 16..24
    Chapter::BridgeB1,   // 24..32
    Chapter::ThemeA3,    // 32..40
    Chapter::SoloC1,     // 40..48
    Chapter::SoloC2,     // 48..56
    Chapter::BreakdownD, // 56..64
    Chapter::BridgeB2,   // 64..72
    Chapter::FinaleA4,   // 72..80
    Chapter::Coda,       // 80..88
];

const FORM_10: &[Chapter] = &[
    Chapter::Intro,      // 0..8
    Chapter::ThemeA1,    // 8..16
    Chapter::ThemeA2,    // 16..24
    Chapter::BridgeB1,   // 24..32
    Chapter::ThemeA3,    // 32..40
    Chapter::SoloC1,     // 40..48
    Chapter::SoloC2,     // 48..56
    Chapter::BreakdownD, // 56..64
    Chapter::FinaleA4,   // 64..72
    Chapter::Coda,       // 72..80
];

const FORM_9: &[Chapter] = &[
    Chapter::Intro,      // 0..8
    Chapter::ThemeA1,    // 8..16
    Chapter::ThemeA2,    // 16..24
    Chapter::BridgeB1,   // 24..32
    Chapter::SoloC1,     // 32..40
    Chapter::SoloC2,     // 40..48
    Chapter::BreakdownD, // 48..56
    Chapter::FinaleA4,   // 56..64
    Chapter::Coda,       // 64..72
];

fn blueprint(style: Style, seed: u32) -> Blueprint {
    let pick = ((seed.saturating_sub(1)) % 3) as usize;
    match style {
        Style::Menu => match pick {
            // Menu 1: Warm golden-hour acoustic ballad in G major (92 BPM, 72 bars = 187.8 s).
            0 => Blueprint {
                bpm: 92.0,
                meter: 4,
                key: 55,
                minor: false,
                groove: Groove::Ballad,
                comp_voice: Voice::Nylon,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Flute,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(3, 5, Quality::Min6),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj69),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: GOLDEN1_MEL_A,
                melody_b: GOLDEN1_MEL_B,
                melody_d: GOLDEN1_MEL_D,
                form: FORM_9,
            },
            // Menu 2: Luminous twilight acoustic waltz in A major (88 BPM, 3/4, 88 bars = 180.0 s).
            1 => Blueprint {
                bpm: 88.0,
                meter: 3,
                key: 57,
                minor: false,
                groove: Groove::Waltz,
                comp_voice: Voice::Nylon,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Flute,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(3, 5, Quality::Min6),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj69),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: GOLDEN2_MEL_A,
                melody_b: GOLDEN2_MEL_B,
                melody_d: GOLDEN2_MEL_D,
                form: FORM_11,
            },
            // Menu 3: Serene Rhodes & piano evening ballad in F major (90 BPM, 72 bars = 192.0 s).
            _ => Blueprint {
                bpm: 90.0,
                meter: 4,
                key: 53,
                minor: false,
                groove: Groove::Ballad,
                comp_voice: Voice::Rhodes,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Nylon,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Dom13),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(3, 5, Quality::Min6),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj69),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: GOLDEN3_MEL_A,
                melody_b: GOLDEN3_MEL_B,
                melody_d: GOLDEN3_MEL_D,
                form: FORM_9,
            },
        },
        Style::Neighbourhood => match pick {
            // Neighbourhood 1: Sunny Brazilian bossa-pop in F major (116 BPM, 88 bars = 182.1 s).
            0 => Blueprint {
                bpm: 116.0,
                meter: 4,
                key: 53,
                minor: false,
                groove: Groove::Bossa,
                comp_voice: Voice::Nylon,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Flute,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),  // Fmaj9
                    jc(1, 2, Quality::Dom13), // G13
                    jc(1, 2, Quality::Min9),  // Gm9
                    jc(4, 7, Quality::Dom13), // C13
                    jc(0, 0, Quality::Maj9),  // Fmaj9
                    jc(5, 9, Quality::Dom9),  // D9
                    jc(1, 2, Quality::Min9),  // Gm9
                    jc(4, 7, Quality::Dom13), // C13
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9), // Bbmaj9
                    jc(3, 5, Quality::Min6), // Bbm6
                    jc(2, 4, Quality::Min9), // Am9
                    jc(5, 9, Quality::Dom9), // D9
                    jc(1, 2, Quality::Min9), // Gm9
                    jc(4, 7, Quality::Dom13),
                    jc(2, 4, Quality::Min9),
                    jc(4, 7, Quality::Sus9), // C9sus4
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: MENU1_MEL_A,
                melody_b: MENU1_MEL_B,
                melody_d: MENU1_MEL_D,
                form: FORM_11,
            },
            // Menu 2: Upbeat bouncy jazz-pop swing in C major (120 BPM, 88 bars = 176.0 s).
            1 => Blueprint {
                bpm: 120.0,
                meter: 4,
                key: 60,
                minor: false,
                groove: Groove::Swing,
                comp_voice: Voice::Rhodes,
                lead_primary: Voice::Flute,
                lead_secondary: Voice::Piano,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(3, 5, Quality::Min6),
                    jc(2, 4, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: MENU2_MEL_A,
                melody_b: MENU2_MEL_B,
                melody_d: MENU2_MEL_D,
                form: FORM_11,
            },
            // Menu 3: Breezy suburban bossa-lounge in G major (114 BPM, 88 bars = 185.3 s).
            _ => Blueprint {
                bpm: 114.0,
                meter: 4,
                key: 55,
                minor: false,
                groove: Groove::Bossa,
                comp_voice: Voice::Nylon,
                lead_primary: Voice::Nylon,
                lead_secondary: Voice::Flute,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(3, 5, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: MENU3_MEL_A,
                melody_b: MENU3_MEL_B,
                melody_d: MENU3_MEL_D,
                form: FORM_11,
            },
        },
        Style::Buy => match pick {
            // Buy 1: Cozy 50s boutique lounge swing in Bb major (108 BPM, 80 bars = 177.8 s).
            0 => Blueprint {
                bpm: 108.0,
                meter: 4,
                key: 58,
                minor: false,
                groove: Groove::Swing,
                comp_voice: Voice::Piano,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Vibes,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(6, 10, Quality::Dom9), // Ab9 backdoor
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(2, 4, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: BUY1_MEL_A,
                melody_b: BUY1_MEL_B,
                melody_d: BUY1_MEL_D,
                form: FORM_10,
            },
            // Buy 2: Sunlit bossa-lounge in Eb major (104 BPM, 80 bars = 184.6 s).
            1 => Blueprint {
                bpm: 104.0,
                meter: 4,
                key: 51,
                minor: false,
                groove: Groove::Bossa,
                comp_voice: Voice::Rhodes,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Flute,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(3, 5, Quality::Min6),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(2, 4, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: BUY2_MEL_A,
                melody_b: BUY2_MEL_B,
                melody_d: BUY2_MEL_D,
                form: FORM_10,
            },
            // Buy 3: Perky mid-century showroom swing in F major (108 BPM, 80 bars = 177.8 s).
            _ => Blueprint {
                bpm: 108.0,
                meter: 4,
                key: 53,
                minor: false,
                groove: Groove::Swing,
                comp_voice: Voice::Piano,
                lead_primary: Voice::Vibes,
                lead_secondary: Voice::Piano,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(3, 6, Quality::Dim7), // Bdim7 classic 50s walk-up
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(3, 5, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj69),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: BUY3_MEL_A,
                melody_b: BUY3_MEL_B,
                melody_d: BUY3_MEL_D,
                form: FORM_10,
            },
        },
        // Style::Build
        _ => match pick {
            // Build 1: Nostalgic New Age / jazz piano ballad in Eb major (92 BPM, 72 bars = 187.8 s).
            0 => Blueprint {
                bpm: 92.0,
                meter: 4,
                key: 51,
                minor: false,
                groove: Groove::Ballad,
                comp_voice: Voice::Piano,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Sax,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                b_chords: [
                    jc(3, 5, Quality::Maj9),
                    jc(3, 5, Quality::Min6),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(2, 4, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: BUILD1_MEL_A,
                melody_b: BUILD1_MEL_B,
                melody_d: BUILD1_MEL_D,
                form: FORM_9,
            },
            // Build 2: Cozy bittersweet jazz waltz in D major (88 BPM, 3/4, 88 bars = 180.0 s).
            1 => Blueprint {
                bpm: 88.0,
                meter: 3,
                key: 50,
                minor: false,
                groove: Groove::Waltz,
                comp_voice: Voice::Piano,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Flute,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(0, 0, Quality::Maj9),
                    jc(2, 4, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                ],
                b_chords: [
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(5, 9, Quality::Dom9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Dom13),
                    jc(2, 4, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Maj9),
                    jc(5, 9, Quality::Min9),
                    jc(3, 5, Quality::Maj9),
                    jc(4, 7, Quality::Sus9),
                    jc(2, 4, Quality::Min9),
                    jc(5, 9, Quality::Min9),
                    jc(1, 2, Quality::Min9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: BUILD2_MEL_A,
                melody_b: BUILD2_MEL_B,
                melody_d: BUILD2_MEL_D,
                form: FORM_11,
            },
            // Build 3: Warm late-afternoon reflective A-minor Dorian jazz ballad (94 BPM, 72 bars = 183.8 s).
            _ => Blueprint {
                bpm: 94.0,
                meter: 4,
                key: 57,
                minor: true,
                groove: Groove::Ballad,
                comp_voice: Voice::Piano,
                lead_primary: Voice::Piano,
                lead_secondary: Voice::Sax,
                lead_solo: Voice::Sax,
                a_chords: [
                    jc(0, 0, Quality::Min9),
                    jc(3, 5, Quality::Dom13),
                    jc(6, 10, Quality::Maj9),
                    jc(2, 3, Quality::Maj9),
                    jc(5, 8, Quality::Maj9),
                    jc(1, 2, Quality::HalfDim7),
                    jc(4, 7, Quality::Dom9),
                    jc(0, 0, Quality::Min9),
                ],
                b_chords: [
                    jc(2, 3, Quality::Maj9),
                    jc(5, 8, Quality::Maj9),
                    jc(3, 5, Quality::Min9),
                    jc(6, 10, Quality::Dom13),
                    jc(2, 3, Quality::Maj9),
                    jc(1, 2, Quality::HalfDim7),
                    jc(4, 7, Quality::Dom9),
                    jc(4, 7, Quality::Sus9),
                ],
                d_chords: [
                    jc(0, 0, Quality::Min9),
                    jc(3, 5, Quality::Dom13),
                    jc(5, 8, Quality::Maj9),
                    jc(2, 3, Quality::Maj9),
                    jc(3, 5, Quality::Min9),
                    jc(1, 2, Quality::HalfDim7),
                    jc(4, 7, Quality::Dom9),
                    jc(4, 7, Quality::Sus9),
                ],
                melody_a: BUILD3_MEL_A,
                melody_b: BUILD3_MEL_B,
                melody_d: BUILD3_MEL_D,
                form: FORM_9,
            },
        },
    }
}

/// Fold `midi` into `[low, high]` by octaves, keeping close to `centre`.
fn fold_near(midi: i64, centre: i64, low: i64, high: i64) -> i64 {
    let mut best = midi;
    let mut best_dist = i64::MAX;
    for oct in -4..=4 {
        let m = midi + oct * 12;
        if m >= low && m <= high {
            let d = (m - centre).abs();
            if d < best_dist {
                best = m;
                best_dist = d;
            }
        }
    }
    best
}

/// Smoothly voice-lead the upper 4 chord tones (3, 5, 7, 9/13) near `centre`.
fn voice_lead(key: i64, chord: JazzChord, centre: i64) -> [i64; 4] {
    let ints = chord.quality.intervals();
    let mut tones = [0i64; 4];
    for (i, &iv) in ints[1..5].iter().enumerate() {
        tones[i] = fold_near(key + chord.root + iv, centre, 52, 72);
    }
    tones.sort();
    for i in 1..4 {
        if tones[i] - tones[i - 1] <= 1 && tones[i] + 12 <= 76 {
            tones[i] += 12;
        }
    }
    tones.sort();
    tones
}

/// A swung beat's off-beat eighth moved late, onto the triplet.
fn swing_time(at: f64) -> f64 {
    let beat = at.floor();
    let frac = at - beat;
    if (frac - 0.5).abs() < 0.05 {
        beat + 2.0 / 3.0
    } else {
        at
    }
}

fn voice_range(v: Voice) -> (i64, i64) {
    match v {
        Voice::Sax => (58, 79),
        Voice::Flute => (67, 88),
        Voice::Vibes => (62, 84),
        Voice::Nylon => (60, 81),
        _ => (62, 86),
    }
}

fn voice_pan(v: Voice) -> f64 {
    match v {
        Voice::Sax => -0.14,
        Voice::Flute => 0.16,
        Voice::Vibes => 0.24,
        Voice::Nylon => 0.14,
        Voice::Piano => 0.10,
        _ => 0.0,
    }
}

/// Emit a handcrafted 8-bar melody slice into `notes`, with a level scale and subtle
/// seed variation (only for `seed > 3` so flagship tracks 1..3 play their exact curated melodies).
#[allow(clippy::too_many_arguments)]
fn emit_melody(
    notes: &mut Vec<Note>,
    bp: &Blueprint,
    bar0: usize,
    mel: &[MelEvent],
    voice: Voice,
    level_scale: f64,
    only_bars: std::ops::Range<usize>,
    seed_variant: i64,
) {
    let (low, high) = voice_range(voice);
    let pan = voice_pan(voice);
    for &(b, at, len, semi, lvl) in mel {
        if !only_bars.contains(&b) || at >= bp.meter as f64 {
            continue;
        }
        let mut midi = bp.key + 12 + semi;
        if seed_variant != 0 && b % 2 == 1 && at > 0.0 {
            midi += seed_variant;
        }
        while midi > high {
            midi -= 12;
        }
        while midi < low {
            midi += 12;
        }
        let bar_at = ((bar0 + b) * bp.meter) as f64;
        let max_len = (bp.meter as f64 - at).max(0.25);
        notes.push(Note {
            at: bar_at + at,
            len: len.min(max_len),
            midi,
            voice,
            level: (lvl * level_scale).clamp(0.12, 0.88),
            pan,
        });
    }
}

/// Generate a lyrical, singing, human-phrased 8-bar jazz solo over `chords` (complete with phrase arcs,
/// breathing rests between 2-bar phrases, syncopations, and tasteful chord-tone targets).
fn emit_solo(
    notes: &mut Vec<Note>,
    r: &mut Rng,
    bp: &Blueprint,
    bar0: usize,
    chords: &[JazzChord; 8],
    voice: Voice,
    level_scale: f64,
) {
    let (low, high) = voice_range(voice);
    let pan = voice_pan(voice);
    let scale = if bp.minor { MINOR } else { MAJOR };
    let mut cur = fold_near(bp.key + 19, (low + high) / 2, low + 2, high - 4);

    let rhythm_bank: &[&[(f64, f64, bool, f64)]] = match bp.groove {
        Groove::Bossa => &[
            &[
                (0.5, 0.5, false, 0.46),
                (1.0, 0.75, true, 0.54),
                (1.75, 0.75, false, 0.48),
                (2.5, 1.25, true, 0.58),
            ],
            &[
                (0.0, 0.75, true, 0.54),
                (0.75, 0.75, false, 0.48),
                (1.5, 0.5, false, 0.46),
                (2.0, 1.5, true, 0.56),
            ],
            &[
                (0.5, 1.0, true, 0.54),
                (1.5, 0.75, false, 0.48),
                (2.25, 1.25, true, 0.56),
            ],
        ],
        Groove::Swing => &[
            &[
                (0.0, 0.66, true, 0.56),
                (0.66, 0.34, false, 0.46),
                (1.0, 0.66, true, 0.54),
                (1.66, 0.34, false, 0.48),
                (2.0, 1.25, true, 0.58),
            ],
            &[
                (0.66, 0.34, false, 0.46),
                (1.0, 1.0, true, 0.56),
                (2.0, 0.66, false, 0.48),
                (2.66, 1.0, true, 0.56),
            ],
            &[
                (0.0, 1.0, true, 0.56),
                (1.66, 0.34, false, 0.48),
                (2.0, 0.66, true, 0.54),
                (2.66, 0.34, false, 0.46),
                (3.0, 0.85, true, 0.52),
            ],
        ],
        Groove::Ballad => &[
            &[
                (0.5, 1.0, true, 0.52),
                (1.5, 0.5, false, 0.44),
                (2.0, 1.75, true, 0.56),
            ],
            &[
                (0.0, 1.5, true, 0.54),
                (1.5, 0.5, false, 0.46),
                (2.0, 1.0, true, 0.54),
                (3.0, 0.85, false, 0.46),
            ],
            &[
                (0.0, 1.0, true, 0.52),
                (1.0, 0.5, false, 0.44),
                (1.5, 0.5, false, 0.46),
                (2.0, 1.75, true, 0.58),
            ],
        ],
        Groove::Waltz => &[
            &[
                (0.0, 1.5, true, 0.54),
                (1.5, 0.5, false, 0.46),
                (2.0, 0.9, true, 0.52),
            ],
            &[
                (0.5, 0.5, false, 0.44),
                (1.0, 1.0, true, 0.54),
                (2.0, 0.9, true, 0.52),
            ],
        ],
    };

    for (b, &chord) in chords.iter().enumerate() {
        let bar_at = ((bar0 + b) * bp.meter) as f64;
        let ints = chord.quality.intervals();
        let mut chord_tones = Vec::new();
        for oct in -1..=3 {
            // Favour expressive colour tones (3, 5, 7, 9/13) over bare roots.
            for &iv in &ints[1..5] {
                let m = bp.key + chord.root + iv + oct * 12;
                if m >= low && m <= high {
                    chord_tones.push(m);
                }
            }
        }
        let mut scale_tones = Vec::new();
        for oct in -1..=3 {
            for &iv in &scale {
                let m = bp.key + iv + oct * 12;
                if m >= low && m <= high {
                    scale_tones.push(m);
                }
            }
        }
        chord_tones.sort();
        chord_tones.dedup();
        scale_tones.sort();
        scale_tones.dedup();

        // Shape an expressive 8-bar arch: rises through bars 0..5, breathes gently on bars 3 and 7.
        let phrase_peak = if b < 5 { 1 } else { -1 };
        let pat = rhythm_bank[(r.next() * rhythm_bank.len() as f64).floor() as usize];
        let is_breath_bar = b == 3 || b == 7;
        for (i, &(at, len, is_ct, lvl)) in pat.iter().enumerate() {
            if at >= bp.meter as f64 {
                continue;
            }
            if is_breath_bar && i + 1 == pat.len() && pat.len() >= 3 {
                // Leave natural breathing space at the end of 4-bar sub-phrases.
                continue;
            }
            let dir = if cur > high - 3 {
                -1
            } else if cur < low + 3 {
                1
            } else if r.next() < 0.65 {
                phrase_peak
            } else {
                -phrase_peak
            };
            cur = if is_ct {
                let leap = if i == 0 && r.next() < 0.35 { 4 } else { 2 };
                nearest(cur + dir * leap, &chord_tones)
            } else {
                let idx = scale_tones
                    .iter()
                    .position(|&m| m >= cur)
                    .unwrap_or(scale_tones.len() / 2) as i64;
                scale_tones[(idx + dir).clamp(0, scale_tones.len() as i64 - 1) as usize]
            };
            let note_len = if is_breath_bar && i + 2 == pat.len() {
                (bp.meter as f64 - at).min(len + 0.75)
            } else {
                len.min((bp.meter as f64 - at).max(0.25))
            };
            let arch_dyn = 0.92 + 0.14 * ((b as f64 / 7.0) * std::f64::consts::PI).sin();
            notes.push(Note {
                at: bar_at + at,
                len: note_len,
                midi: cur,
                voice,
                level: (lvl * level_scale * arch_dyn).clamp(0.14, 0.86),
                pan,
            });
        }
    }
}

/// Emit a delicate counter-melody / harmonic sparkle (Vibes or Flute) echoing phrase endings.
fn emit_counter_sparkle(
    notes: &mut Vec<Note>,
    bp: &Blueprint,
    bar0: usize,
    chords: &[JazzChord; 8],
    voice: Voice,
    level: f64,
) {
    let pan = voice_pan(voice);
    for (b, &chord) in chords.iter().enumerate() {
        // Answer every second bar softly so it enriches without cluttering the main lead.
        if b % 2 == 0 {
            continue;
        }
        let bar_at = ((bar0 + b) * bp.meter) as f64;
        let ints = chord.quality.intervals();
        let top = fold_near(bp.key + chord.root + ints[4], 76, 68, 84);
        let third = fold_near(bp.key + chord.root + ints[1], 72, 65, 81);
        let t1 = if bp.meter == 3 { 1.0 } else { 2.0 };
        let t2 = if bp.meter == 3 { 2.0 } else { 3.0 };
        notes.push(Note {
            at: bar_at + t1,
            len: 0.9,
            midi: top,
            voice,
            level,
            pan,
        });
        notes.push(Note {
            at: bar_at + t2,
            len: 0.9,
            midi: third,
            voice,
            level: level * 0.88,
            pan,
        });
    }
}

/// The quiet moods (menu and construction), arranged sparser: softer drums, no vibes sparkle, a later bass.
fn gentle(style: Style) -> bool {
    matches!(style, Style::Menu | Style::Build)
}

fn chapter_texture(ch: Chapter, style: Style) -> Texture {
    let is_gentle = gentle(style);
    match ch {
        Chapter::Intro => Texture {
            bass: 0.72,
            comp: 0.88,
            drums: if is_gentle { 0.0 } else { 0.48 },
            strings: 0.0,
            vibes_pad: 0.0,
        },
        Chapter::ThemeA1 => Texture {
            bass: 0.92,
            comp: 0.92,
            drums: if is_gentle { 0.55 } else { 0.78 },
            strings: 0.0,
            vibes_pad: 0.0,
        },
        Chapter::ThemeA2 => Texture {
            bass: 1.0,
            comp: 1.0,
            drums: if is_gentle { 0.72 } else { 0.95 },
            strings: if is_gentle { 0.52 } else { 0.0 },
            vibes_pad: if is_gentle { 0.0 } else { 0.55 },
        },
        Chapter::BridgeB1 => Texture {
            bass: 1.0,
            comp: 0.98,
            drums: if is_gentle { 0.80 } else { 1.0 },
            strings: if is_gentle { 0.72 } else { 0.42 },
            vibes_pad: if is_gentle { 0.0 } else { 0.62 },
        },
        Chapter::ThemeA3 => Texture {
            bass: 1.0,
            comp: 1.0,
            drums: 0.95,
            strings: 0.35,
            vibes_pad: 0.58,
        },
        Chapter::SoloC1 => Texture {
            bass: 1.04,
            comp: 0.90,
            drums: if is_gentle { 0.78 } else { 1.02 },
            strings: if is_gentle { 0.45 } else { 0.0 },
            vibes_pad: 0.0,
        },
        Chapter::SoloC2 => Texture {
            bass: 1.06,
            comp: 0.96,
            drums: if is_gentle { 0.85 } else { 1.06 },
            strings: if is_gentle { 0.62 } else { 0.36 },
            vibes_pad: if is_gentle { 0.0 } else { 0.50 },
        },
        Chapter::BreakdownD => Texture {
            bass: if is_gentle { 0.55 } else { 0.72 },
            comp: 0.82,
            drums: if is_gentle { 0.0 } else { 0.32 },
            strings: if is_gentle { 0.48 } else { 0.42 },
            vibes_pad: 0.0,
        },
        Chapter::BridgeB2 => Texture {
            bass: 1.02,
            comp: 1.0,
            drums: if is_gentle { 0.82 } else { 1.0 },
            strings: if is_gentle { 0.75 } else { 0.50 },
            vibes_pad: if is_gentle { 0.0 } else { 0.60 },
        },
        Chapter::FinaleA4 => Texture {
            bass: 1.08,
            comp: 1.04,
            drums: if is_gentle { 0.88 } else { 1.06 },
            strings: if is_gentle { 0.82 } else { 0.52 },
            vibes_pad: if is_gentle { 0.0 } else { 0.68 },
        },
        Chapter::Coda => Texture {
            bass: 0.78,
            comp: 0.84,
            drums: if is_gentle { 0.35 } else { 0.52 },
            strings: if is_gentle { 0.58 } else { 0.32 },
            vibes_pad: 0.0,
        },
    }
}

/// The 8-bar sections a piece is in: one per chapter of its form (`score` writes `SECTION_BARS` bars a chapter).
pub(super) fn sections(style: Style, seed: u32) -> usize {
    blueprint(style, seed).form.len()
}

/// Synthesize a full ~3-minute Sims-inspired jazz/bossa/ballad score for `Menu`, `Buy`, or `Build`.
pub(super) fn score(style: Style, seed: u32) -> Score {
    let bp = blueprint(style, seed);
    let mut r = Rng::new(0x7a22 as f64 + seed as f64 * 977.0 + style as u8 as f64 * 131.0);
    // Flagship tracks use seeds 1..=3 verbatim; higher seeds add subtle tasteful melodic variants.
    let seed_variant = if seed <= 3 {
        0
    } else {
        match seed % 3 {
            0 => 2,
            1 => -2,
            _ => 3,
        }
    };

    let mut full_chords: Vec<JazzChord> = Vec::with_capacity(bp.form.len() * SECTION_BARS);
    for &ch in bp.form {
        let block = match ch {
            Chapter::BridgeB1 | Chapter::BridgeB2 => &bp.b_chords,
            Chapter::BreakdownD => &bp.d_chords,
            _ => &bp.a_chords,
        };
        full_chords.extend_from_slice(block);
    }
    let chords: Vec<i64> = full_chords.iter().map(|c| c.step).collect();
    let bars = full_chords.len();
    let mut notes = Vec::with_capacity(bars * 28);

    // 1. Melodic storytelling across all 8-bar chapters.
    for (ci, &ch) in bp.form.iter().enumerate() {
        let bar0 = ci * SECTION_BARS;
        match ch {
            Chapter::Intro => {
                // Bars 0..4 establish the groove; bars 4..8 introduce a warm teaser of the main motif.
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_primary,
                    0.82,
                    4..8,
                    seed_variant,
                );
            }
            Chapter::ThemeA1 => {
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_primary,
                    0.98,
                    0..8,
                    seed_variant,
                );
            }
            Chapter::ThemeA2 => {
                // Trade phrases between primary and secondary lead for vibrant call-and-response!
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_primary,
                    0.96,
                    0..4,
                    seed_variant,
                );
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_secondary,
                    1.0,
                    4..8,
                    seed_variant,
                );
                if !gentle(style) {
                    emit_counter_sparkle(&mut notes, &bp, bar0, &bp.a_chords, Voice::Vibes, 0.28);
                }
            }
            Chapter::BridgeB1 => {
                // Warm velvety sax (or flute in Build waltz) sings the nostalgic bridge!
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_b,
                    bp.lead_solo,
                    1.04,
                    0..8,
                    seed_variant,
                );
                if style == Style::Buy {
                    emit_counter_sparkle(&mut notes, &bp, bar0, &bp.b_chords, Voice::Vibes, 0.24);
                }
            }
            Chapter::ThemeA3 => {
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_secondary,
                    1.0,
                    0..8,
                    seed_variant,
                );
                emit_counter_sparkle(&mut notes, &bp, bar0, &bp.a_chords, bp.lead_primary, 0.28);
            }
            Chapter::SoloC1 => {
                // Improvisational solo on primary lead (Piano / Vibes / Nylon / Flute).
                emit_solo(
                    &mut notes,
                    &mut r,
                    &bp,
                    bar0,
                    &bp.a_chords,
                    bp.lead_primary,
                    0.98,
                );
            }
            Chapter::SoloC2 => {
                // Expressive feature solo on velvety Saxophone!
                emit_solo(
                    &mut notes,
                    &mut r,
                    &bp,
                    bar0,
                    &bp.a_chords,
                    bp.lead_solo,
                    1.04,
                );
            }
            Chapter::BreakdownD => {
                // Intimate, cozy stripped-back reflection.
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_d,
                    bp.lead_primary,
                    0.92,
                    0..8,
                    seed_variant,
                );
            }
            Chapter::BridgeB2 => {
                // Re-building bridge trading secondary lead into velvety sax.
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_b,
                    bp.lead_secondary,
                    0.98,
                    0..4,
                    seed_variant,
                );
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_b,
                    bp.lead_solo,
                    1.05,
                    4..8,
                    seed_variant,
                );
            }
            Chapter::FinaleA4 => {
                // Full celebratory return of the main hook with lush harmonic doubling!
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_primary,
                    1.04,
                    0..8,
                    seed_variant,
                );
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_solo,
                    0.66,
                    4..8,
                    seed_variant,
                );
                if !gentle(style) {
                    emit_counter_sparkle(&mut notes, &bp, bar0, &bp.a_chords, Voice::Vibes, 0.30);
                }
            }
            Chapter::Coda => {
                // Gentle reprise of the second half of the hook resolving peacefully onto the tonic!
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_primary,
                    0.88,
                    0..4,
                    seed_variant,
                );
                emit_melody(
                    &mut notes,
                    &bp,
                    bar0,
                    bp.melody_a,
                    bp.lead_primary,
                    0.78,
                    4..7,
                    seed_variant,
                );
                // Warm lingering final tonic resolution note on bar 7 (arriving gently atop the rolled chord).
                let bar_at = ((bar0 + 7) * bp.meter) as f64;
                let tonic = fold_near(bp.key + 12, 68, 60, 77);
                notes.push(Note {
                    at: bar_at + 0.16,
                    len: bp.meter as f64 - 0.3,
                    midi: tonic,
                    voice: bp.lead_primary,
                    level: 0.48,
                    pan: voice_pan(bp.lead_primary),
                });
            }
        }
    }

    // 2. Smooth voice-led accompaniment, strings halo, walking/bossa bass, and humanized percussion.
    let mut prev_centre = 62i64;
    for (bar, &chord) in full_chords.iter().enumerate() {
        let ch = bp.form[bar / SECTION_BARS];
        let bar_in_ch = bar % SECTION_BARS;
        let tex = chapter_texture(ch, style);
        let at = (bar * bp.meter) as f64;
        let voicing = voice_lead(bp.key, chord, prev_centre);
        prev_centre = (voicing[1] + voicing[2]) / 2;

        let bass_root = fold_near(bp.key + chord.root, 41, 34, 49);
        let next_chord = full_chords[(bar + 1) % bars];
        let next_root = fold_near(bp.key + next_chord.root, 41, 34, 49);
        let bass_fifth = fold_near(bass_root + 7, 43, 34, 52);
        let bass_third = fold_near(bass_root + chord.quality.intervals()[1], 43, 34, 52);
        let approach = if (next_root - bass_root).abs() <= 2 {
            next_root - if next_root > bass_root { 1 } else { -1 }
        } else {
            next_root - 1
        };

        let mut push = |t: f64, len: f64, midi: i64, voice: Voice, level: f64, pan: f64| {
            if level <= 0.02 {
                return;
            }
            let t = if t >= bp.meter as f64 {
                bp.meter as f64 - 0.08
            } else {
                t
            };
            notes.push(Note {
                at: at + t,
                len,
                midi,
                voice,
                level: level.clamp(0.03, 0.92),
                pan,
            });
        };

        // Intro & Breakdown & Coda progressive layering for real studio arrangement feel.
        let bass_on = match ch {
            Chapter::Intro => bar_in_ch >= 2,
            Chapter::BreakdownD if gentle(style) => bar_in_ch >= 4,
            _ => true,
        };
        let drums_on = match ch {
            Chapter::Intro => bar_in_ch >= 4 && tex.drums > 0.0,
            Chapter::Coda => bar_in_ch < 6 && tex.drums > 0.0,
            _ => tex.drums > 0.0,
        };
        let is_final_coda_bar = ch == Chapter::Coda && bar_in_ch == 7;

        // Warm hushed chamber strings halo in Build mode & lush bridges/finales.
        if tex.strings > 0.0 && !is_final_coda_bar {
            let s_lvl = 0.20 * tex.strings;
            push(
                0.0,
                bp.meter as f64 - 0.1,
                voicing[0],
                Voice::Strings,
                s_lvl,
                -0.34,
            );
            push(
                0.0,
                bp.meter as f64 - 0.1,
                voicing[2],
                Voice::Strings,
                s_lvl * 0.9,
                0.34,
            );
        }

        // Subtle warm vibraphone chordal glow in upbeat/lounge choruses.
        if tex.vibes_pad > 0.0 && bar_in_ch.is_multiple_of(2) {
            let v_lvl = 0.19 * tex.vibes_pad;
            push(0.0, 2.2, voicing[2] + 12, Voice::Vibes, v_lvl, 0.28);
            push(0.02, 2.2, voicing[3], Voice::Vibes, v_lvl * 0.85, 0.22);
        }

        // Final bar of Coda: lingering, warmly rolled tonic maj9 chord that rings gracefully into silence/loop.
        if is_final_coda_bar {
            let coda_chord = [bass_root, voicing[0], voicing[1], voicing[2], voicing[3]];
            for (i, &midi) in coda_chord.iter().enumerate() {
                let v = if i == 0 {
                    Voice::Upright
                } else {
                    bp.comp_voice
                };
                let lvl = if i == 0 { 0.48 } else { 0.28 };
                let pan = if i == 0 { -0.05 } else { -0.24 };
                push(i as f64 * 0.035, bp.meter as f64 - 0.25, midi, v, lvl, pan);
            }
            continue;
        }

        match bp.groove {
            Groove::Bossa => {
                let comp_hits = if bar % 2 == 0 {
                    &[
                        (0.0, 0.75, 0.30),
                        (0.75, 0.75, 0.26),
                        (1.5, 1.0, 0.29),
                        (2.75, 0.75, 0.24),
                    ][..]
                } else {
                    &[
                        (0.5, 0.75, 0.26),
                        (1.5, 0.75, 0.29),
                        (2.5, 0.75, 0.26),
                        (3.25, 0.75, 0.24),
                    ][..]
                };
                for &(t, len, lvl) in comp_hits {
                    for (i, &midi) in voicing.iter().enumerate() {
                        push(
                            t + i as f64 * 0.016,
                            len,
                            midi,
                            bp.comp_voice,
                            lvl * tex.comp,
                            -0.26,
                        );
                    }
                }
                if bass_on {
                    push(0.0, 1.45, bass_root, Voice::Upright, 0.56 * tex.bass, -0.05);
                    push(
                        1.5,
                        0.45,
                        bass_fifth,
                        Voice::Upright,
                        0.40 * tex.bass,
                        -0.05,
                    );
                    push(
                        2.0,
                        1.45,
                        bass_fifth,
                        Voice::Upright,
                        0.50 * tex.bass,
                        -0.05,
                    );
                    push(3.5, 0.45, approach, Voice::Upright, 0.42 * tex.bass, -0.05);
                }
                if drums_on {
                    let rims = if bar % 2 == 0 {
                        &[0.0, 0.75, 1.5, 2.5, 3.25][..]
                    } else {
                        &[0.5, 1.5, 2.25, 3.0][..]
                    };
                    for &t in rims {
                        push(t, 0.14, 64, Voice::Rim, 0.32 * tex.drums, 0.22);
                    }
                    // Soft feathered bossa kick pulse (1, & of 2, 3, & of 4).
                    for &(t, lvl) in &[(0.0, 0.36), (1.75, 0.22), (2.0, 0.32), (3.75, 0.20)] {
                        push(t, 0.25, 36, Voice::JazzKick, lvl * tex.drums, 0.0);
                    }
                    for k in 0..8 {
                        let lvl = if k % 2 == 0 { 0.19 } else { 0.12 };
                        push(k as f64 * 0.5, 0.25, 84, Voice::Ride, lvl * tex.drums, 0.30);
                    }
                }
            }
            Groove::Swing => {
                let comp_hits = if bar % 2 == 0 {
                    &[(0.0, 1.25, 0.29), (1.5, 0.75, 0.25), (2.75, 0.75, 0.27)][..]
                } else {
                    &[(0.5, 0.75, 0.25), (2.0, 1.0, 0.29), (3.5, 0.5, 0.24)][..]
                };
                for &(t, len, lvl) in comp_hits {
                    let ts = swing_time(t);
                    for (i, &midi) in voicing.iter().enumerate() {
                        push(
                            ts + i as f64 * 0.014,
                            len,
                            midi,
                            bp.comp_voice,
                            lvl * tex.comp,
                            -0.24,
                        );
                    }
                }
                if bass_on {
                    let walk = [bass_root, bass_third, bass_fifth, approach];
                    for (beat, &midi) in walk.iter().enumerate() {
                        let lvl = if beat % 2 == 0 { 0.56 } else { 0.46 };
                        push(
                            beat as f64,
                            0.92,
                            midi,
                            Voice::Upright,
                            lvl * tex.bass,
                            -0.05,
                        );
                    }
                }
                if drums_on {
                    if ch != Chapter::BreakdownD {
                        for &t in &[0.0f64, 1.0, 1.0 + 2.0 / 3.0, 2.0, 3.0, 3.0 + 2.0 / 3.0] {
                            let lvl = if t.fract() == 0.0 { 0.22 } else { 0.14 };
                            push(t, 0.25, 84, Voice::Ride, lvl * tex.drums, 0.28);
                        }
                        // Feathered jazz kick on 1 and 3.
                        push(0.0, 0.25, 36, Voice::JazzKick, 0.28 * tex.drums, 0.0);
                        push(2.0, 0.25, 36, Voice::JazzKick, 0.22 * tex.drums, 0.0);
                    }
                    push(1.0, 0.25, 62, Voice::Brush, 0.30 * tex.drums, -0.16);
                    push(3.0, 0.25, 62, Voice::Brush, 0.30 * tex.drums, -0.16);
                }
            }
            Groove::Ballad => {
                // Lush rolling Build-mode left-hand piano arpeggios with warm low root/5th/9th spread!
                let low_root = fold_near(bp.key + chord.root, 48, 43, 55);
                let low_fifth = low_root + 7;
                let arp_pitches = [
                    low_root, low_fifth, voicing[0], voicing[2], voicing[1], voicing[3],
                    voicing[2], voicing[1],
                ];
                let step_count = if ch == Chapter::BreakdownD && bar_in_ch < 4 {
                    4
                } else {
                    8
                };
                for (k, &midi) in arp_pitches.iter().take(step_count).enumerate() {
                    let t = if step_count == 4 {
                        k as f64 * 1.0
                    } else {
                        k as f64 * 0.5
                    };
                    let lvl = if k == 0 {
                        0.34
                    } else if k % 2 == 0 {
                        0.28
                    } else {
                        0.22
                    };
                    push(
                        t,
                        if step_count == 4 { 2.2 } else { 1.45 },
                        midi,
                        bp.comp_voice,
                        lvl * tex.comp,
                        -0.22 + (k % 3) as f64 * 0.05,
                    );
                }
                if bass_on {
                    push(0.0, 1.95, bass_root, Voice::Upright, 0.52 * tex.bass, -0.05);
                    push(
                        2.0,
                        1.95,
                        bass_fifth,
                        Voice::Upright,
                        0.44 * tex.bass,
                        -0.05,
                    );
                    if matches!(ch, Chapter::BridgeB1 | Chapter::SoloC2 | Chapter::FinaleA4)
                        && bar % 2 == 1
                    {
                        push(3.0, 0.9, approach, Voice::Upright, 0.38 * tex.bass, -0.05);
                    }
                }
                if drums_on {
                    push(1.0, 0.25, 62, Voice::Brush, 0.24 * tex.drums, -0.16);
                    push(3.0, 0.25, 62, Voice::Brush, 0.24 * tex.drums, -0.16);
                    if matches!(ch, Chapter::BridgeB1 | Chapter::SoloC2 | Chapter::FinaleA4) {
                        push(0.0, 0.3, 84, Voice::Ride, 0.14 * tex.drums, 0.26);
                        push(2.0, 0.3, 84, Voice::Ride, 0.12 * tex.drums, 0.26);
                    }
                }
            }
            Groove::Waltz => {
                // Cozy 3/4 Build jazz waltz: deep warm bass note on 1, softly rolled lush chord on 2 and 3.
                let low_root = fold_near(bp.key + chord.root, 48, 43, 55);
                push(0.0, 2.2, low_root, bp.comp_voice, 0.34 * tex.comp, -0.24);
                let beats: &[f64] = if ch == Chapter::BreakdownD && bar_in_ch < 4 {
                    &[1.0]
                } else {
                    &[1.0, 2.0]
                };
                for &beat in beats {
                    for (i, &midi) in voicing.iter().enumerate() {
                        push(
                            beat + i as f64 * 0.015,
                            1.05,
                            midi,
                            bp.comp_voice,
                            0.25 * tex.comp,
                            -0.20,
                        );
                    }
                }
                if bass_on {
                    push(0.0, 2.2, bass_root, Voice::Upright, 0.52 * tex.bass, -0.05);
                    if bar % 2 == 1 {
                        push(2.0, 0.9, approach, Voice::Upright, 0.38 * tex.bass, -0.05);
                    }
                }
                if drums_on {
                    push(1.0, 0.25, 62, Voice::Brush, 0.24 * tex.drums, -0.15);
                    push(2.0, 0.25, 62, Voice::Brush, 0.18 * tex.drums, -0.15);
                    if matches!(
                        ch,
                        Chapter::BridgeB1 | Chapter::BridgeB2 | Chapter::SoloC2 | Chapter::FinaleA4
                    ) {
                        push(0.0, 0.3, 84, Voice::Ride, 0.15 * tex.drums, 0.26);
                    }
                }
            }
        }
    }

    notes.sort_by(|x, y| x.at.total_cmp(&y.at));
    Score {
        style,
        bpm: bp.bpm,
        meter: bp.meter,
        bars,
        key: bp.key,
        minor: bp.minor,
        chords,
        notes,
    }
}
