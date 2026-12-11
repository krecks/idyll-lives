//! Synthesised instruments and studio reverb/body processing for `music`.
//!
//! Classic voices (`Pluck`, `Strum`, `Bass`, `Pad`, `Kick`, `Clap`, `Hat`) keep their exact original behaviour for
//! diegetic stereos and radios. Studio jazz/bossa voices (`Piano`, `Rhodes`, `Nylon`, `Sax`, `Flute`, `Vibes`,
//! `Strings`, `Upright`, `Brush`, `Ride`, `Rim`, `JazzKick`) power the Sims-inspired Menu/Neighborhood, Buy, and
//! Build soundtracks without per-sample `sin`/`exp` calls.

use super::{Note, Score, Style, Voice, exp2};
use crate::dsp::m::*;
use crate::dsp::*;
use std::collections::BTreeMap;

/// Gain per voice so every instrument sits balanced in the mix before mastering.
const PLUCK: f64 = 4.07;
const STRUM: f64 = 3.25;
const BASS: f64 = 2.38;
const PAD: f64 = 1.33;
const KICK: f64 = 0.715;
const CLAP: f64 = 4.08;
const HAT: f64 = 2.25;

const PIANO: f64 = 1.44;
const RHODES: f64 = 1.18;
const NYLON: f64 = 3.55;
const SAX: f64 = 0.96;
const FLUTE: f64 = 1.05;
const VIBES: f64 = 1.18;
const STRINGS: f64 = 0.72;
const UPRIGHT: f64 = 2.65;
const BRUSH: f64 = 1.75;
const RIDE: f64 = 1.18;
const RIM: f64 = 1.45;
const JAZZ_KICK: f64 = 0.92;

/// Number of `Voice` variants (used for per-voice variant counters): `JazzKick` is the last.
const VOICE_COUNT: usize = Voice::JazzKick as usize + 1;

/// A note's frequency (Hz).
pub(super) fn hz(midi: i64) -> f64 {
    440.0 * exp2((midi - 69) as f64 / 12.0)
}

/// Unit-circle phasor returning `(cos, sin)` each sample without per-sample trig calls, enabling alias-free
/// Chebyshev harmonic synthesis for expressive wind/string voices.
struct Phasor {
    re: f64,
    im: f64,
    c: f64,
    s: f64,
    count: u32,
}

impl Phasor {
    fn new(hz: f64, rate: f64, phase: f64) -> Self {
        let mut p = Self {
            re: cos(phase),
            im: sin(phase),
            c: 1.0,
            s: 0.0,
            count: 0,
        };
        p.set(hz, rate);
        p
    }

    fn set(&mut self, hz: f64, rate: f64) {
        let w = (2.0 * PI * hz) / rate;
        self.c = cos(w);
        self.s = sin(w);
    }

    #[inline]
    fn next_cs(&mut self) -> (f64, f64) {
        let out = (self.re, self.im);
        let re = self.re * self.c - self.im * self.s;
        self.im = self.re * self.s + self.im * self.c;
        self.re = re;
        self.count += 1;
        if self.count == 1024 {
            self.count = 0;
            let g = 1.5 - 0.5 * (self.re * self.re + self.im * self.im);
            self.re *= g;
            self.im *= g;
        }
        out
    }
}

/// White noise as it is at 48 kHz: at a higher rate, nothing much over 22 kHz (`top`, made by `white_top`).
fn white(r: &mut Rng, top: &mut Option<Biquad>) -> f64 {
    let w = r.next() * 2.0 - 1.0;
    match top {
        Some(f) => f.run(w),
        None => w,
    }
}

/// The low-pass `white` needs at `rate` (none up to 48 kHz).
fn white_top(rate: f64) -> Option<Biquad> {
    (rate > 48000.0).then(|| Biquad::with(rate, Filter::Lowpass, 22000.0, 0.7))
}

/// Smooth cosine-shaped attack and linear damper/key release envelope at sample `j` of `len`.
#[inline]
fn gate_env(j: usize, len: usize, attack_s: f64, release_s: f64, rate: f64) -> f64 {
    let att_n = max(1.0, attack_s * rate);
    let att = if (j as f64) < att_n {
        let u = j as f64 / att_n;
        u * u * (3.0 - 2.0 * u)
    } else {
        1.0
    };
    let rem = (len - j) as f64;
    let rel_n = max(1.0, release_s * rate);
    let rel = if rem < rel_n {
        let u = rem / rel_n;
        u * u * (3.0 - 2.0 * u)
    } else {
        1.0
    };
    att * rel
}

/// A note's sound, as its voice plays it at `rate` (`f` Hz, held `held` s, at `level`), its noise drawn from `r`.
fn voice(v: Voice, f: f64, held: f64, level: f64, rate: f64, r: &mut Rng) -> Vec<f32> {
    let sized = |secs: f64| vec![0.0f32; round_usize(secs * rate)];
    match v {
        Voice::Pluck | Voice::Strum => {
            let (string, secs, gain) = if v == Voice::Pluck {
                let tau = 0.35 + 0.25 * min(2.0, held);
                let string = Pluck {
                    hz: f,
                    tau,
                    dull: 0.3,
                    soft: 0.45 - 0.25 * level,
                    place: 0.18,
                };
                (string, min(5.0 * tau, 2.5), PLUCK)
            } else {
                let string = Pluck {
                    hz: f,
                    tau: 0.22,
                    dull: 0.38,
                    soft: 0.5,
                    place: 0.12,
                };
                (string, 5.0 * 0.22, STRUM)
            };
            let mut d = string.play(rate, secs, r);
            for x in d.iter_mut() {
                *x = (*x as f64 * level * gain) as f32;
            }
            d
        }
        Voice::Bass => {
            let secs = min(2.5, held + 0.6);
            let mut d = Pluck {
                hz: f,
                tau: 0.9,
                dull: 0.5,
                soft: 0.75,
                place: 0.3,
            }
            .play(rate, secs, r);
            let mut tone = Osc::new(f, rate, 0.0);
            let mut fall = Decay::new(0.35, 0.5, rate);
            let mut low = Biquad::with(rate, Filter::Lowpass, 700.0, 0.7);
            let n = d.len();
            for (j, x) in d.iter_mut().enumerate() {
                let body = tone.next() * fall.next() * min(1.0, j as f64 / (0.004 * rate));
                let release = min(1.0, (n - j) as f64 / (0.1 * rate));
                *x = (low.run(*x as f64 + body) * release * level * BASS) as f32;
            }
            d
        }
        Voice::Pad => {
            let secs = held + 0.5;
            let mut d = sized(secs);
            let mut phase = [0.0, 0.33, 0.71];
            let dt = [0.996, 1.0, 1.004].map(|k| (f * k) / rate);
            let mut low = Biquad::with(rate, Filter::Lowpass, (3.2 * f).clamp(500.0, 1800.0), 0.7);
            for (j, x) in d.iter_mut().enumerate() {
                let t = j as f64 / rate;
                let mut v = 0.0;
                for (p, step) in phase.iter_mut().zip(dt) {
                    v += saw(*p, step);
                    *p += step;
                    if *p >= 1.0 {
                        *p -= 1.0;
                    }
                }
                let env = min(1.0, t / 0.35) * min(1.0, max(0.0, secs - t) / 0.5);
                *x = (low.run(v * 0.33) * env * level * PAD) as f32;
            }
            d
        }
        Voice::Kick => {
            let mut d = sized(0.5);
            let mut tone = Osc::new(140.0, rate, 0.0);
            let mut glide = Decay::new(95.0, 0.025, rate);
            let mut fall = Decay::new(1.0, 0.15, rate);
            let click = 0.003 * rate;
            let drive = tanh(1.5);
            for (j, x) in d.iter_mut().enumerate() {
                let bend = glide.next();
                if j % 8 == 0 {
                    tone.set(45.0 + bend, rate);
                }
                let mut v = tone.next() * fall.next() * min(1.0, j as f64 / (0.0008 * rate));
                if (j as f64) < click {
                    v += (r.next() * 2.0 - 1.0) * 0.25 * (1.0 - j as f64 / click);
                }
                *x = (tanh(1.5 * v) / drive * level * KICK) as f32;
            }
            d
        }
        Voice::Clap => {
            let mut d = sized(0.3);
            let mut band = Biquad::with(rate, Filter::Bandpass, 1100.0, 0.9);
            let mut top = white_top(rate);
            let mut high = Biquad::with(rate, Filter::Highpass, 600.0, 0.7);
            let slaps = [0.0, 0.011, 0.022].map(|s| round_usize(s * rate));
            let mut slap = [0.7, 0.8, 1.0].map(|l| Decay::new(l, 0.004, rate));
            let tail_from = round_usize(0.03 * rate);
            let mut tail = Decay::new(0.55, 0.07, rate);
            for (j, x) in d.iter_mut().enumerate() {
                let w = high.run(band.run(white(r, &mut top)));
                let mut env = 0.0;
                for (at, s) in slaps.iter().zip(slap.iter_mut()) {
                    if j >= *at {
                        env += s.next();
                    }
                }
                if j >= tail_from {
                    env += tail.next();
                }
                *x = (w * env * level * CLAP) as f32;
            }
            d
        }
        Voice::Hat => {
            let mut d = sized(0.15);
            let mut high = Biquad::with(rate, Filter::Highpass, 7500.0, 0.8);
            let mut top = white_top(rate);
            let mut tick = Decay::new(0.7, 0.006, rate);
            let mut shimmer = Decay::new(0.3, 0.035, rate);
            for x in d.iter_mut() {
                let w = high.run(white(r, &mut top));
                *x = (w * (tick.next() + shimmer.next()) * level * HAT) as f32;
            }
            d
        }
        Voice::Piano => {
            // Concert acoustic grand piano: rich inharmonic partial profile (strong warm 2nd & 3rd
            // harmonics, velocity-scaled upper overtones), dual-stage prompt/aftersound decay,
            // three-string unison chorus shimmer, soft wooden felt hammer strike, and warm soundboard
            // resonance.
            let secs = min(3.4, held + 0.75);
            let mut d = sized(secs);
            let n = d.len();
            let tau_base = 0.62 + 1.95 * exp(-f / 290.0);
            let bright = (0.28 + 0.72 * level).clamp(0.24, 1.0);
            let stiffness = 0.00013 * min(4.2, pow(f / 261.63, 0.85));
            // Realistic felted acoustic grand relative weights: generous fundamental & 2nd/3rd give
            // wooden Steinway warmth while upper partials soften smoothly with pitch.
            let weights = [1.0, 0.72, 0.38, 0.20, 0.11, 0.062, 0.034, 0.018];
            let mut modes = Vec::with_capacity(14);
            for (idx, &w) in weights.iter().enumerate() {
                let kf = (idx + 1) as f64;
                let partial = f * kf * sqrt(1.0 + stiffness * kf * kf);
                if partial >= 0.41 * rate {
                    break;
                }
                let felt_warm = 1.0 / (1.0 + 0.00065 * f * (kf - 1.0));
                let amp = w * felt_warm * pow(bright, (kf - 1.0) * 0.52);
                // Sustained horizontal-polarization aftersound.
                modes.push(Mode {
                    hz: partial,
                    tau: tau_base / (1.0 + 0.50 * (kf - 1.0)),
                    level: amp * 0.76,
                    phase: 0.18 * kf,
                });
                // Fast vertical-polarization hammer prompt ping on lower partials.
                if idx < 4 {
                    modes.push(Mode {
                        hz: partial * 1.0003,
                        tau: min(0.22, tau_base * 0.20) / (1.0 + 0.30 * (kf - 1.0)),
                        level: amp * 0.28 * bright,
                        phase: 0.9 + 0.3 * kf,
                    });
                }
            }
            // Three-string unison chorus beating on mid and upper registers.
            if f >= 115.0 {
                modes.push(Mode {
                    hz: f * 1.00058,
                    tau: tau_base * 0.97,
                    level: 0.32,
                    phase: 1.4,
                });
                modes.push(Mode {
                    hz: f * 0.99952,
                    tau: tau_base * 0.94,
                    level: 0.24,
                    phase: 3.1,
                });
                let p2 = f * 2.0011 * sqrt(1.0 + 4.0 * stiffness);
                if p2 < 0.41 * rate {
                    modes.push(Mode {
                        hz: p2,
                        tau: tau_base * 0.64,
                        level: 0.18 * bright / (1.0 + 0.00065 * f),
                        phase: 2.2,
                    });
                }
            }
            let mut bank = Modal::new(rate, &modes);
            let mut wood_hit =
                Biquad::with(rate, Filter::Lowpass, min(920.0, 1.2 * f + 260.0), 0.85);
            let mut felt_hit =
                Biquad::with(rate, Filter::Bandpass, min(1550.0, 1.6 * f + 280.0), 1.05);
            let mut wood_env = Decay::new(0.11 * (0.35 + level), 0.0085, rate);
            let mut felt_env = Decay::new(0.052 * bright, 0.0042, rate);
            let mut top = white_top(rate);
            let mut body_res = Biquad::with(rate, Filter::Bandpass, 225.0, 0.72);
            let mut lp = Biquad::with(
                rate,
                Filter::Lowpass,
                ((2.2 + 2.5 * level) * f + 680.0).clamp(1150.0, 3900.0),
                0.7,
            );
            for (j, x) in d.iter_mut().enumerate() {
                let wn = white(r, &mut top);
                let hammer =
                    wood_hit.run(wn) * wood_env.next() + felt_hit.run(wn) * felt_env.next();
                let raw = bank.next() * 0.42 + hammer;
                let warm = lp.run(raw) + 0.19 * body_res.run(raw);
                let env = gate_env(j, n, 0.0036, 0.13, rate);
                *x = (warm * env * level * PIANO) as f32;
            }
            d
        }
        Voice::Rhodes => {
            // Silky Suitcase Rhodes electric piano: warm fundamental + velvet 2nd harmonic + gentle bell
            // tine ping, subtle stereo-style amp tremolo shimmer, and warm tube saturation.
            let secs = min(3.0, held + 0.65);
            let mut d = sized(secs);
            let n = d.len();
            let tau = min(2.4, 0.85 + held * 0.85);
            let bright = (0.35 + 0.65 * level).clamp(0.3, 1.0);
            let mut modes = Vec::with_capacity(5);
            modes.push(Mode {
                hz: f,
                tau,
                level: 1.0,
                phase: 0.0,
            });
            for (mul, t_mul, lvl, ph) in [
                (2.0, 0.52, 0.34 * bright, 0.35),
                (3.0, 0.26, 0.11 * bright, 1.05),
                (6.0, 0.025, 0.075 * bright, 0.2),
            ] {
                let p = f * mul;
                if p < 0.41 * rate {
                    modes.push(Mode {
                        hz: p,
                        tau: if t_mul < 0.1 { t_mul } else { tau * t_mul },
                        level: lvl,
                        phase: ph,
                    });
                }
            }
            let mut bank = Modal::new(rate, &modes);
            let mut trem = Osc::new(3.8, rate, 0.4);
            let mut lp = Biquad::with(rate, Filter::Lowpass, 2800.0, 0.7);
            let drive = tanh(1.25);
            for (j, x) in d.iter_mut().enumerate() {
                let env = gate_env(j, n, 0.0035, 0.11, rate);
                let tr = 0.91 + 0.09 * trem.next();
                let v = tanh(1.25 * lp.run(bank.next() * 0.56)) / drive;
                *x = (v * tr * env * level * RHODES) as f32;
            }
            d
        }
        Voice::Nylon => {
            // Fingerpicked nylon-string bossa guitar: warm flesh-plucked string with mellow wooden body.
            let tau = 0.48 + 0.25 * min(2.0, held);
            let secs = min(2.5, held + 0.55);
            let mut d = Pluck {
                hz: f,
                tau,
                dull: 0.46,
                soft: 0.75 - 0.12 * level,
                place: 0.26,
            }
            .play(rate, secs, r);
            let mut warm = Biquad::with(rate, Filter::Lowpass, 3100.0, 0.7);
            let n = d.len();
            for (j, x) in d.iter_mut().enumerate() {
                let rel = min(1.0, (n - j) as f64 / (0.06 * rate));
                *x = (warm.run(*x as f64) * rel * level * NYLON) as f32;
            }
            d
        }
        Voice::Sax => {
            // Velvety smooth jazz tenor/alto saxophone (Stan Getz / Marc Russo vibe): alias-free Chebyshev
            // harmonics sculpted dynamically by breath pressure so soft attacks stay pure and full tones
            // bloom warmly without oboe-like nasal buzz; expressive phrasing arch, gentle upward entry
            // scoop, synchronized pitch+breath vibrato on held notes, warm chest formant, and soft air.
            let secs = held + 0.20;
            let mut d = sized(secs);
            let n = d.len();
            let mut ph = Phasor::new(f, rate, 0.0);
            let mut vib_osc = Osc::new(5.1, rate, 0.0);
            let mut chest =
                Biquad::with(rate, Filter::Bandpass, (1.15 * f).clamp(360.0, 640.0), 0.8);
            let mut velvet = Biquad::with(
                rate,
                Filter::Bandpass,
                (1.85 * f).clamp(680.0, 1080.0),
                0.75,
            );
            let mut lp = Biquad::with(rate, Filter::Lowpass, (2.75 * f).clamp(980.0, 2150.0), 0.7);
            let mut breath_bp = Biquad::with(rate, Filter::Bandpass, 1550.0, 0.75);
            let mut breath_atk = Decay::new(0.068, 0.055, rate);
            let mut top = white_top(rate);
            let allow_vib = held >= 0.42;
            let mut cur_hz = f;
            let drive = tanh(1.18);
            for (j, x) in d.iter_mut().enumerate() {
                let t = j as f64 / rate;
                let vib_sig = vib_osc.next();
                let vib_env = if allow_vib {
                    min(1.0, max(0.0, t - 0.22) / 0.26)
                } else {
                    0.0
                };
                if j % 16 == 0 {
                    let scoop = -0.012 * exp(-t / 0.028);
                    cur_hz = f * (1.0 + scoop + 0.0046 * vib_env * vib_sig);
                    ph.set(cur_hz, rate);
                }
                let (c, s) = ph.next_cs();
                // Lyrical breath phrasing arch peaking around 1/3 of the note and tapering warmly.
                let p = min(1.0, t / max(0.10, held));
                let peak = 6.75 * p * (1.0 - p) * (1.0 - p);
                let arch = 0.56 + 0.44 * peak;
                let press = arch * (0.55 + 0.45 * level);
                let c2 = c * c;
                let h1 = s;
                let h2 = 2.0 * s * c;
                let h3 = s * (4.0 * c2 - 1.0);
                let h4 = 4.0 * s * c * (2.0 * c2 - 1.0);
                let h5 = s * (16.0 * c2 * c2 - 12.0 * c2 + 1.0);
                // Band-limit upper Chebyshev harmonics cleanly at lower sample rates.
                let mut tone = h1 + (0.48 + 0.28 * press) * h2;
                if 3.0 * cur_hz < 0.41 * rate {
                    tone += 0.21 * press * h3;
                }
                if 4.0 * cur_hz < 0.41 * rate {
                    tone += 0.095 * press * press * h4;
                }
                if 5.0 * cur_hz < 0.41 * rate {
                    tone += 0.032 * press * press * h5;
                }
                let warm_bore = tanh(1.18 * tone * 0.65) / drive;
                let shaped = 0.66 * lp.run(warm_bore)
                    + 0.22 * chest.run(warm_bore)
                    + 0.14 * velvet.run(warm_bore);
                let air = breath_bp.run(white(r, &mut top)) * (0.022 * arch + breath_atk.next());
                let breath_vib = 1.0 + 0.05 * vib_env * vib_sig;
                let env = gate_env(j, n, 0.064, 0.11, rate) * arch * breath_vib;
                *x = ((shaped * 0.68 + air) * env * level * SAX) as f32;
            }
            d
        }
        Voice::Flute => {
            // Warm breathy jazz flute: pure velvety fundamental, soft 2nd & delicate 3rd harmonic,
            // airy embouchure chiff on attack, and graceful delayed vibrato on sustained notes.
            let secs = held + 0.16;
            let mut d = sized(secs);
            let n = d.len();
            let mut ph = Phasor::new(f, rate, 0.0);
            let mut vib_osc = Osc::new(5.1, rate, 0.7);
            let mut chiff_bp =
                Biquad::with(rate, Filter::Bandpass, (2.4 * f).clamp(1600.0, 3600.0), 1.4);
            let mut chiff_env = Decay::new(0.085, 0.032, rate);
            let mut top = white_top(rate);
            let allow_vib = held >= 0.38;
            let mut cur_hz = f;
            for (j, x) in d.iter_mut().enumerate() {
                let t = j as f64 / rate;
                let vib_sig = vib_osc.next();
                if j % 16 == 0 {
                    let scoop = -0.007 * exp(-t / 0.02);
                    let vib_depth = if allow_vib {
                        0.0046 * min(1.0, max(0.0, t - 0.18) / 0.22)
                    } else {
                        0.0
                    };
                    cur_hz = f * (1.0 + scoop + vib_depth * vib_sig);
                    ph.set(cur_hz, rate);
                }
                let (c, s) = ph.next_cs();
                let pos = min(1.0, t / max(0.08, held));
                let bloom = 0.78 + 0.22 * sin(PI * pos);
                let mut tone = s;
                if 2.0 * cur_hz < 0.41 * rate {
                    tone += 0.26 * bloom * (2.0 * s * c);
                }
                if 3.0 * cur_hz < 0.41 * rate {
                    tone += 0.065 * bloom * s * (4.0 * c * c - 1.0);
                }
                let air = chiff_bp.run(white(r, &mut top)) * (0.015 + chiff_env.next());
                let env = gate_env(j, n, 0.042, 0.085, rate) * bloom;
                *x = ((tone * 0.52 + air) * env * level * FLUTE) as f32;
            }
            d
        }
        Voice::Vibes => {
            // Mid-century 50s/60s lounge jazz vibraphone: warm struck aluminum bar with soft yarn mallet
            // thump, classic 4th-harmonic shimmer that fades swiftly, and gentle 4.4 Hz motor tremolo.
            let secs = min(3.2, held + 0.9);
            let mut d = sized(secs);
            let n = d.len();
            let tau = min(2.6, 1.1 + held * 0.7);
            let mut modes = Vec::with_capacity(4);
            modes.push(Mode {
                hz: f,
                tau,
                level: 1.0,
                phase: 0.0,
            });
            for (mul, t_abs, lvl, ph) in [
                (4.0, 0.22, 0.20 * (0.4 + 0.6 * level), 0.6),
                (10.0, 0.022, 0.055 * level, 1.8),
            ] {
                let p = f * mul;
                if p < 0.41 * rate {
                    modes.push(Mode {
                        hz: p,
                        tau: t_abs,
                        level: lvl,
                        phase: ph,
                    });
                }
            }
            let mut bank = Modal::new(rate, &modes);
            let mut motor = Osc::new(4.4, rate, 0.2);
            let mut mallet = Biquad::with(rate, Filter::Lowpass, 950.0, 0.8);
            let mut mallet_env = Decay::new(0.11 * level, 0.006, rate);
            let mut top = white_top(rate);
            for (j, x) in d.iter_mut().enumerate() {
                let env = gate_env(j, n, 0.004, 0.16, rate);
                let tr = 0.86 + 0.14 * motor.next();
                let thump = mallet.run(white(r, &mut top)) * mallet_env.next();
                *x = ((bank.next() * 0.55 * tr + thump) * env * level * VIBES) as f32;
            }
            d
        }
        Voice::Strings => {
            // Hushed warm chamber string ensemble pad: three softly detuned Chebyshev-warmed bowed voices
            // through a dark cello/viola body lowpass with slow expressive bow swell.
            let secs = held + 0.75;
            let mut d = sized(secs);
            let n = d.len();
            let mut p1 = Phasor::new(f * 0.9972, rate, 0.1);
            let mut p2 = Phasor::new(f, rate, 1.9);
            let mut p3 = Phasor::new(f * 1.0029, rate, 3.7);
            let mut lp = Biquad::with(rate, Filter::Lowpass, (2.6 * f).clamp(620.0, 1750.0), 0.7);
            let mut body = Biquad::with(rate, Filter::Bandpass, 380.0, 0.8);
            let allow_h3 = 3.0 * f < 0.41 * rate;
            let allow_h4 = 4.0 * f < 0.41 * rate;
            for (j, x) in d.iter_mut().enumerate() {
                let mut sum = 0.0;
                for p in [&mut p1, &mut p2, &mut p3] {
                    let (c, s) = p.next_cs();
                    let c2 = c * c;
                    let mut v = s + 0.56 * (2.0 * s * c);
                    if allow_h3 {
                        v += 0.28 * s * (4.0 * c2 - 1.0);
                    }
                    if allow_h4 {
                        v += 0.13 * 4.0 * s * c * (2.0 * c2 - 1.0);
                    }
                    sum += v;
                }
                let raw = sum * 0.20;
                let warm = lp.run(raw) + 0.16 * body.run(raw);
                let env = gate_env(j, n, 0.34, 0.52, rate);
                *x = (warm * env * level * STRINGS) as f32;
            }
            d
        }
        Voice::Upright => {
            // Deep, resonant acoustic upright double bass: woody plucked string, rich round fundamental +
            // warm 2nd harmonic bloom, subtle finger-on-ebony transient, and resonant wooden body.
            let secs = min(2.4, held + 0.4);
            let mut d = Pluck {
                hz: f,
                tau: 0.62,
                dull: 0.58,
                soft: 0.84,
                place: 0.27,
            }
            .play(rate, secs, r);
            let mut fund = Osc::new(f, rate, 0.0);
            let mut over2 = Osc::new(f * 2.0, rate, 0.35);
            let mut over3 = Osc::new(min(0.41 * rate, f * 3.0), rate, 1.1);
            let mut fall_f = Decay::new(0.68, 0.58, rate);
            let mut fall_2 = Decay::new(0.28, 0.24, rate);
            let mut fall_3 = Decay::new(0.10, 0.075, rate);
            let mut finger_bp = Biquad::with(rate, Filter::Bandpass, 860.0, 1.2);
            let mut finger_env = Decay::new(0.11, 0.007, rate);
            let mut top = white_top(rate);
            let mut low = Biquad::with(rate, Filter::Lowpass, 520.0, 0.72);
            let mut wood = Biquad::with(rate, Filter::Bandpass, 145.0, 0.9);
            let n = d.len();
            for (j, x) in d.iter_mut().enumerate() {
                let atk = min(1.0, j as f64 / (0.0055 * rate));
                let body = (fund.next() * fall_f.next()
                    + over2.next() * fall_2.next()
                    + over3.next() * fall_3.next())
                    * atk;
                let fgr = finger_bp.run(white(r, &mut top)) * finger_env.next();
                let raw = *x as f64 * 0.58 + body + fgr;
                let shaped = low.run(raw) + 0.22 * wood.run(raw);
                let rel = min(1.0, (n - j) as f64 / (0.085 * rate));
                *x = (shaped * rel * level * UPRIGHT) as f32;
            }
            d
        }
        Voice::Brush => {
            // Soft jazz wire-brush snare sweep: silky brushed hiss over a whisper of snare drum body.
            let mut d = sized(0.26);
            let mut band = Biquad::with(rate, Filter::Bandpass, 2400.0 + 350.0 * level, 0.65);
            let mut low = Biquad::with(rate, Filter::Lowpass, 4800.0, 0.7);
            let mut shell = Biquad::with(rate, Filter::Bandpass, 245.0, 2.2);
            let mut top = white_top(rate);
            let mut fall = Decay::new(1.0, 0.072 + 0.055 * level, rate);
            let mut shell_fall = Decay::new(0.16, 0.028, rate);
            for (j, x) in d.iter_mut().enumerate() {
                let att = min(1.0, j as f64 / (0.022 * rate));
                let wn = white(r, &mut top);
                let swish = low.run(band.run(wn)) * fall.next();
                let drum = shell.run(wn) * shell_fall.next();
                *x = ((swish + drum) * att * level * BRUSH) as f32;
            }
            d
        }
        Voice::Ride => {
            // Warm, dark jazz ride cymbal (Zildjian K vibe): soft wooden stick ping + dark bronze wash.
            let mut d = sized(0.36);
            let mut modes = Vec::with_capacity(4);
            for (hz, tau, lvl, ph) in [
                (2680.0, 0.095, 0.30, 0.2),
                (3940.0, 0.075, 0.24, 1.5),
                (5420.0, 0.055, 0.18, 2.9),
                (7180.0, 0.040, 0.12, 4.3),
            ] {
                if hz < 0.42 * rate {
                    modes.push(Mode {
                        hz,
                        tau,
                        level: lvl,
                        phase: ph,
                    });
                }
            }
            let mut ping = Modal::new(rate, &modes);
            let mut wash = Biquad::with(rate, Filter::Bandpass, 6200.0, 0.85);
            let mut tip = Biquad::with(rate, Filter::Bandpass, 3100.0, 1.8);
            let mut top = white_top(rate);
            let mut wash_env = Decay::new(0.42, 0.085, rate);
            let mut tip_env = Decay::new(0.28, 0.006, rate);
            for (j, x) in d.iter_mut().enumerate() {
                let att = min(1.0, j as f64 / (0.0018 * rate));
                let wn = white(r, &mut top);
                let air = wash.run(wn) * wash_env.next() + tip.run(wn) * tip_env.next();
                *x = ((ping.next() * 0.34 + air) * att * level * RIDE) as f32;
            }
            d
        }
        Voice::Rim => {
            // Warm maple bossa cross-stick clave.
            let mut d = sized(0.09);
            let mut modes = Vec::with_capacity(3);
            for (hz, tau, lvl, ph) in [
                (710.0, 0.015, 1.0, 0.0),
                (1260.0, 0.011, 0.56, 1.1),
                (2050.0, 0.007, 0.26, 2.5),
            ] {
                if hz < 0.42 * rate {
                    modes.push(Mode {
                        hz,
                        tau,
                        level: lvl,
                        phase: ph,
                    });
                }
            }
            let mut wood = Modal::new(rate, &modes);
            let mut click_bp = Biquad::with(rate, Filter::Bandpass, 2300.0, 1.3);
            let mut click_env = Decay::new(0.24, 0.0022, rate);
            let mut top = white_top(rate);
            for (j, x) in d.iter_mut().enumerate() {
                let att = min(1.0, j as f64 / (0.0006 * rate));
                let clk = click_bp.run(white(r, &mut top)) * click_env.next();
                *x = ((wood.next() * 0.56 + clk) * att * level * RIM) as f32;
            }
            d
        }
        Voice::JazzKick => {
            // Feathered, warm acoustic jazz bass drum: soft felt beater thump that sits gently beneath the
            // upright bass without competing with it.
            let mut d = sized(0.32);
            let mut tone = Osc::new(92.0, rate, 0.0);
            let mut glide = Decay::new(36.0, 0.022, rate);
            let mut fall = Decay::new(1.0, 0.11, rate);
            let mut felt = Biquad::with(rate, Filter::Lowpass, 420.0, 0.75);
            let mut felt_env = Decay::new(0.18, 0.012, rate);
            let mut top = white_top(rate);
            for (j, x) in d.iter_mut().enumerate() {
                let bend = glide.next();
                if j % 8 == 0 {
                    tone.set(54.0 + bend, rate);
                }
                let att = min(1.0, j as f64 / (0.003 * rate));
                let body = tone.next() * fall.next();
                let beater = felt.run(white(r, &mut top)) * felt_env.next();
                *x = ((body + beater) * att * level * JAZZ_KICK) as f32;
            }
            d
        }
    }
}

/// `sound` added into `d` from `start`, round the loop's end into its start, at `gain`.
fn mix_in_wrap(d: &mut [f32], start: usize, sound: &[f32], gain: f64) {
    let n = d.len();
    let mut from = 0;
    let mut at = start % n;
    while from < sound.len() {
        let run = (sound.len() - from).min(n - at);
        for (o, &v) in d[at..at + run].iter_mut().zip(&sound[from..from + run]) {
            *o = (*o as f64 + v as f64 * gain) as f32;
        }
        from += run;
        at = 0;
    }
}

/// `sound` added into linear buffer `d` starting at signed sample offset `start` (clipping to `0..d.len()`).
fn mix_in_linear(d: &mut [f32], start: isize, sound: &[f32], gain: f64) {
    let n = d.len() as isize;
    let s_end = start + sound.len() as isize;
    if s_end <= 0 || start >= n {
        return;
    }
    let from = (-start).max(0) as usize;
    let dst_start = start.max(0) as usize;
    let count = (s_end.min(n) - start.max(0)) as usize;
    for (o, &v) in d[dst_start..dst_start + count]
        .iter_mut()
        .zip(&sound[from..from + count])
    {
        *o = (*o as f64 + v as f64 * gain) as f32;
    }
}

/// One damped comb filter for the studio stereo reverb.
struct Comb {
    buf: Vec<f64>,
    idx: usize,
    g: f64,
    damp_a: f64,
    lp: f64,
}

impl Comb {
    fn new(delay_ms: f64, rt60: f64, damp_hz: f64, rate: f64) -> Self {
        let len = round_usize(delay_ms * 0.001 * rate).max(2);
        let delay_s = len as f64 / rate;
        let g = exp(-3.0 * delay_s / rt60);
        let damp_a = exp(-2.0 * PI * min(damp_hz, 0.42 * rate) / rate);
        Self {
            buf: vec![0.0; len],
            idx: 0,
            g,
            damp_a,
            lp: 0.0,
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let y = self.buf[self.idx];
        self.lp = (1.0 - self.damp_a) * y + self.damp_a * self.lp;
        self.buf[self.idx] = x + self.g * self.lp;
        self.idx += 1;
        if self.idx == self.buf.len() {
            self.idx = 0;
        }
        y
    }
}

/// One unitary Schroeder allpass diffuser for the studio stereo reverb.
struct Allpass {
    buf: Vec<f64>,
    idx: usize,
    g: f64,
}

impl Allpass {
    fn new(delay_ms: f64, g: f64, rate: f64) -> Self {
        let len = round_usize(delay_ms * 0.001 * rate).max(2);
        Self {
            buf: vec![0.0; len],
            idx: 0,
            g,
        }
    }

    #[inline]
    fn tick(&mut self, x: f64) -> f64 {
        let d = self.buf[self.idx];
        let y = -self.g * x + d;
        self.buf[self.idx] = x + self.g * y;
        self.idx += 1;
        if self.idx == self.buf.len() {
            self.idx = 0;
        }
        y
    }
}

/// Lush, rate-invariant warm studio stereo reverb (early reflections + 4 parallel damped combs + 2 allpass
/// diffusers per channel). When `wrap` is true, primes the reverb state with the final 3.2 s of the buffer so
/// full-track loops wrap cleanly with zero seam discontinuity.
fn studio_reverb(s: &mut Stereo, rate: f64, wet: f64, rt60: f64, damp_hz: f64, wrap: bool) {
    let n = s.left.len();
    if n == 0 || wet <= 0.0 {
        return;
    }
    let mut combs_l = [
        Comb::new(29.7, rt60, damp_hz, rate),
        Comb::new(37.1, rt60, damp_hz, rate),
        Comb::new(41.1, rt60, damp_hz, rate),
        Comb::new(43.7, rt60, damp_hz, rate),
    ];
    let mut combs_r = [
        Comb::new(31.3, rt60, damp_hz, rate),
        Comb::new(38.9, rt60, damp_hz, rate),
        Comb::new(42.3, rt60, damp_hz, rate),
        Comb::new(45.1, rt60, damp_hz, rate),
    ];
    let mut ap_l = [Allpass::new(5.1, 0.5, rate), Allpass::new(1.73, 0.5, rate)];
    let mut ap_r = [Allpass::new(5.3, 0.5, rate), Allpass::new(1.89, 0.5, rate)];

    let mut pre_l = Biquad::with(rate, Filter::Highpass, 140.0, 0.7);
    let mut pre_r = Biquad::with(rate, Filter::Highpass, 140.0, 0.7);
    let mut post_l = Biquad::with(rate, Filter::Lowpass, min(damp_hz * 1.15, 4200.0), 0.7);
    let mut post_r = Biquad::with(rate, Filter::Lowpass, min(damp_hz * 1.15, 4200.0), 0.7);

    // Subtle stereo early reflections (short cross-fed taps).
    let er_d1 = round_usize(0.013 * rate).clamp(1, n - 1);
    let er_d2 = round_usize(0.023 * rate).clamp(1, n - 1);
    let er_d3 = round_usize(0.037 * rate).clamp(1, n - 1);

    let step = |xl: f64,
                xr: f64,
                combs_l: &mut [Comb; 4],
                combs_r: &mut [Comb; 4],
                ap_l: &mut [Allpass; 2],
                ap_r: &mut [Allpass; 2],
                pre_l: &mut Biquad,
                pre_r: &mut Biquad,
                post_l: &mut Biquad,
                post_r: &mut Biquad|
     -> (f64, f64) {
        // Gentle stereo cross-feed into the reverb tank for natural room glue.
        let in_l = pre_l.run(0.72 * xl + 0.28 * xr);
        let in_r = pre_r.run(0.72 * xr + 0.28 * xl);
        let mut wl = 0.0;
        let mut wr = 0.0;
        for c in combs_l.iter_mut() {
            wl += c.tick(in_l);
        }
        for c in combs_r.iter_mut() {
            wr += c.tick(in_r);
        }
        wl *= 0.25;
        wr *= 0.25;
        for a in ap_l.iter_mut() {
            wl = a.tick(wl);
        }
        for a in ap_r.iter_mut() {
            wr = a.tick(wr);
        }
        (post_l.run(wl), post_r.run(wr))
    };

    if wrap {
        let prime = round_usize(3.2 * rate).min(n);
        for i in (n - prime)..n {
            let _ = step(
                s.left[i] as f64,
                s.right[i] as f64,
                &mut combs_l,
                &mut combs_r,
                &mut ap_l,
                &mut ap_r,
                &mut pre_l,
                &mut pre_r,
                &mut post_l,
                &mut post_r,
            );
        }
    }

    // The early reflections read the dry signal up to `er_d3` back, which this loop has overwritten by then, so
    // the last few dry samples are kept aside; a wrapped loop's start reads its end, not yet overwritten.
    let kept = er_d1.max(er_d2).max(er_d3) + 1;
    let mut dry_l = vec![0f32; kept];
    let mut dry_r = vec![0f32; kept];
    for i in 0..n {
        let xl = s.left[i] as f64;
        let xr = s.right[i] as f64;
        let (tl, tr) = step(
            xl,
            xr,
            &mut combs_l,
            &mut combs_r,
            &mut ap_l,
            &mut ap_r,
            &mut pre_l,
            &mut pre_r,
            &mut post_l,
            &mut post_r,
        );
        let get = |dry: &[f32], ch: &[f32], d: usize| -> f64 {
            if i >= d {
                dry[(i - d) % kept] as f64
            } else if wrap {
                ch[i + n - d] as f64
            } else {
                0.0
            }
        };
        let er_l = 0.26 * get(&dry_r, &s.right, er_d1)
            + 0.18 * get(&dry_l, &s.left, er_d2)
            + 0.12 * get(&dry_r, &s.right, er_d3);
        let er_r = 0.26 * get(&dry_l, &s.left, er_d1)
            + 0.18 * get(&dry_r, &s.right, er_d2)
            + 0.12 * get(&dry_l, &s.left, er_d3);
        dry_l[i % kept] = s.left[i];
        dry_r[i % kept] = s.right[i];
        s.left[i] = (xl + wet * (tl + 0.45 * er_l)) as f32;
        s.right[i] = (xr + wet * (tr + 0.45 * er_r)) as f32;
    }
}

/// Apply the acoustic guitar body filter to `strings` and blend into `rest`, then apply studio reverb for
/// jazz styles.
fn finish_bus(style: Style, strings: &Stereo, rest: &mut Stereo, rate: f64, wrap: bool) {
    let n = rest.left.len();
    for c in 0..2 {
        let x = if c == 0 {
            &strings.left
        } else {
            &strings.right
        };
        let air = node_filter(x, rate, Filter::Bandpass, 105.0, 2.5, wrap);
        let top = node_filter(x, rate, Filter::Bandpass, 210.0, 3.0, wrap);
        let out = rest.ch(c);
        for i in 0..n {
            out[i] =
                (out[i] as f64 + 0.8 * x[i] as f64 + 0.5 * air[i] as f64 + 0.35 * top[i] as f64)
                    as f32;
        }
    }
    match style {
        Style::Menu => studio_reverb(rest, rate, 0.28, 1.55, 2800.0, wrap),
        Style::Neighbourhood => studio_reverb(rest, rate, 0.20, 1.15, 3200.0, wrap),
        Style::Buy => studio_reverb(rest, rate, 0.24, 1.35, 2900.0, wrap),
        Style::Build => studio_reverb(rest, rate, 0.30, 1.65, 2600.0, wrap),
        _ => {}
    }
}

fn voice_variants(v: Voice) -> usize {
    match v {
        Voice::Brush | Voice::Ride => 8,
        Voice::Hat | Voice::Clap | Voice::Rim | Voice::JazzKick => 4,
        Voice::Strum | Voice::Nylon => 2,
        _ => 1,
    }
}

fn note_rng(v: Voice, midi: i64, variant: usize) -> Rng {
    Rng::new(
        0xbea7 as f64
            + (v as u8 as f64 + 1.0) * 131_071.0
            + (midi as f64 + 128.0) * 4_099.0
            + (variant as f64 + 1.0) * 977.0,
    )
}

/// The notes `at` places (a sample offset into `n` samples; `None` leaves the note out), each on its voice, the
/// strings through the instrument's body and studio reverb: wrapped round the loop's end when `wrap`.
fn render(
    piece: &Score,
    rate: f64,
    n: usize,
    wrap: bool,
    at: impl Fn(&Note) -> Option<isize>,
) -> Stereo {
    let mut strings = Stereo {
        left: vec![0.0; n],
        right: vec![0.0; n],
    };
    let mut rest = strings.clone();
    let beat = 60.0 / piece.bpm;
    // A soundtrack note's sound comes from its own generator, so a section alone sounds as in the whole piece.
    let own_rng = piece.style.is_soundtrack();
    let mut r = Rng::new(0xbea7 as f64 + piece.notes.len() as f64);
    let mut made: BTreeMap<(u8, i64, u64, u64, usize), Vec<f32>> = BTreeMap::new();
    let mut count = [0usize; VOICE_COUNT];
    for note in &piece.notes {
        let v = note.voice;
        let k = count[v as usize];
        count[v as usize] += 1;
        let Some(start) = at(note) else { continue };
        let variant = k % voice_variants(v);
        let held = note.len * beat;
        let key = (
            v as u8,
            note.midi,
            held.to_bits(),
            note.level.to_bits(),
            variant,
        );
        let sound = made.entry(key).or_insert_with(|| {
            if own_rng {
                let mut nr = note_rng(v, note.midi, variant);
                voice(v, hz(note.midi), held, note.level, rate, &mut nr)
            } else {
                voice(v, hz(note.midi), held, note.level, rate, &mut r)
            }
        });
        let (l, rr) = gains(note.pan);
        let bus = if matches!(v, Voice::Pluck | Voice::Strum | Voice::Bass | Voice::Nylon) {
            &mut strings
        } else {
            &mut rest
        };
        if wrap {
            mix_in_wrap(&mut bus.left, start as usize, sound, l);
            mix_in_wrap(&mut bus.right, start as usize, sound, rr);
        } else {
            mix_in_linear(&mut bus.left, start, sound, l);
            mix_in_linear(&mut bus.right, start, sound, rr);
        }
    }
    drop(made);
    finish_bus(piece.style, &strings, &mut rest, rate, wrap);
    rest
}

/// The whole piece played: the mix before the loudspeaker, wrapped cleanly for a seamless loop.
pub(super) fn play(piece: &Score, rate: f64) -> Stereo {
    let n = round_usize(super::seconds(piece) * rate);
    let beat = 60.0 / piece.bpm;
    render(piece, rate, n, true, |note| {
        Some(round_usize(note.at * beat * rate) as isize)
    })
}

/// Renders a single bar-aligned section `[bar_start..bar_end)` of `piece` with a 5.0 s preroll of preceding
/// notes (wrapping modulo the full piece duration at the start of section 0) so tails, body filters, and studio
/// reverb carry seamlessly across every section boundary without synthesizing the full 3-minute track.
pub(super) fn play_section(
    piece: &Score,
    bar_start: usize,
    bar_end: usize,
    rate: f64,
) -> (Stereo, usize) {
    const PREROLL_S: f64 = 5.0;
    let beat = 60.0 / piece.bpm;
    let total_s = super::seconds(piece);
    let total_n = round_usize(total_s * rate);
    let start_s = (bar_start * piece.meter) as f64 * beat;
    let end_s = (bar_end * piece.meter) as f64 * beat;
    let start_idx = round_usize(start_s * rate);
    let end_idx = round_usize(end_s * rate).min(total_n);
    let sec_n = end_idx.saturating_sub(start_idx);
    let pre_n = round_usize(PREROLL_S * rate);

    let win_start = start_s - PREROLL_S;
    let win_end = end_s;
    let rest = render(piece, rate, pre_n + sec_n, false, |note| {
        let note_s = note.at * beat;
        // Include notes whose onset falls inside `[win_start, win_end)`, accounting for wrap across piece end
        // when rendering section 0 (where `win_start < 0`).
        let rel_s = if note_s >= win_start && note_s < win_end {
            note_s - win_start
        } else if win_start < 0.0 && note_s >= total_s + win_start {
            note_s - total_s - win_start
        } else {
            return None;
        };
        Some(js_round(rel_s * rate) as isize)
    });
    (rest, pre_n)
}

/// Master a jazz section or full piece with warm loudspeaker filtering, subtle console saturation, consistent
/// piece gain (preserving natural quiet-vs-loud musical dynamics across sections!), and soft peak ceiling.
pub(super) fn master_jazz(
    raw: Stereo,
    style: Style,
    rate: f64,
    wrap: bool,
    trim_from: usize,
) -> Stereo {
    let cutoff = match style {
        Style::Neighbourhood | Style::Buy => 8200.0,
        _ => 7200.0,
    };
    let mut left = node_filter(&raw.left, rate, Filter::Lowpass, cutoff, -3.01, wrap);
    let mut right = node_filter(&raw.right, rate, Filter::Lowpass, cutoff, -3.01, wrap);
    drop(raw);
    let gain = match style {
        Style::Menu => 0.52,
        Style::Neighbourhood => 0.44,
        Style::Buy => 0.46,
        Style::Build => 0.54,
        _ => 0.45,
    };
    let shape = |v: f32| -> f32 {
        let x = v as f64 * gain;
        // Gentle console warmth + smooth soft ceiling above 0.72 so peaks stay cleanly under 1.0.
        let a = x.abs();
        let y = if a <= 0.72 {
            x
        } else {
            x.signum() * (0.72 + 0.25 * tanh((a - 0.72) / 0.25))
        };
        y as f32
    };
    for ch in [&mut left, &mut right] {
        ch.drain(..trim_from);
        for v in ch.iter_mut() {
            *v = shape(*v);
        }
    }
    Stereo { left, right }
}
