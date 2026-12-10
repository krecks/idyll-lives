//! The interface's little sounds, synthesised: picking things up, putting them
//! down, money changing hands, walls going up; in Live, a pie menu opening, the clock's speed, money in and out
//! and the household's milestones. Each is built from physical-modeled modal strikes (`Modal`) and soft filtered
//! puffs of noise (`parts`), made deterministically as samples at any sample rate.

use crate::dsp::m::*;
use crate::dsp::{Filter, Modal, Mode, Rng, add, node_filter, sample_at, sweep};

/// The blips' names (`Blip`).
pub const NAMES: [&str; 21] = [
    "pick",
    "place",
    "sell",
    "rotate",
    "error",
    "build",
    "remove",
    "paint",
    "upgrade",
    "tab",
    "open",
    "close",
    "menu",
    "choose",
    "speed",
    "pause",
    "resume",
    "moneyIn",
    "moneyOut",
    "notify",
    "notifyLow",
];

/// A wave an oscillator plays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wave {
    Sine,
    Triangle,
    Square,
}

/// A part of a blip.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    /// A pitched tone gliding from `from` to `to` Hz, with a fast attack and an exponential tail; `at` and
    /// `length` in seconds.
    Tone {
        wave: Wave,
        from: f64,
        to: f64,
        at: f64,
        length: f64,
        gain: f64,
    },
    /// Noise under `cutoff` Hz dying away (dust, scrapes, the click of a knob).
    Hiss {
        cutoff: f64,
        at: f64,
        length: f64,
        gain: f64,
    },
    /// A short band-passed puff of air or tactile friction centred on `centre` Hz.
    Puff {
        centre: f64,
        q: f64,
        at: f64,
        length: f64,
        gain: f64,
    },
    /// A bank of decaying physical modes `(hz, tau, level)` struck at `at`.
    Strike {
        modes: Vec<[f64; 3]>,
        at: f64,
        length: f64,
        gain: f64,
    },
}

impl Part {
    fn at(&self) -> f64 {
        match *self {
            Part::Tone { at, .. }
            | Part::Hiss { at, .. }
            | Part::Puff { at, .. }
            | Part::Strike { at, .. } => at,
        }
    }

    fn length(&self) -> f64 {
        match *self {
            Part::Tone { length, .. }
            | Part::Hiss { length, .. }
            | Part::Puff { length, .. }
            | Part::Strike { length, .. } => length,
        }
    }
}

fn tone(wave: Wave, from: f64, to: f64, at: f64, length: f64, gain: f64) -> Part {
    Part::Tone {
        wave,
        from,
        to,
        at,
        length,
        gain,
    }
}

fn hiss(cutoff: f64, at: f64, length: f64, gain: f64) -> Part {
    Part::Hiss {
        cutoff,
        at,
        length,
        gain,
    }
}

fn puff(centre: f64, q: f64, at: f64, length: f64, gain: f64) -> Part {
    Part::Puff {
        centre,
        q,
        at,
        length,
        gain,
    }
}

fn strike(modes: &[[f64; 3]], at: f64, length: f64, gain: f64) -> Part {
    Part::Strike {
        modes: modes.to_vec(),
        at,
        length,
        gain,
    }
}

/// Warm wooden marimba/felt note: fundamental + soft 2nd & 4th partials.
fn wood_note(hz: f64, at: f64, tau: f64, gain: f64) -> Part {
    strike(
        &[
            [hz, tau, 1.0],
            [hz * 2.0, tau * 0.45, 0.24],
            [hz * 3.98, tau * 0.18, 0.08],
        ],
        at,
        tau * 4.5,
        gain,
    )
}

/// What each sound is made of (`BLIPS`); none: no such blip.
pub fn parts(name: &str) -> Option<Vec<Part>> {
    use Wave::*;
    Some(match name {
        // Crisp damped marimba/wood tap + soft fingertip click.
        "pick" => vec![
            strike(
                &[[620.0, 0.028, 1.0], [1650.0, 0.015, 0.42]],
                0.0,
                0.11,
                0.17,
            ),
            puff(1800.0, 1.4, 0.0, 0.018, 0.09),
        ],
        // Warm woody thump + gentle resonant two-note ceramic/wood chime.
        "place" => vec![
            strike(
                &[[145.0, 0.042, 1.0], [290.0, 0.022, 0.45]],
                0.0,
                0.16,
                0.34,
            ),
            hiss(750.0, 0.0, 0.055, 0.11),
            wood_note(1047.0, 0.045, 0.045, 0.075),
            wood_note(1568.0, 0.095, 0.06, 0.065),
        ],
        // Falling warm wood interval + delicate coin shimmer.
        "sell" => vec![
            wood_note(880.0, 0.0, 0.05, 0.11),
            wood_note(523.25, 0.075, 0.065, 0.11),
            strike(
                &[[2637.0, 0.07, 1.0], [3136.0, 0.08, 0.85]],
                0.12,
                0.24,
                0.045,
            ),
        ],
        // Crisp damped wooden mechanical click (no square wave).
        "rotate" => vec![
            strike(
                &[[1100.0, 0.012, 1.0], [2400.0, 0.008, 0.45]],
                0.0,
                0.055,
                0.15,
            ),
            puff(2600.0, 1.5, 0.0, 0.015, 0.07),
        ],
        // Two soft hollow damped low wood knocks (no square wave).
        "error" => vec![
            strike(&[[210.0, 0.032, 1.0], [340.0, 0.02, 0.45]], 0.0, 0.12, 0.19),
            puff(650.0, 1.1, 0.0, 0.02, 0.06),
            strike(
                &[[175.0, 0.036, 1.0], [285.0, 0.022, 0.45]],
                0.09,
                0.14,
                0.19,
            ),
            puff(550.0, 1.1, 0.09, 0.02, 0.05),
        ],
        // Resonant solid wood knock.
        "build" => vec![
            strike(
                &[
                    [190.0, 0.045, 1.0],
                    [370.0, 0.028, 0.55],
                    [680.0, 0.015, 0.25],
                ],
                0.0,
                0.17,
                0.34,
            ),
            hiss(520.0, 0.0, 0.075, 0.18),
        ],
        // Muffled low wood thump + soft dust puff.
        "remove" => vec![
            strike(&[[125.0, 0.05, 1.0], [235.0, 0.028, 0.4]], 0.0, 0.18, 0.28),
            hiss(320.0, 0.0, 0.26, 0.24),
        ],
        // Soft brush swish + gentle warm harmonic bloom.
        "paint" => vec![
            puff(1600.0, 0.9, 0.0, 0.15, 0.15),
            tone(Sine, 520.0, 780.0, 0.035, 0.12, 0.045),
        ],
        // Warm ascending 4-note felt-marimba arpeggio (C6 E6 G6 C7).
        "upgrade" => [1046.5, 1318.5, 1568.0, 2093.0]
            .iter()
            .enumerate()
            .map(|(i, &f)| wood_note(f, i as f64 * 0.065, 0.055, 0.085))
            .collect(),
        // Delicate short damped wood-tick.
        "tab" => vec![
            strike(
                &[[1500.0, 0.011, 1.0], [2900.0, 0.007, 0.35]],
                0.0,
                0.05,
                0.12,
            ),
            puff(2400.0, 1.6, 0.0, 0.012, 0.04),
        ],
        // Soft felt-mallet fifth up (C5 -> G5) / down (G5 -> C5).
        "open" => vec![
            wood_note(523.25, 0.0, 0.045, 0.1),
            wood_note(783.99, 0.065, 0.055, 0.1),
        ],
        "close" => vec![
            wood_note(783.99, 0.0, 0.045, 0.095),
            wood_note(523.25, 0.065, 0.055, 0.095),
        ],
        // Pie menu opening: gentle wood tap + soft breath.
        "menu" => vec![
            wood_note(659.25, 0.0, 0.03, 0.08),
            puff(2200.0, 1.2, 0.0, 0.035, 0.05),
        ],
        // Menu choice: crisp warm double-tap confirmation.
        "choose" => vec![
            wood_note(880.0, 0.0, 0.025, 0.09),
            wood_note(1318.5, 0.03, 0.04, 0.075),
        ],
        // Clock speed: crisp mechanical clock tick.
        "speed" => vec![
            strike(
                &[[1480.0, 0.014, 1.0], [2820.0, 0.008, 0.35]],
                0.0,
                0.055,
                0.12,
            ),
            puff(2400.0, 1.8, 0.0, 0.014, 0.045),
        ],
        // Pause / resume: warm falling & rising felt intervals (E5 -> A4 / A4 -> E5).
        "pause" => vec![
            wood_note(659.25, 0.0, 0.042, 0.095),
            wood_note(440.0, 0.075, 0.055, 0.095),
        ],
        "resume" => vec![
            wood_note(440.0, 0.0, 0.042, 0.095),
            wood_note(659.25, 0.075, 0.055, 0.095),
        ],
        // Money in: bright resonant ceramic/coin double-clink.
        "moneyIn" => vec![
            strike(
                &[
                    [1046.5, 0.04, 0.6],
                    [2093.0, 0.07, 1.0],
                    [3170.0, 0.045, 0.45],
                ],
                0.0,
                0.22,
                0.095,
            ),
            strike(
                &[[2637.0, 0.08, 1.0], [4020.0, 0.045, 0.4]],
                0.065,
                0.24,
                0.085,
            ),
        ],
        // Money out: soft paper brush + muted falling wood note.
        "moneyOut" => vec![
            puff(1500.0, 1.0, 0.0, 0.065, 0.09),
            wood_note(783.99, 0.0, 0.038, 0.085),
            wood_note(523.25, 0.05, 0.052, 0.085),
        ],
        // Milestone: warm singing bell/marimba fifth up (G5 -> D6) / gentle falling fourth (D5 -> A4).
        "notify" => vec![
            strike(
                &[[783.99, 0.16, 1.0], [1567.98, 0.08, 0.25]],
                0.0,
                0.5,
                0.095,
            ),
            strike(
                &[
                    [1174.66, 0.2, 1.0],
                    [2349.32, 0.1, 0.22],
                    [3520.0, 0.05, 0.08],
                ],
                0.13,
                0.6,
                0.085,
            ),
        ],
        "notifyLow" => vec![
            strike(
                &[[587.33, 0.15, 1.0], [1174.66, 0.06, 0.18]],
                0.0,
                0.48,
                0.085,
            ),
            strike(
                &[[440.0, 0.18, 1.0], [880.0, 0.07, 0.16]],
                0.15,
                0.56,
                0.085,
            ),
        ],
        _ => return None,
    })
}

/// Seconds a part sounds on after its length (its envelope held at nothing).
const TAIL: f64 = 0.02;
/// Seconds of noise the puffs read from, the same every time.
const NOISE: f64 = 0.5;

fn noise(rate: f64) -> Vec<f32> {
    let mut r = Rng::new(0x5f as f64);
    (0..round_usize(rate * NOISE))
        .map(|_| (r.next() * 2.0 - 1.0) as f32)
        .collect()
}

/// A sound of the interface by name, as samples (one channel; `blipSamples`); none: no such blip.
pub fn make(name: &str, rate: f64) -> Option<Vec<f32>> {
    let parts = parts(name)?;
    let end = parts
        .iter()
        .map(|p| p.at() + p.length() + TAIL)
        .fold(f64::NEG_INFINITY, max);
    let mut d = vec![0.0f32; sample_at(end, rate) + 1];
    let mut white: Option<Vec<f32>> = None;
    for p in &parts {
        let first = sample_at(p.at(), rate);
        let last = d.len().min(sample_at(p.at() + p.length() + TAIL, rate));
        match p {
            Part::Hiss {
                cutoff,
                at,
                length,
                gain,
            } => {
                let white = white.get_or_insert_with(|| noise(rate));
                // (The node's own resonance: 1 dB.)
                let n = last.saturating_sub(first).min(white.len());
                let low = node_filter(&white[..n], rate, Filter::Lowpass, *cutoff, 1.0, false);
                for i in first..first + n {
                    let env = sweep(&[*gain, 0.0001], &[0.0, *length], i as f64 / rate - *at);
                    add(&mut d, i, low[i - first] as f64 * env);
                }
            }
            Part::Puff {
                centre,
                q,
                at,
                length,
                gain,
            } => {
                let white = white.get_or_insert_with(|| noise(rate));
                let n = last.saturating_sub(first).min(white.len());
                let band = node_filter(&white[..n], rate, Filter::Bandpass, *centre, *q, false);
                for i in first..first + n {
                    let t = i as f64 / rate - *at;
                    let env = sweep(&[0.0001, *gain, 0.0001], &[0.0, 0.002, *length], t);
                    add(&mut d, i, band[i - first] as f64 * env);
                }
            }
            Part::Strike {
                modes,
                at,
                length,
                gain,
            } => {
                let built: Vec<Mode> = modes
                    .iter()
                    .map(|&[hz, tau, level]| Mode {
                        hz,
                        tau,
                        level,
                        phase: 0.0,
                    })
                    .collect();
                let mut bank = Modal::new(rate, &built);
                let attack = 0.0015;
                let fade_out = 0.008;
                let end_t = *at + *length;
                for i in first..last {
                    let t = i as f64 / rate - *at;
                    let in_env = min(1.0, max(0.0, t / attack));
                    let out_env = min(1.0, max(0.0, (end_t + TAIL - (*at + t)) / fade_out));
                    add(&mut d, i, bank.next() * *gain * in_env * out_env);
                }
            }
            Part::Tone {
                wave: kind,
                from,
                to,
                at,
                length,
                gain,
            } => {
                let mut phase = 0.0;
                for i in first..last {
                    let t = i as f64 / rate - *at;
                    let f = if from == to {
                        *from
                    } else {
                        sweep(&[*from, *to], &[0.0, *length], t)
                    };
                    let env = sweep(&[0.0001, *gain, 0.0001], &[0.0, 0.006, *length], t);
                    add(&mut d, i, env * wave(*kind, phase, f, rate));
                    phase += f / rate;
                }
            }
        }
    }
    Some(d)
}

/// The browser's wave tables hold a period in this many samples (so half as many overtones at most), at the
/// sample rates of sound cards.
const TABLE: f64 = 4096.0;
/// The tables thin out their overtones in steps of a third of an octave.
const STEPS: f64 = 3.0;
/// The square's level: the browser brings each wave's fullest table to a peak of 1, and a square built from
/// overtones overshoots its corners by 18 % (Gibbs), so its flat parts sit at 0.85.
const SQUARE_LEVEL: f64 = 0.8482;

/// A wave at `phase` (in periods) played at `hz`, as a Web Audio `OscillatorNode` makes it: from its
/// overtones, only those under half the sample rate (the last third of an octave of them fading out as the
/// pitch rises), so a high square does not fold back into the band as false tones.
fn wave(kind: Wave, phase: f64, hz: f64, rate: f64) -> f64 {
    let angle = 2.0 * PI * (phase - phase.floor());
    if kind == Wave::Sine {
        return sin(angle);
    }
    // The two tables the pitch lies between: how many overtones each holds, and how far from the fuller to the
    // thinner.
    let lowest = rate / TABLE;
    let range = max(0.0, 1.0 + STEPS * log2(max(hz, lowest / 2.0) / lowest));
    let fuller = ((TABLE / 2.0) * pow(2.0, -range.floor() / STEPS)).floor();
    let thinner = ((TABLE / 2.0) * pow(2.0, -(range.floor() + 1.0) / STEPS)).floor();
    let fade = range - range.floor();
    let mut sum = 0.0;
    let mut n = 1.0;
    while n <= fuller {
        let share = if n <= thinner { 1.0 } else { 1.0 - fade };
        let k = 2.0 / (n * PI);
        let sign = if ((n as i64 - 1) >> 1) & 1 == 1 {
            -1.0
        } else {
            1.0
        };
        sum += share
            * (if kind == Wave::Square {
                2.0 * k
            } else {
                2.0 * k * k * sign
            })
            * sin(n * angle);
        n += 2.0;
    }
    if kind == Wave::Square {
        sum * SQUARE_LEVEL
    } else {
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_blips_are_the_same_every_time() {
        for name in NAMES {
            let a = make(name, 48000.0).unwrap();
            assert!(!a.is_empty());
            assert_eq!(a, make(name, 48000.0).unwrap(), "{name}");
            assert!(!parts(name).unwrap().iter().any(|p| matches!(
                p,
                Part::Tone {
                    wave: Wave::Square,
                    ..
                }
            )));
        }
        assert_eq!(make("nothing", 48000.0), None);
    }
}
