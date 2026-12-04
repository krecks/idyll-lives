//! The residents' faces for their emotions and for how a social was taken, the resting face, the standing stance, and
//! the stage directions the character creator and the portraits give a resident row: a port of
//! characters/expressions.ts (S-03).

use super::face::Face;
use super::pose::Additive;
use std::collections::HashMap;

/// A `Partial<Face>`: the fields set (None: not given).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartialFace {
    pub smile: Option<f64>,
    pub frown: Option<f64>,
    pub brow_down: Option<f64>,
    pub brow_up: Option<f64>,
    pub brow_in: Option<f64>,
    pub lid_l: Option<f64>,
    /// The upper lids (+ droop: `1 / 0.9` a half blink; the dev sheets' only use).
    pub lid_u: Option<f64>,
    pub gaze_down: Option<f64>,
    pub press: Option<f64>,
    pub mood: Option<&'static str>,
}

const fn mood(m: &'static str) -> PartialFace {
    PartialFace {
        smile: None,
        frown: None,
        brow_down: None,
        brow_up: None,
        brow_in: None,
        lid_l: None,
        lid_u: None,
        gaze_down: None,
        press: None,
        mood: Some(m),
    }
}
const fn mood_gaze(m: &'static str, gaze_down: f64) -> PartialFace {
    PartialFace {
        gaze_down: Some(gaze_down),
        ..mood(m)
    }
}

/// Expression per emotion id (content `emotions`, packs included); unknown ids stay neutral.
pub fn expression_of(emotion: &str) -> Option<PartialFace> {
    Some(match emotion {
        "happy" => mood("happy"),
        "flirty" => mood("flirty"),
        "confident" => mood("confident"),
        "focused" => mood_gaze("focused", 0.15),
        "inspired" => mood("inspired"),
        "energized" => mood("energized"),
        "playful" => mood("playful"),
        "relaxed" => mood("relaxed"),
        "embarrassed" => mood_gaze("embarrassed", 0.6),
        "sad" => mood_gaze("sad", 0.45),
        "tense" => mood("tense"),
        "uncomfortable" => mood("uncomfortable"),
        "bored" => mood_gaze("bored", 0.2),
        "angry" => mood("angry"),
        "dazed" => mood("dazed"),
        "surprised" => mood("surprised"),
        "tired" => mood_gaze("tired", 0.3),
        "disgusted" => mood("disgusted"),
        _ => return None,
    })
}

/// The resting face every expression starts from: a soft closed-lip smile, relaxed brows lifted a touch with soft
/// inner ends, the lower lids a little raised as in a real smile. Scaled by mood (gone when a Sim is very unhappy) and
/// left out under emotions that frown or knit the brows, which define the face themselves.
pub const FRIENDLY: PartialFace = PartialFace {
    smile: Some(0.35),
    lid_l: Some(0.15),
    lid_u: None,
    brow_up: Some(0.15),
    brow_in: Some(0.1),
    frown: None,
    brow_down: None,
    gaze_down: None,
    press: None,
    mood: None,
};
/// Emotions that set the whole face themselves (no resting smile under them).
pub const COLD: [&str; 10] = [
    "focused",
    "embarrassed",
    "sad",
    "tense",
    "uncomfortable",
    "bored",
    "angry",
    "dazed",
    "tired",
    "disgusted",
];
/// Mood (0..1) below which the resting smile fades out, and where it is full.
pub const MOOD_COLD: f64 = 0.2;
pub const MOOD_WARM: f64 = 0.55;
/// Relaxed standing: over a skirt the hanging arms move out a little (radians, model space).
pub const STANCE_SKIRT: f64 = -0.22;
/// Clips whose arms hang at the sides.
pub const RELAX_ARMS: [&str; 3] = ["idle", "yes", "no"];
const fn closed(m: &'static str) -> PartialFace {
    PartialFace {
        smile: Some(0.0),
        frown: Some(0.0),
        brow_down: Some(0.0),
        press: Some(0.0),
        ..mood(m)
    }
}
pub const ASLEEP: PartialFace = PartialFace {
    smile: Some(0.0),
    ..mood("asleep")
};
pub const LAUGH: PartialFace = closed("laugh");
pub const KISS: PartialFace = closed("kiss");
pub const HUG: PartialFace = closed("hug");
pub const NONE: PartialFace = PartialFace {
    smile: None,
    frown: None,
    brow_down: None,
    brow_up: None,
    brow_in: None,
    lid_l: None,
    lid_u: None,
    gaze_down: None,
    press: None,
    mood: None,
};
/// Faces for how a social was taken, by the clip it's shown with; a laugh is `LAUGH`.
pub fn social_face(clip: &str) -> Option<PartialFace> {
    Some(match clip {
        "refuse" => PartialFace {
            smile: Some(0.0),
            ..mood("uncomfortable")
        },
        "rebuffed" => PartialFace {
            smile: Some(0.0),
            gaze_down: Some(0.5),
            ..mood("sad")
        },
        "shrug" => PartialFace {
            smile: Some(0.0),
            ..mood("embarrassed")
        },
        "foldArms" => PartialFace {
            smile: Some(0.0),
            ..mood("bored")
        },
        _ => return None,
    })
}

impl PartialFace {
    /// `{ ...face, ...self }`: the face with this one's fields set over it.
    pub fn over(&self, base: &Face) -> Face {
        let mut f = base.clone();
        macro_rules! set {
            ($($k:ident),*) => {$(if let Some(v) = self.$k { f.$k = v; })*};
        }
        set!(
            smile, frown, brow_down, brow_up, brow_in, lid_l, lid_u, gaze_down, press
        );
        if let Some(m) = self.mood {
            f.mood = Some(m.to_string());
        }
        f
    }
}

/// A stage direction's extra layer: model-space rotations after the built-in layers (gestures), given the additive
/// rotations, the bones' indices and the time.
pub type StagePose = Box<dyn Fn(&mut Additive, &HashMap<String, usize>, f64)>;

/// A world point the eyes (and partly the head) turn to.
#[derive(Clone, Copy, Debug)]
pub struct LookAt {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// Stage directions for one Sim row (character creator and portraits; never set in game): a clip to play instead of
/// the activity's, an expression on top of the emotion, a point to look at, an extra procedural layer, and `still`
/// (portraits: the clip held at `time`, no blinks or glances, no smoothing).
#[derive(Default)]
pub struct StageDirection {
    pub clip: Option<String>,
    /// With `still`: the clip time (s) to hold.
    pub time: Option<f64>,
    /// Finger pose (0 = the clip's grip, 1 = open).
    pub hands: Option<f64>,
    pub face: Option<PartialFace>,
    pub look_at: Option<LookAt>,
    pub pose: Option<StagePose>,
    pub still: bool,
}
