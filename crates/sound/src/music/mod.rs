//! Music for the stereo, the radio, and the non-diegetic soundtrack, made in code (no sound files):
//! classic 30–40 s diegetic loops and full ~3-minute multi-section Sims-inspired soundtrack compositions, each
//! written deterministically from a style and seed (`score`) and played on synthesised voices (`perform`),
//! or streamed seamlessly in 8-bar sections (`make_section`) within the worklet's fixed memory budget.
//!
//! Seven styles:
//! - Diegetic (`Folk`, `Dance`, `Slow`): plucked acoustic strings, saw pad, bass and shaped drums for stereos,
//!   radios and gramophones;
//! - Non-diegetic soundtrack (`Menu`, `Neighbourhood`, `Buy`, `Build`): ~3-minute jazz, bossa-nova, lounge,
//!   and golden-hour acoustic/piano-ballad ensembles on grand piano, Rhodes, nylon guitar, saxophone, flute,
//!   vibraphone, chamber strings, upright bass, and brushed/ride/rim percussion through a warm studio reverb.

mod jazz;
mod voices;

use crate::dsp::m::*;
use crate::dsp::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

/// A piece's style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Style {
    Folk,
    Dance,
    Slow,
    Menu,
    Neighbourhood,
    Buy,
    Build,
}

impl Style {
    /// One of the non-diegetic soundtrack's (streamed in sections, `make_section`).
    pub fn is_soundtrack(self) -> bool {
        matches!(
            self,
            Style::Menu | Style::Neighbourhood | Style::Buy | Style::Build
        )
    }
}

/// What plays a note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Voice {
    Pluck,
    Strum,
    Bass,
    Pad,
    Kick,
    Clap,
    Hat,
    Piano,
    Rhodes,
    Nylon,
    Sax,
    Flute,
    Vibes,
    Strings,
    Upright,
    Brush,
    Ride,
    Rim,
    JazzKick,
}

/// A note of a piece: when (beats from its start) and how long (beats), its pitch (MIDI: 69 is the A at 440 Hz),
/// which voice plays it, how loud (0..1) and where (-1 left .. 1 right).
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub at: f64,
    pub len: f64,
    pub midi: i64,
    pub voice: Voice,
    pub level: f64,
    pub pan: f64,
}

/// A piece as written: its style, pace, length, key and notes.
#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub style: Style,
    /// Beats a minute, beats a bar, bars.
    pub bpm: f64,
    pub meter: usize,
    pub bars: usize,
    /// The key's note (MIDI) and whether it is minor.
    pub key: i64,
    pub minor: bool,
    /// The chord of each bar: its root, as a step of the key's scale (0: the key's own chord).
    pub chords: Vec<i64>,
    pub notes: Vec<Note>,
}

/// What a classic diegetic style is made of.
struct StyleOf {
    bpm: f64,
    meter: usize,
    key: i64,
    minor: bool,
    progressions: [[i64; 4]; 3],
    bridge: [[i64; 4]; 2],
}

/// The classic diegetic styles (`Folk`, `Dance`, `Slow`).
const CLASSIC_STYLES: [(Style, StyleOf); 3] = [
    (
        Style::Folk,
        StyleOf {
            bpm: 100.0,
            meter: 4,
            key: 55,
            minor: false,
            progressions: [[0, 3, 0, 4], [0, 5, 3, 4], [0, 3, 4, 0]],
            bridge: [[3, 0, 3, 4], [5, 3, 0, 4]],
        },
    ),
    (
        Style::Dance,
        StyleOf {
            bpm: 120.0,
            meter: 4,
            key: 57,
            minor: true,
            progressions: [[0, 5, 2, 6], [0, 3, 5, 6], [0, 5, 3, 4]],
            bridge: [[5, 6, 0, 0], [3, 5, 6, 6]],
        },
    ),
    (
        Style::Slow,
        StyleOf {
            bpm: 72.0,
            meter: 3,
            key: 53,
            minor: false,
            progressions: [[0, 5, 3, 4], [0, 3, 0, 4], [0, 4, 5, 3]],
            bridge: [[3, 4, 0, 5], [5, 3, 4, 4]],
        },
    ),
];

pub(super) const MAJOR: [i64; 7] = [0, 2, 4, 5, 7, 9, 11];
pub(super) const MINOR: [i64; 7] = [0, 2, 3, 5, 7, 8, 10];
/// The five notes a classic tune keeps to (steps of the seven-note scale): no half steps, so nothing it plays grates.
const FIVE: [i64; 5] = [0, 1, 2, 4, 5];
const FIVE_MINOR: [i64; 5] = [0, 2, 3, 4, 6];

/// The pitch (semitones over the key's note) of scale step `step` (any octave: 7 is the key's note an octave up).
fn pitch(step: i64, minor: bool) -> i64 {
    let scale = if minor { MINOR } else { MAJOR };
    let octave = step.div_euclid(7);
    octave * 12 + scale[(step - octave * 7) as usize]
}

/// The three notes of the chord on scale step `root`, as scale steps.
fn triad(root: i64) -> [i64; 3] {
    [root, root + 2, root + 4]
}

/// The one of `among` nearest `to` (the first of two as near).
pub(super) fn nearest(to: i64, among: &[i64]) -> i64 {
    among[1..].iter().fold(among[0], |best, &d| {
        if (d - to).abs() < (best - to).abs() {
            d
        } else {
            best
        }
    })
}

/// A note of a classic tune before it is placed.
#[derive(Clone, Copy)]
struct Tuned {
    bar: usize,
    slot: usize,
    len: f64,
    rung: i64,
}

fn score_classic(style: Style, seed: u32) -> Score {
    let index = CLASSIC_STYLES
        .iter()
        .position(|(k, _)| *k == style)
        .unwrap();
    let s = &CLASSIC_STYLES[index].1;
    let mut r = Rng::new(0x5c0e as f64 + seed as f64 * 977.0 + index as f64 * 131.0);
    let pick = |r: &mut Rng, n: usize| (r.next() * n as f64).floor() as usize;
    let main = s.progressions[pick(&mut r, 3)];
    let bridge = s.bridge[pick(&mut r, 2)];
    let chords: Vec<i64> = [main, main, bridge, main].concat();
    let bars = chords.len();
    let mut notes: Vec<Note> = Vec::new();
    let five = if s.minor { FIVE_MINOR } else { FIVE };
    let ladder: Vec<i64> = (0..3)
        .flat_map(|o| five.iter().map(move |d| d + 7 * o))
        .filter(|&d| d <= 16)
        .collect();
    let chord_rungs = |root: i64| -> Vec<i64> {
        ladder
            .iter()
            .copied()
            .filter(|d| triad(root).iter().any(|c| (d - c) % 7 == 0))
            .collect()
    };

    let slow = style == Style::Slow;
    let slots = s.meter * if slow { 1 } else { 2 };
    let grid = if slow { 1.0 } else { 0.5 };
    let phrase = |r: &mut Rng, bar0: usize, from: i64| -> Vec<Tuned> {
        let mut out = Vec::new();
        let mut at = nearest(from, &ladder);
        for b in 0..4 {
            let rungs = chord_rungs(chords[bar0 + b]);
            let mut starts = vec![0];
            for k in 1..slots {
                if r.next()
                    < (if slow {
                        0.45
                    } else if k % 2 == 0 {
                        0.75
                    } else {
                        0.4
                    })
                {
                    starts.push(k);
                }
            }
            for (i, &slot) in starts.iter().enumerate() {
                let strong = slot == 0 || (!slow && slot * 2 == slots);
                let index = ladder
                    .iter()
                    .position(|&d| d == at)
                    .map_or(-1, |p| p as i64);
                let pull = if at > 9 {
                    -1
                } else if at < 5 || r.next() < 0.5 {
                    1
                } else {
                    -1
                };
                at = if strong {
                    let leap = if r.next() < 0.3 { pull * 2 } else { 0 };
                    nearest(at + leap, &rungs)
                } else {
                    let step = if r.next() < 0.75 { pull } else { -pull };
                    ladder[(index + step).clamp(0, ladder.len() as i64 - 1) as usize]
                };
                let next = starts.get(i + 1).copied().unwrap_or(slots);
                out.push(Tuned {
                    bar: b,
                    slot,
                    len: (next - slot) as f64 * grid,
                    rung: at,
                });
            }
        }
        out
    };
    let a = phrase(&mut r, 0, 7);
    let b = phrase(&mut r, 8, a[a.len() - 1].rung + 2);
    let mut tune: Vec<Tuned> = Vec::new();
    for (n, part) in [&a, &a, &b, &a].into_iter().enumerate() {
        for t in part {
            tune.push(Tuned {
                bar: t.bar + n * 4,
                ..*t
            });
        }
    }
    let last = tune.len() - 1;
    tune[last].rung = nearest(tune[last].rung, &[0, 7, 14]);
    for t in &tune {
        notes.push(Note {
            at: (t.bar * s.meter) as f64 + t.slot as f64 * grid,
            len: t.len,
            midi: s.key + 12 + pitch(t.rung, s.minor),
            voice: Voice::Pluck,
            level: 0.5 + if t.slot == 0 { 0.1 } else { 0.0 },
            pan: 0.15,
        });
    }

    let note = |at: f64, len: f64, midi: i64, voice: Voice, level: f64, pan: f64| Note {
        at,
        len,
        midi,
        voice,
        level,
        pan,
    };
    for (bar, &root) in chords.iter().enumerate() {
        let at = (bar * s.meter) as f64;
        let low = s.key - 12 + pitch(root, s.minor) - if pitch(root, s.minor) > 7 { 12 } else { 0 };
        let chord = triad(root).map(|d| s.key + pitch(d, s.minor));
        match style {
            Style::Folk => {
                notes.push(note(at, 2.0, low, Voice::Bass, 0.6, -0.1));
                notes.push(note(at + 2.0, 2.0, low + 7, Voice::Bass, 0.5, -0.1));
                for beat in [1.0, 3.0] {
                    for (i, &midi) in chord.iter().enumerate() {
                        notes.push(note(
                            at + beat + i as f64 * 0.04,
                            0.5,
                            midi,
                            Voice::Strum,
                            0.2,
                            -0.35,
                        ));
                    }
                }
            }
            Style::Dance => {
                for beat in 0..4 {
                    let b = beat as f64;
                    notes.push(note(at + b, 0.5, 36, Voice::Kick, 0.9, 0.0));
                    notes.push(note(at + b + 0.5, 0.25, 90, Voice::Hat, 0.25, 0.3));
                    notes.push(note(
                        at + b + 0.5,
                        0.5,
                        low + if beat == 3 { 12 } else { 0 },
                        Voice::Bass,
                        0.55,
                        0.0,
                    ));
                    if beat % 2 == 1 {
                        notes.push(note(at + b, 0.5, 60, Voice::Clap, 0.4, -0.1));
                    }
                }
                for &midi in &chord {
                    notes.push(note(at, 4.0, midi, Voice::Pad, 0.16, 0.0));
                }
                let run = [0, 1, 2, 1];
                for k in 0..16 {
                    let level = 0.16 + if k % 4 == 0 { 0.05 } else { 0.0 };
                    let pan = if k % 2 == 1 { -0.4 } else { -0.2 };
                    notes.push(note(
                        at + k as f64 * 0.25,
                        0.25,
                        chord[run[k % 4]] + 12,
                        Voice::Strum,
                        level,
                        pan,
                    ));
                }
            }
            Style::Slow => {
                notes.push(note(at, 3.0, low, Voice::Bass, 0.5, -0.1));
                for &midi in &chord {
                    notes.push(note(at, 3.0, midi, Voice::Pad, 0.2, 0.0));
                }
                for beat in [1, 2] {
                    notes.push(note(
                        at + beat as f64,
                        1.0,
                        chord[beat],
                        Voice::Strum,
                        0.18,
                        -0.3,
                    ));
                }
            }
            Style::Menu | Style::Neighbourhood | Style::Buy | Style::Build => unreachable!(),
        }
    }
    notes.sort_by(|x, y| x.at.total_cmp(&y.at));
    Score {
        style,
        bpm: s.bpm,
        meter: s.meter,
        bars,
        key: s.key,
        minor: s.minor,
        chords,
        notes,
    }
}

/// A piece in a style from a seed: the same seed, the same piece.
pub fn score(style: Style, seed: u32) -> Score {
    if style.is_soundtrack() {
        jazz::score(style, seed)
    } else {
        score_classic(style, seed)
    }
}

/// How long a piece lasts (s).
pub fn seconds(piece: &Score) -> f64 {
    (piece.bars * piece.meter) as f64 * 60.0 / piece.bpm
}

/// `2 ** y`, correctly rounded (`libm`'s `pow` is a last bit off for a third of the notes): worked in
/// double-double precision, 2^k times exp(r ln 2) by its series.
pub(super) fn exp2(y: f64) -> f64 {
    const LN2: (f64, f64) = (core::f64::consts::LN_2, 2.3190468138462996e-17);
    let fast = |a: f64, b: f64| {
        let s = a + b;
        (s, b - (s - a))
    };
    let sum = |a: (f64, f64), b: (f64, f64)| {
        let s = a.0 + b.0;
        let v = s - a.0;
        let e = (a.0 - (s - v)) + (b.0 - v);
        fast(s, e + a.1 + b.1)
    };
    let times = |a: (f64, f64), b: (f64, f64)| {
        let p = a.0 * b.0;
        fast(p, libm::fma(a.0, b.0, -p) + a.0 * b.1 + a.1 * b.0)
    };
    let over = |a: (f64, f64), n: f64| {
        let q = a.0 / n;
        fast(q, (libm::fma(-q, n, a.0) + a.1) / n)
    };
    let k = y.round();
    let r = y - k;
    let z = times((r, 0.0), LN2);
    let (mut total, mut term) = ((1.0, 0.0), (1.0, 0.0));
    for n in 1..=30 {
        term = over(times(term, z), n as f64);
        total = sum(total, term);
    }
    total.0 * pow(2.0, k)
}

/// A piece played, as a loop of two channels at a sample rate: every note on its voice at its place, a note's
/// tail past the end ringing on into the start, then the whole through the cloth of a loudspeaker (a low-pass)
/// and brought to an even level.
pub fn perform(piece: &Score, rate: f64) -> Stereo {
    let out = voices::play(piece, rate);
    if piece.style.is_soundtrack() {
        return voices::master_jazz(out, piece.style, rate, true, 0);
    }
    let cutoff = match piece.style {
        Style::Dance => 5200.0,
        _ => 3200.0,
    };
    let played = Stereo {
        left: node_filter(&out.left, rate, Filter::Lowpass, cutoff, -3.01, true),
        right: node_filter(&out.right, rate, Filter::Lowpass, cutoff, -3.01, true),
    };
    set_level(played, 0.12, 1.0)
}

/// A sectioned soundtrack piece's style and seed, by name (`PIECES`).
fn soundtrack_piece(kind: &str) -> Option<(Style, u32)> {
    let &(_, style, seed) = PIECES.iter().find(|(name, _, _)| *name == kind)?;
    style.is_soundtrack().then_some((style, seed))
}

/// Number of seamless playable sections a soundtrack piece splits into (each 8 bars, ~16–21 s), or `None` if
/// `kind` is not a sectioned soundtrack piece. Read from the piece's form, so no notes are written for it.
pub fn sections(kind: &str) -> Option<usize> {
    let (style, seed) = soundtrack_piece(kind)?;
    Some(jazz::sections(style, seed))
}

/// One 8-bar section (`0..sections(kind)`) of a ~3-minute soundtrack piece, rendered with a 5 s preroll of the
/// preceding bars so note tails, body filters, and studio reverb carry seamlessly across section boundaries.
pub fn make_section(kind: &str, section: usize, rate: f64) -> Option<Stereo> {
    let (style, seed) = soundtrack_piece(kind)?;
    thread_local! {
        // A piece's score, written once for all its sections (a stream asks for them one by one).
        static SCORES: RefCell<HashMap<(Style, u32), Rc<Score>>> = RefCell::default();
    }
    let piece = SCORES.with_borrow_mut(|scores| {
        scores
            .entry((style, seed))
            .or_insert_with(|| Rc::new(score(style, seed)))
            .clone()
    });
    let bar_start = section * jazz::SECTION_BARS;
    if bar_start >= piece.bars {
        return None;
    }
    let bar_end = (bar_start + jazz::SECTION_BARS).min(piece.bars);
    let (raw, pre_n) = voices::play_section(&piece, bar_start, bar_end, rate);
    Some(voices::master_jazz(raw, piece.style, rate, false, pre_n))
}

/// The pieces the game plays, by name: each its style and seed.
pub const PIECES: [(&str, Style, u32); 15] = [
    ("musicFolk", Style::Folk, 3),
    ("musicDance", Style::Dance, 5),
    ("musicSlow", Style::Slow, 2),
    ("musicMenu1", Style::Menu, 1),
    ("musicMenu2", Style::Menu, 2),
    ("musicMenu3", Style::Menu, 3),
    ("musicNeighbourhood1", Style::Neighbourhood, 1),
    ("musicNeighbourhood2", Style::Neighbourhood, 2),
    ("musicNeighbourhood3", Style::Neighbourhood, 3),
    ("musicBuy1", Style::Buy, 1),
    ("musicBuy2", Style::Buy, 2),
    ("musicBuy3", Style::Buy, 3),
    ("musicBuild1", Style::Build, 1),
    ("musicBuild2", Style::Build, 2),
    ("musicBuild3", Style::Build, 3),
];

/// A piece by name (`PIECES`), played (`MUSIC`).
pub fn make(kind: &str, rate: f64) -> Option<Stereo> {
    let &(_, style, seed) = PIECES.iter().find(|(name, _, _)| *name == kind)?;
    Some(perform(&score(style, seed), rate))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::check::steps;
    use std::collections::HashSet;

    const RATE: f64 = 48000.0;
    const CLASSIC: [Style; 3] = [Style::Folk, Style::Dance, Style::Slow];
    const JAZZ: [Style; 4] = [Style::Menu, Style::Neighbourhood, Style::Buy, Style::Build];
    const ALL_STYLES: [Style; 7] = [
        Style::Folk,
        Style::Dance,
        Style::Slow,
        Style::Menu,
        Style::Neighbourhood,
        Style::Buy,
        Style::Build,
    ];

    fn tune_of(s: &Score) -> Vec<&Note> {
        if s.style.is_soundtrack() {
            s.notes
                .iter()
                .filter(|n| {
                    matches!(
                        n.voice,
                        Voice::Piano | Voice::Sax | Voice::Flute | Voice::Vibes | Voice::Nylon
                    ) && n.pan > -0.18
                })
                .collect()
        } else {
            s.notes.iter().filter(|n| n.voice == Voice::Pluck).collect()
        }
    }

    #[test]
    fn the_same_seed_the_same_piece_another_seed_another_tune() {
        for style in ALL_STYLES {
            assert_eq!(score(style, 4), score(style, 4));
            let tunes: HashSet<Vec<(u64, i64)>> = (1..=6)
                .map(|seed| {
                    tune_of(&score(style, seed))
                        .iter()
                        .map(|n| (n.at.to_bits(), n.midi))
                        .collect()
                })
                .collect();
            assert!(tunes.len() >= 5, "{style:?}: {} tunes", tunes.len());
        }
    }

    #[test]
    fn sixteen_bars_a_chord_a_bar_every_note_on_the_grid_and_inside_the_piece() {
        for style in CLASSIC {
            for seed in [1, 2, 3] {
                let s = score(style, seed);
                assert_eq!(s.bars, 16);
                assert_eq!(s.chords.len(), 16);
                let beats = (s.bars * s.meter) as f64;
                for n in &s.notes {
                    assert!(n.at >= 0.0 && n.at < beats, "{style:?} {seed}: {}", n.at);
                    assert!(n.len > 0.0);
                    assert!(n.level > 0.0 && n.level <= 1.0);
                    assert!(n.pan.abs() <= 1.0);
                    if !matches!(n.voice, Voice::Strum) {
                        assert!(
                            (n.at * 4.0 - js_round(n.at * 4.0)).abs() < 1e-6,
                            "{style:?} {seed}: off-grid {} on {:?}",
                            n.at,
                            n.voice
                        );
                    }
                }
                assert_eq!(s.chords[4..8], s.chords[0..4]);
                assert_eq!(s.chords[12..16], s.chords[0..4]);
                assert_eq!(s.chords[0], 0);
            }
        }
    }

    #[test]
    fn the_tune_keeps_to_the_keys_five_notes_comes_back_and_ends_on_the_keys_own_note() {
        for style in CLASSIC {
            for seed in [1, 2, 3, 4] {
                let s = score(style, seed);
                let tune = tune_of(&s);
                assert!(tune.len() > 16);
                let five = if s.minor {
                    [0, 3, 5, 7, 10]
                } else {
                    [0, 2, 4, 7, 9]
                };
                for n in &tune {
                    assert!(five.contains(&(n.midi - s.key).rem_euclid(12)));
                }
                let high = tune.iter().map(|n| n.midi).max().unwrap();
                let low = tune.iter().map(|n| n.midi).min().unwrap();
                assert!(high - low <= 24);
                let bar = s.meter as f64;
                let phrase = |from: f64| -> Vec<(f64, i64)> {
                    tune.iter()
                        .filter(|n| n.at >= from * bar && n.at < (from + 4.0) * bar)
                        .map(|n| (n.at - from * bar, n.midi))
                        .collect()
                };
                assert_eq!(phrase(4.0), phrase(0.0));
                assert_ne!(phrase(8.0), phrase(0.0));
                assert_eq!((tune[tune.len() - 1].midi - s.key) % 12, 0);
            }
        }
    }

    #[test]
    fn jazz_pieces_are_about_three_minutes_with_clean_sections_and_tonic_resolution() {
        for style in JAZZ {
            for seed in [1, 2, 3] {
                let s = score(style, seed);
                assert_eq!(s.bars % jazz::SECTION_BARS, 0, "{style:?} {seed}");
                assert_eq!(s.chords.len(), s.bars);
                assert_eq!(s.chords[0], 0);
                let beats = (s.bars * s.meter) as f64;
                for n in &s.notes {
                    assert!(n.at >= 0.0 && n.at < beats, "{style:?} {seed}: {}", n.at);
                    assert!(n.len > 0.0);
                    assert!(n.level > 0.0 && n.level <= 1.0);
                    assert!(n.pan.abs() <= 1.0);
                }
                let tune = tune_of(&s);
                assert!(
                    tune.len() >= 150,
                    "{style:?} {seed}: only {} lead notes",
                    tune.len()
                );
                let last = tune.last().unwrap();
                assert_eq!(
                    (last.midi - s.key).rem_euclid(12),
                    0,
                    "{style:?} {seed}: ended on {} (key {})",
                    last.midi,
                    s.key
                );
                assert!(
                    s.notes.iter().any(|n| n.voice == Voice::Sax),
                    "{style:?} {seed}: missing sax"
                );
                assert!(
                    s.notes.iter().any(|n| n.voice == Voice::Upright),
                    "{style:?} {seed}: missing upright bass"
                );
                // Every soundtrack piece is ~3 minutes (170–195 s), split into 8-bar sections (~16–22 s each)
                // that stay well within the audio worklet's staging and arena limits even at 96 kHz.
                let secs = seconds(&s);
                assert!(
                    (170.0..=195.0).contains(&secs),
                    "{style:?} {seed}: {secs:.1} s"
                );
                let sec_len = secs / (s.bars / jazz::SECTION_BARS) as f64;
                assert!(
                    (15.0..=24.0).contains(&sec_len),
                    "{style:?} {seed}: section {sec_len:.1} s"
                );
            }
        }
    }

    /// The soundtrack's pieces (the game streams them in sections, never whole).
    fn soundtrack() -> impl Iterator<Item = &'static str> {
        PIECES.iter().filter(|p| p.1.is_soundtrack()).map(|p| p.0)
    }

    /// A piece as the game plays it: a soundtrack piece's second section, any other whole.
    fn played(kind: &str, rate: f64) -> Stereo {
        match sections(kind) {
            Some(_) => make_section(kind, 1, rate),
            None => make(kind, rate),
        }
        .unwrap()
    }

    #[test]
    fn jazz_sections_stitch_seamlessly_across_boundaries() {
        for kind in soundtrack() {
            let count = sections(kind).expect("sectioned");
            assert!(count >= 9, "{kind}: {count} sections");
            let s0 = make_section(kind, 0, RATE).unwrap();
            let s1 = make_section(kind, 1, RATE).unwrap();
            let slast = make_section(kind, count - 1, RATE).unwrap();
            assert!(make_section(kind, count, RATE).is_none());
            for (a, b, label) in [(&s0, &s1, "0->1"), (&slast, &s0, "last->0")] {
                for (ca, cb) in [(&a.left, &b.left), (&a.right, &b.right)] {
                    let (inside, _) = steps(ca);
                    let boundary = (cb[0] as f64 - ca[ca.len() - 1] as f64).abs();
                    assert!(
                        boundary <= inside,
                        "{kind} {label}: boundary step {boundary} over {inside}"
                    );
                }
            }
        }
    }

    #[test]
    fn under_the_tune_a_dance_has_its_kick_on_every_beat_and_its_clap_on_two_and_four_a_waltz_three_beats_a_bar()
     {
        let dance = score(Style::Dance, 1);
        let kicks: Vec<f64> = dance
            .notes
            .iter()
            .filter(|n| n.voice == Voice::Kick)
            .map(|n| n.at)
            .collect();
        assert_eq!(kicks, (0..64).map(f64::from).collect::<Vec<_>>());
        assert!(
            dance
                .notes
                .iter()
                .filter(|n| n.voice == Voice::Clap)
                .all(|n| n.at % 2.0 == 1.0)
        );
        assert_eq!(score(Style::Slow, 1).meter, 3);
        assert!(
            !score(Style::Folk, 1)
                .notes
                .iter()
                .any(|n| n.voice == Voice::Kick)
        );
        let folk = score(Style::Folk, 2);
        for bar in 0..folk.bars {
            let bass = folk
                .notes
                .iter()
                .find(|n| n.voice == Voice::Bass && n.at == (bar * folk.meter) as f64)
                .unwrap();
            assert_eq!(
                (bass.midi - folk.key).rem_euclid(12),
                MAJOR[folk.chords[bar] as usize % 7]
            );
        }
    }

    #[test]
    fn a_loop_of_its_written_length_both_sides_whole_the_same_every_time() {
        let piece = score(Style::Slow, 2);
        let a = voices::play(&piece, RATE);
        assert_eq!(a.left.len(), round_usize(seconds(&piece) * RATE));
        assert_eq!(a.right.len(), a.left.len());
        assert!((seconds(&piece) - (16.0 * 3.0 * 60.0) / 72.0).abs() < 5e-10);
        assert_eq!(voices::play(&piece, RATE).left, a.left);
        let (mut sum, mut differ) = (0.0, 0.0);
        for (&l, &r) in a.left.iter().zip(&a.right) {
            sum += (l as f64).powi(2);
            differ += (l as f64 - r as f64).powi(2);
        }
        assert!(sum.is_finite());
        assert!(sum > 0.0);
        assert!(differ / sum > 0.001);
    }

    #[test]
    fn the_pieces_the_game_plays_are_half_a_minute_and_more_each_in_its_style() {
        for (kind, style, seed) in PIECES {
            let s = score(style, seed);
            assert!(seconds(&s) >= 30.0);
            assert!(!played(kind, 8000.0).left.is_empty());
            let scored = style
                .is_soundtrack()
                .then(|| s.bars.div_ceil(jazz::SECTION_BARS));
            assert_eq!(sections(kind), scored, "{kind}");
        }
        assert!(make("musicJazz", 8000.0).is_none());
        assert_eq!(PIECES.iter().map(|p| p.1).collect::<HashSet<_>>().len(), 7);
    }

    #[test]
    fn two_to_a_power_is_correctly_rounded() {
        assert_eq!(exp2(10.0 / 12.0), 1.7817974362806785);
        assert_eq!(voices::hz(79), 783.9908719634985);
        assert_eq!(exp2(11.0 / 12.0), 1.8877486253633868);
        assert_eq!(exp2(-2.0), 0.25);
    }

    #[test]
    fn each_pieces_seam_is_no_bigger_a_step_than_the_steps_inside_it() {
        // (A soundtrack piece's seams are its sections': `jazz_sections_stitch_seamlessly_across_boundaries`.)
        for (kind, _, _) in PIECES.iter().filter(|p| !p.1.is_soundtrack()) {
            let s = make(kind, RATE).unwrap();
            for ch in [&s.left, &s.right] {
                let (inside, seam) = steps(ch);
                assert!(
                    seam <= inside,
                    "{kind}: {seam} at the seam, {inside} inside"
                );
            }
        }
    }

    fn centroid(s: &Stereo, rate: f64) -> f64 {
        const N: usize = 4096;
        let len = s.left.len();
        let mut power = vec![0.0f64; N / 2];
        let mut start = 0;
        while start == 0 || start + N <= len {
            let mut re = vec![0.0f64; N];
            let mut im = vec![0.0f64; N];
            for i in 0..N.min(len - start) {
                let v = (s.left[start + i] as f64 + s.right[start + i] as f64) / 2.0;
                re[i] = v * (0.5 - 0.5 * cos((2.0 * PI * i as f64) / (N - 1) as f64));
            }
            let mut j = 0;
            for i in 1..N {
                let mut bit = N >> 1;
                while j & bit != 0 {
                    j ^= bit;
                    bit >>= 1;
                }
                j |= bit;
                if i < j {
                    re.swap(i, j);
                    im.swap(i, j);
                }
            }
            let mut size = 2;
            while size <= N {
                let (c, sn) = (cos(-2.0 * PI / size as f64), sin(-2.0 * PI / size as f64));
                for at in (0..N).step_by(size) {
                    let (mut wr, mut wi) = (1.0, 0.0);
                    for k in 0..size / 2 {
                        let (a, b) = (at + k, at + k + size / 2);
                        let tr = re[b] * wr - im[b] * wi;
                        let ti = re[b] * wi + im[b] * wr;
                        re[b] = re[a] - tr;
                        im[b] = im[a] - ti;
                        re[a] += tr;
                        im[a] += ti;
                        let next = wr * c - wi * sn;
                        wi = wr * sn + wi * c;
                        wr = next;
                    }
                }
                size *= 2;
            }
            for k in 1..N / 2 {
                power[k] += re[k] * re[k] + im[k] * im[k];
            }
            start += N / 2;
        }
        let (mut sum, mut weighted) = (0.0, 0.0);
        for (k, p) in power.iter().enumerate().skip(1) {
            let m = sqrt(*p);
            sum += m;
            weighted += m * k as f64 * rate / N as f64;
        }
        weighted / sum
    }

    #[test]
    fn each_piece_sounds_the_same_at_44_1_and_96_khz() {
        for (kind, _, _) in PIECES {
            let at48 = centroid(&played(kind, RATE), RATE);
            for rate in [44100.0, 96000.0] {
                let c = centroid(&played(kind, rate), rate);
                println!("{kind} at {rate}: centroid {c:.0} Hz, at 48 kHz {at48:.0}");
                assert!(
                    (c / at48 - 1.0).abs() < 0.1,
                    "{kind} at {rate}: {c:.0} Hz, at 48 kHz {at48:.0}"
                );
            }
        }
    }
}
