//! Faces as morph weights: ARKit face units and the voice engine's visemes, authored as shapes of the residents'
//! generated faces (lids, brows, lips, teeth, tongue): a port of characters/face.ts (S-03).
//!
//! An expression is a mood (`MOODS`: whole-face recipes, one per emotion) plus a small `Face` of adjustments (a
//! resting smile, lids, gaze). Both mix into a target the face settles towards channel by channel, so moods blend
//! into each other. Blinks, the lids following the eyes and speech go on top unsmoothed. Each frame the strongest
//! `MORPH_PAIRS` channels go into the Sim's row of the pose texture.

use super::data::MorphSet;
use crate::char_layout::MORPH_PAIRS;
use client_base::noise::hash_int;
use std::collections::HashMap;

/// The voice engine's viseme names, in its order (`client_media::visemes::VISEMES`; a test holds the two equal).
pub const VISEMES: [&str; 15] = [
    "sil", "PP", "FF", "TH", "DD", "kk", "CH", "SS", "nn", "RR", "aa", "E", "I", "O", "U",
];

/// Facial adjustments (all roughly 0..1): smile / frown (lip corners up / down), smirk (one-sided smile, + left, -
/// right), wide (corners apart, negative = pucker), jaw (mouth open), browUp, browIn (inner ends up: worry,
/// sadness), browDown (frown, anger), lidU (upper lids: + droop, - wide open), lidL (lower lids raised: squint, the
/// eyes of a real smile), gazeDown, sneer (nose wrinkled: disgust), press (lips pressed together: tension, holding
/// back). `mood` names a whole face from `MOODS` the adjustments go on top of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Face {
    pub smile: f64,
    pub frown: f64,
    pub smirk: f64,
    pub wide: f64,
    pub jaw: f64,
    pub brow_up: f64,
    pub brow_in: f64,
    pub brow_down: f64,
    pub lid_u: f64,
    pub lid_l: f64,
    pub gaze_down: f64,
    pub sneer: f64,
    pub press: f64,
    pub mood: Option<String>,
}

pub const FACE_KEYS: [&str; 13] = [
    "smile", "frown", "smirk", "wide", "jaw", "browUp", "browIn", "browDown", "lidU", "lidL",
    "gazeDown", "sneer", "press",
];

impl Face {
    /// The blending number named `key` (one of `FACE_KEYS`).
    pub fn get(&self, key: &str) -> f64 {
        match key {
            "smile" => self.smile,
            "frown" => self.frown,
            "smirk" => self.smirk,
            "wide" => self.wide,
            "jaw" => self.jaw,
            "browUp" => self.brow_up,
            "browIn" => self.brow_in,
            "browDown" => self.brow_down,
            "lidU" => self.lid_u,
            "lidL" => self.lid_l,
            "gazeDown" => self.gaze_down,
            "sneer" => self.sneer,
            "press" => self.press,
            _ => 0.0,
        }
    }
    pub fn set(&mut self, key: &str, v: f64) {
        match key {
            "smile" => self.smile = v,
            "frown" => self.frown = v,
            "smirk" => self.smirk = v,
            "wide" => self.wide = v,
            "jaw" => self.jaw = v,
            "browUp" => self.brow_up = v,
            "browIn" => self.brow_in = v,
            "browDown" => self.brow_down = v,
            "lidU" => self.lid_u = v,
            "lidL" => self.lid_l = v,
            "gazeDown" => self.gaze_down = v,
            "sneer" => self.sneer = v,
            "press" => self.press = v,
            _ => {}
        }
    }
}

/// A face with nothing set (`NEUTRAL`: the mood is the empty string).
pub fn neutral() -> Face {
    Face {
        mood: Some(String::new()),
        ..Face::default()
    }
}

type Recipe = &'static [(&'static str, f64)];

/// Whole-face moods as ARKit face-unit weights. Names without a side (`mouthSmile`) set both. Most are adapted from
/// the emoji expressions of TalkingHead by Mika Suominen (MIT, https://github.com/met4citizen/TalkingHead), made for
/// the same ARKit face units.
pub const MOODS: [(&str, Recipe); 22] = [
    (
        "happy",
        &[
            ("browInnerUp", 0.4),
            ("eyeSquint", 0.8),
            ("cheekSquint", 0.5),
            ("mouthSmile", 0.9),
            ("mouthDimple", 0.2),
            ("noseSneer", 0.25),
        ],
    ),
    (
        "playful",
        &[
            ("browInnerUp", 0.3),
            ("eyeSquint", 0.9),
            ("jawOpen", 0.2),
            ("mouthDimple", 0.2),
            ("mouthPress", 0.3),
            ("mouthRollLower", 0.3),
            ("mouthShrugUpper", 0.3),
            ("mouthSmile", 0.7),
            ("mouthUpperUp", 0.3),
            ("noseSneer", 0.3),
        ],
    ),
    (
        "energized",
        &[
            ("browInnerUp", 0.6),
            ("eyeWide", 0.6),
            ("jawOpen", 0.2),
            ("mouthDimple", 0.2),
            ("mouthPress", 0.3),
            ("mouthRollLower", 0.3),
            ("mouthShrugUpper", 0.3),
            ("mouthSmile", 0.7),
            ("mouthUpperUp", 0.3),
            ("noseSneer", 0.3),
        ],
    ),
    (
        "inspired",
        &[
            ("browInnerUp", 0.6),
            ("browOuterUp", 0.3),
            ("jawOpen", 0.15),
            ("mouthDimple", 0.2),
            ("mouthPress", 0.3),
            ("mouthShrugUpper", 0.3),
            ("mouthSmile", 0.6),
            ("mouthUpperUp", 0.2),
            ("noseSneer", 0.2),
        ],
    ),
    (
        "flirty",
        &[
            ("browInnerUp", 0.4),
            ("browOuterUp", 0.2),
            ("eyeBlink", 0.35),
            ("eyeSquint", 0.3),
            ("mouthSmile", 0.45),
            ("mouthSmileLeft", 0.2),
            ("mouthDimple", 0.1),
            ("mouthPressLeft", 0.2),
            ("mouthShrugUpper", 0.2),
            ("mouthUpperUp", 0.1),
        ],
    ),
    (
        "confident",
        &[
            ("mouthSmile", 0.4),
            ("mouthSmileLeft", 0.15),
            ("eyeSquint", 0.3),
            ("browDown", 0.1),
            ("mouthPress", 0.15),
        ],
    ),
    (
        "relaxed",
        &[
            ("mouthSmile", 0.35),
            ("eyeBlink", 0.25),
            ("browInnerUp", 0.1),
        ],
    ),
    (
        "focused",
        &[
            ("browDown", 0.4),
            ("eyeSquint", 0.4),
            ("mouthPress", 0.3),
            ("mouthRollLower", 0.2),
        ],
    ),
    (
        "embarrassed",
        &[
            ("browInnerUp", 0.9),
            ("eyeWide", 0.3),
            ("mouthClose", 0.2),
            ("mouthFunnel", 0.3),
            ("mouthPucker", 0.3),
            ("mouthRollLower", 0.4),
            ("mouthRollUpper", 0.4),
            ("mouthSmile", 0.15),
        ],
    ),
    (
        "sad",
        &[
            ("browInnerUp", 0.9),
            ("eyeSquint", 0.6),
            ("eyeBlink", 0.25),
            ("mouthClose", 0.15),
            ("mouthFrown", 0.8),
            ("mouthPress", 0.3),
            ("mouthPucker", 0.5),
            ("mouthRollLower", 0.5),
            ("mouthUpperUp", 0.4),
        ],
    ),
    (
        "tense",
        &[
            ("browDown", 0.6),
            ("browInnerUp", 0.7),
            ("mouthDimple", 0.3),
            ("mouthLowerDown", 0.5),
            ("mouthPress", 0.3),
            ("mouthStretch", 0.6),
            ("mouthUpperUp", 0.5),
        ],
    ),
    (
        "uncomfortable",
        &[
            ("browDownRight", 0.1),
            ("browInnerUp", 0.5),
            ("browOuterUpRight", 0.15),
            ("eyeSquintLeft", 0.7),
            ("eyeSquintRight", 0.55),
            ("mouthFrown", 0.6),
            ("mouthLeft", 0.15),
            ("mouthPucker", 0.35),
            ("mouthRollLower", 0.15),
            ("mouthStretchLeft", 0.35),
        ],
    ),
    (
        "bored",
        &[
            ("browInnerUp", 0.3),
            ("eyeBlink", 0.35),
            ("mouthPucker", 0.3),
            ("mouthRollLower", 0.4),
            ("mouthRollUpper", 0.3),
            ("mouthLeft", 0.2),
        ],
    ),
    (
        "angry",
        &[
            ("browDown", 1.0),
            ("eyeSquint", 0.3),
            ("jawForward", 0.3),
            ("mouthFrown", 0.8),
            ("mouthRollLower", 0.2),
            ("mouthShrugLower", 0.3),
        ],
    ),
    (
        "dazed",
        &[
            ("browInnerUp", 0.4),
            ("eyeWide", 0.3),
            ("eyeBlink", 0.2),
            ("jawOpen", 0.1),
        ],
    ),
    (
        "surprised",
        &[
            ("browInnerUp", 0.8),
            ("browOuterUp", 0.6),
            ("eyeWide", 0.6),
            ("jawOpen", 0.4),
            ("mouthFunnel", 0.4),
        ],
    ),
    (
        "tired",
        &[
            ("eyeBlink", 0.55),
            ("browInnerUp", 0.3),
            ("mouthShrugLower", 0.1),
            ("jawOpen", 0.04),
        ],
    ),
    (
        "disgusted",
        &[
            ("browDownLeft", 0.7),
            ("browDownRight", 0.1),
            ("browInnerUp", 0.3),
            ("eyeSquint", 0.8),
            ("mouthLeft", 0.3),
            ("mouthPressLeft", 0.3),
            ("mouthRollLower", 0.3),
            ("mouthShrugLower", 0.3),
            ("mouthShrugUpper", 0.6),
            ("mouthUpperUpLeft", 0.3),
            ("noseSneerLeft", 0.9),
            ("noseSneerRight", 0.6),
        ],
    ),
    (
        "laugh",
        &[
            ("browInnerUp", 0.3),
            ("eyeSquint", 1.0),
            ("eyeBlink", 0.35),
            ("jawOpen", 0.3),
            ("mouthDimple", 0.2),
            ("mouthPress", 0.4),
            ("mouthShrugUpper", 0.4),
            ("mouthSmile", 0.8),
            ("mouthUpperUp", 0.3),
            ("noseSneer", 0.4),
        ],
    ),
    (
        "kiss",
        &[
            ("browInnerUp", 0.6),
            ("eyeBlink", 1.0),
            ("eyeSquint", 1.0),
            ("mouthPucker", 0.6),
            ("noseSneer", 0.4),
            ("U", 0.8),
        ],
    ),
    (
        "hug",
        &[
            ("browInnerUp", 0.6),
            ("eyeSquint", 0.8),
            ("mouthSmile", 0.7),
            ("noseSneer", 0.4),
        ],
    ),
    ("asleep", &[("eyeBlink", 1.0), ("jawOpen", 0.03)]),
];

/// Idle micro-movements: face unit, period (s) and largest weight.
const MICRO: [(&str, f64, f64); 9] = [
    ("mouthRollLower", 3.1, 0.25),
    ("mouthStretchLeft", 4.3, 0.2),
    ("mouthStretchRight", 3.7, 0.2),
    ("mouthPucker", 5.3, 0.2),
    ("browInnerUp", 4.1, 0.25),
    ("browOuterUpLeft", 6.7, 0.2),
    ("browOuterUpRight", 5.9, 0.2),
    ("eyeSquintLeft", 4.7, 0.15),
    ("eyeSquintRight", 4.7, 0.15),
];

/// Share of a recipe's `eyeSquint` applied (the faces' units are at ARKit strength).
const SQUINT: f64 = 1.0;

/// Visemes that close or nearly close the lips (kept at full strength in quiet speech).
const CLOSED_VISEMES: [usize; 2] = [1, 2];

pub const UNITS: [&str; 35] = [
    "mouthSmileLeft",
    "mouthSmileRight",
    "cheekSquintLeft",
    "cheekSquintRight",
    "mouthDimpleLeft",
    "mouthDimpleRight",
    "mouthFrownLeft",
    "mouthFrownRight",
    "mouthShrugLower",
    "mouthStretchLeft",
    "mouthStretchRight",
    "mouthPucker",
    "mouthFunnel",
    "jawOpen",
    "browInnerUp",
    "browOuterUpLeft",
    "browOuterUpRight",
    "browDownLeft",
    "browDownRight",
    "eyeBlinkLeft",
    "eyeBlinkRight",
    "eyeWideLeft",
    "eyeWideRight",
    "eyeSquintLeft",
    "eyeSquintRight",
    "eyeLookDownLeft",
    "eyeLookDownRight",
    "eyeLookUpLeft",
    "eyeLookUpRight",
    "noseSneerLeft",
    "noseSneerRight",
    "mouthPressLeft",
    "mouthPressRight",
    "mouthClose",
    "mouthRollLower",
];

/// Eye pitch (rad, + down) at which the lids fully follow the gaze (`eyeLookDown` / `eyeLookUp` at 1).
const LOOK_PITCH: f64 = 0.5;

/// A mood resolved to channel indices: (channel, weight, side) with side -1 left, 1 right, 0 both.
struct MoodEntry {
    c: Vec<usize>,
    v: Vec<f32>,
    side: Vec<i8>,
}

fn f(v: f32) -> f64 {
    f64::from(v)
}

pub struct FaceMixer {
    /// Weight per channel written this frame.
    pub w: Vec<f32>,
    /// The expression's target (the face settles towards it).
    t: Vec<f32>,
    /// Channel index per face unit (-1 when the set lacks it).
    u: HashMap<&'static str, i32>,
    visemes: Vec<i32>,
    moods: HashMap<&'static str, MoodEntry>,
    pick: [usize; MORPH_PAIRS],
    channel: HashMap<String, usize>,
}

impl FaceMixer {
    pub fn new(set: &MorphSet) -> FaceMixer {
        // (The expression's channels only: the identity channels after them are the resident's own, `identity`.)
        let ch = &set.channel;
        let u = UNITS
            .iter()
            .map(|n| (*n, ch.get(*n).map_or(-1, |c| *c as i32)))
            .collect();
        let visemes = VISEMES
            .iter()
            .map(|v| ch.get(*v).map_or(-1, |c| *c as i32))
            .collect();
        let moods = MOODS
            .iter()
            .map(|(id, recipe)| (*id, resolve(ch, recipe)))
            .collect();
        FaceMixer {
            w: vec![0.0; set.expressions],
            t: vec![0.0; set.expressions],
            u,
            visemes,
            moods,
            pick: [0; MORPH_PAIRS],
            channel: ch.clone(),
        }
    }

    fn unit(&self, name: &str) -> i32 {
        self.u[name]
    }

    /// Starts a frame's target.
    pub fn begin(&mut self) {
        self.t.fill(0.0);
    }

    fn add(&mut self, unit: &str, v: f64) {
        let c = self.u[unit];
        if c >= 0 && v != 0.0 {
            let c = c as usize;
            self.t[c] = (f(self.t[c]) + v) as f32;
        }
    }

    /// Adds mood `id` at `amount`, with a little asymmetry (`left` / `right` scale each side).
    pub fn mood(&mut self, id: Option<&str>, amount: f64, left: f64, right: f64) {
        let Some(m) = id.and_then(|i| self.moods.get(i)) else {
            return;
        };
        if amount <= 0.0 {
            return;
        }
        for k in 0..m.c.len() {
            let s = if m.side[k] < 0 {
                left
            } else if m.side[k] > 0 {
                right
            } else {
                1.0
            };
            let c = m.c[k];
            self.t[c] = (f(self.t[c]) + f(m.v[k]) * amount * s) as f32;
        }
    }

    /// Adds the adjustments of `fc`, with a little asymmetry (`left` / `right` scale each side, ~0.9..1.1): real faces
    /// are never quite symmetric.
    pub fn expression(&mut self, fc: &Face, left: f64, right: f64) {
        let smile = fc.smile.max(0.0);
        let smile_l = smile + fc.smirk.max(0.0);
        let smile_r = smile + (-fc.smirk).max(0.0);
        self.add("mouthSmileLeft", smile_l * left);
        self.add("mouthSmileRight", smile_r * right);
        // A real smile reaches the eyes (cheeks up, lower lids raised).
        self.add("cheekSquintLeft", 0.4 * smile_l * left);
        self.add("cheekSquintRight", 0.4 * smile_r * right);
        self.add("mouthDimpleLeft", 0.15 * smile_l);
        self.add("mouthDimpleRight", 0.15 * smile_r);
        let frown = fc.frown.max(0.0);
        self.add("mouthFrownLeft", frown * left);
        self.add("mouthFrownRight", frown * right);
        self.add("mouthShrugLower", 0.3 * frown);
        if fc.wide > 0.0 {
            self.add("mouthStretchLeft", 0.25 * fc.wide);
            self.add("mouthStretchRight", 0.25 * fc.wide);
        } else if fc.wide < 0.0 {
            self.add("mouthPucker", -fc.wide);
            self.add("mouthFunnel", -0.2 * fc.wide);
        }
        self.add("jawOpen", fc.jaw.max(0.0));
        let up = fc.brow_up.max(0.0);
        self.add("browInnerUp", 0.5 * up + fc.brow_in.max(0.0));
        self.add("browOuterUpLeft", up * left);
        self.add("browOuterUpRight", up * right);
        let down = fc.brow_down.max(0.0);
        self.add("browDownLeft", down * left);
        self.add("browDownRight", down * right);
        let droop = fc.lid_u.max(0.0) * 0.45;
        self.add("eyeBlinkLeft", droop);
        self.add("eyeBlinkRight", droop);
        let wide = (-fc.lid_u).max(0.0) * 1.5;
        self.add("eyeWideLeft", wide);
        self.add("eyeWideRight", wide);
        let squint = fc.lid_l.max(0.0) * SQUINT * 2.0;
        self.add("eyeSquintLeft", squint * left);
        self.add("eyeSquintRight", squint * right);
        self.add("noseSneerLeft", fc.sneer.max(0.0));
        self.add("noseSneerRight", fc.sneer.max(0.0));
        self.add("mouthPressLeft", fc.press.max(0.0));
        self.add("mouthPressRight", fc.press.max(0.0));
    }

    /// Small idle movements: now and then a lip rolls in, a corner stretches, the brows lift or the eyes narrow a
    /// little, each on its own rhythm, so a face at rest is never frozen. `amount` 0..1 (0 while speaking or asleep).
    pub fn micro(&mut self, time: f64, seed: f64, amount: f64) {
        if amount <= 0.0 {
            return;
        }
        for (k, (unit, period, max)) in MICRO.iter().enumerate() {
            let c = self.u[unit];
            if c < 0 {
                continue;
            }
            let kf = k as f64;
            let bucket = (time / period + seed * 13.0 + kf * 0.37).floor();
            let r = hash_int(bucket * 131.0 + kf * 17.0 + (seed * 1e4).floor());
            // Mostly nothing; sometimes a small movement (the face settles into and out of it).
            if r > 0.6 {
                let c = c as usize;
                self.t[c] = (f(self.t[c]) + ((r - 0.6) / 0.4) * max * amount) as f32;
            }
        }
    }

    /// Moves `state` (the Sim's face, one weight per channel) towards the target by `fr` (0..1) and starts this
    /// frame's weights from it.
    pub fn settle(&mut self, state: &mut [f32], fr: f64) {
        for c in 0..self.t.len() {
            state[c] = (f(state[c]) + (f(self.t[c]).min(1.0) - f(state[c])) * fr) as f32;
        }
        let n = self.w.len();
        self.w.copy_from_slice(&state[..n]);
    }

    /// Blinks and closed eyes (`closed` 0..1) over the face, and the upper lids following the eyes' pitch (rad, + down).
    pub fn eyes(&mut self, closed: f64, pitch: f64) {
        let (bl, br) = (self.unit("eyeBlinkLeft"), self.unit("eyeBlinkRight"));
        let pairs = [
            (bl, br, true),
            (self.unit("eyeWideLeft"), self.unit("eyeWideRight"), false),
            (
                self.unit("eyeSquintLeft"),
                self.unit("eyeSquintRight"),
                false,
            ),
        ];
        for (l, r, blink) in pairs {
            if l < 0 || r < 0 {
                continue;
            }
            let (l, r) = (l as usize, r as usize);
            if blink {
                self.w[l] = f(self.w[l]).max(closed).min(1.0) as f32;
                self.w[r] = f(self.w[r]).max(closed).min(1.0) as f32;
            } else {
                self.w[l] = (f(self.w[l]) * (1.0 - closed)) as f32;
                self.w[r] = (f(self.w[r]) * (1.0 - closed)) as f32;
            }
        }
        let open = 1.0
            - if bl >= 0 {
                f(self.w[bl as usize])
            } else {
                closed
            };
        let down = (pitch.max(0.0) / LOOK_PITCH).min(1.0) * open;
        let up_look = ((-pitch).max(0.0) / LOOK_PITCH).min(1.0) * open;
        for (name, v) in [
            ("eyeLookDownLeft", down),
            ("eyeLookDownRight", down),
            ("eyeLookUpLeft", up_look),
            ("eyeLookUpRight", up_look),
        ] {
            let c = self.unit(name);
            if c >= 0 {
                self.w[c as usize] = (f(self.w[c as usize]) + v) as f32;
            }
        }
    }

    /// Adds viseme `v` (voice engine index) at `weight`; quiet speech opens the mouth less.
    pub fn viseme(&mut self, v: usize, weight: f64, energy: f64) {
        if v == 0 || weight <= 0.0 {
            return;
        }
        let c = self.visemes[v];
        if c < 0 {
            return;
        }
        let strength = if CLOSED_VISEMES.contains(&v) {
            1.0
        } else {
            0.45 + 0.55 * energy
        };
        let c = c as usize;
        self.w[c] = (f(self.w[c]) + weight * strength) as f32;
    }

    /// While speaking, the expression's open jaw and pursed lips give way to the visemes.
    pub fn speaking(&mut self, amount: f64) {
        for name in ["jawOpen", "mouthPucker", "mouthFunnel", "mouthClose"] {
            let c = self.unit(name);
            if c >= 0 {
                self.w[c as usize] = (f(self.w[c as usize]) * (1.0 - 0.7 * amount)) as f32;
            }
        }
    }

    /// Adds raw channel weights (debugging: `{ jawOpen: 1 }`).
    pub fn raw(&mut self, weights: &[(&str, f64)]) {
        for (name, v) in weights {
            if let Some(&c) = self.channel.get(*name)
                && c < self.w.len()
            {
                self.w[c] = (f(self.w[c]) + v) as f32;
            }
        }
    }

    /// Marks a face as without morphs this frame (channel -1 first: the shader skips them all).
    pub fn off(out: &mut [f32], o: usize) {
        out[o..o + MORPH_PAIRS * 2].fill(0.0);
        out[o] = -1.0;
    }

    /// Writes the strongest `MORPH_PAIRS` channels as (channel, weight) pairs at `out[o..]` (`MORPH_PAIRS * 2`
    /// floats), unused pairs zero, after the used ones (the shader stops at the first).
    pub fn write(&mut self, out: &mut [f32], o: usize) {
        let mut n = 0usize;
        for c in 0..self.w.len() {
            if self.w[c] > 1.0 {
                self.w[c] = 1.0;
            }
            let v = self.w[c];
            if f(v) < 0.01 {
                continue;
            }
            if n < MORPH_PAIRS {
                self.pick[n] = c;
                n += 1;
                continue;
            }
            // Replace the weakest pick.
            let mut min = 0;
            for k in 1..n {
                if self.w[self.pick[k]] < self.w[self.pick[min]] {
                    min = k;
                }
            }
            if v > self.w[self.pick[min]] {
                self.pick[min] = c;
            }
        }
        for k in 0..MORPH_PAIRS {
            out[o + k * 2] = if k < n { self.pick[k] as f32 } else { 0.0 };
            out[o + k * 2 + 1] = if k < n { self.w[self.pick[k]] } else { 0.0 };
        }
    }
}

/// A recipe's names as channels; a name without a side applies to both; `eyeSquint` scaled by `SQUINT`.
fn resolve(ch: &HashMap<String, usize>, recipe: Recipe) -> MoodEntry {
    let (mut c, mut v, mut side) = (Vec::new(), Vec::new(), Vec::new());
    for (name, raw) in recipe {
        let value = if name.starts_with("eyeSquint") {
            raw * SQUINT
        } else {
            *raw
        };
        if let Some(&k) = ch.get(*name) {
            c.push(k);
            v.push(value as f32);
            side.push(if name.ends_with("Left") {
                -1
            } else if name.ends_with("Right") {
                1
            } else {
                0
            });
        } else if let (Some(&l), Some(&r)) = (
            ch.get(&format!("{name}Left")),
            ch.get(&format!("{name}Right")),
        ) {
            c.extend([l, r]);
            v.extend([value as f32, value as f32]);
            side.extend([-1, 1]);
        }
    }
    MoodEntry { c, v, side }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};

    #[test]
    fn the_visemes_are_the_voice_engines() {
        assert_eq!(VISEMES, client_media::visemes::VISEMES);
    }

    /// A mixer run through a sequence of calls writes what the TS's does (tests/golden/make_misc.ts `face`).
    #[test]
    fn a_face_equals_the_ts() {
        let set = set_with_child();
        let morphs = set.morphs.as_ref().unwrap();
        let g = &misc()["face"];
        let mut mixer = FaceMixer::new(morphs);
        let mut state = vec![0f32; morphs.expressions];
        let mut out = vec![0f32; MORPH_PAIRS * 2];
        for (step, want) in g["steps"].as_array().unwrap().iter().enumerate() {
            let s = step as f64;
            mixer.begin();
            mixer.mood(
                Some(["happy", "sad", "angry", "kiss", "disgusted", "laugh"][step % 6]),
                0.7,
                0.95,
                1.05,
            );
            let face = Face {
                smile: 0.3 + 0.1 * s,
                frown: 0.2,
                smirk: 0.15 * (s - 2.0),
                wide: -0.4 + 0.2 * s,
                jaw: 0.1 * s,
                brow_up: 0.3,
                brow_in: 0.2,
                brow_down: 0.1 * s,
                lid_u: 0.5 - 0.3 * s,
                lid_l: 0.4,
                sneer: 0.2,
                press: 0.3,
                ..Face::default()
            };
            mixer.expression(&face, 0.93, 1.06);
            mixer.micro(1.7 * s + 0.4, 0.37, 1.0);
            mixer.settle(&mut state, 0.4);
            mixer.eyes(0.3 * (s % 2.0), 0.2 * s - 0.3);
            mixer.viseme(10 + step % 5, 0.8, 0.5);
            mixer.viseme(1, 0.6, 0.2);
            mixer.speaking(0.5);
            mixer.raw(&[("jawOpen", 0.05)]);
            mixer.write(&mut out, 0);
            for (i, w) in want.as_array().unwrap().iter().enumerate() {
                let w = w.as_f64().unwrap();
                assert!(
                    (f64::from(out[i]) - w).abs() <= 1e-6 * (1.0 + w.abs()),
                    "step {step} [{i}]: {} against {w}",
                    out[i]
                );
            }
        }
    }
}
