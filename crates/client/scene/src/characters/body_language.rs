//! Body language (`residents` `procedural`): how a resident holds themselves for the emotion the face shows, a layer
//! over whatever clip plays: a port of characters/bodyLanguage.ts (S-03). The back bent or held up, the head bowed or
//! raised, the shoulders dropped or drawn up, the arms held in or hanging loose, the elbows bent, and the walk's arm
//! swing smaller or larger. How fast they walk is sim-core's (an emotion's `walkSpeed`).
//!
//! It changes only what the body is free to change: standing free or walking, all of it; carrying something, all but
//! the arms; using a thing standing, or in a hug, a fight or a cuddle, only the head (the hands stay on what they
//! hold); seated, the head and a little of the upper back; lying, nothing. A change of emotion, or of what they do,
//! eases in over about a second.

use super::pose::{Additive, add_rotation};
use super::rig::BEARING_FLOATS;
use std::collections::HashMap;

/// How a resident holds themselves (degrees; 0 is the clips' own bearing): stoop (the back bent forward (+) or held up
/// straight (-)), head (bowed (+) or raised (-)), shoulders (dropped and rounded forward (+) or drawn up (-)), arms
/// (held in to the sides (+) or hanging loose, out from them (-)), elbows (bent further), swing (the walk's arm swing:
/// its share more (+) or less (-) than the clip's), in that order.
pub type Bearing = [f64; 6];

/// The bearing per emotion id (content `emotions`); unknown ids and none keep the clips' own.
pub fn bearing_of(emotion: &str) -> Option<Bearing> {
    // [stoop, head, shoulders, arms, elbows, swing]
    Some(match emotion {
        "sad" => [8.0, 12.0, 7.0, 3.0, 0.0, -0.55],
        "tired" => [9.0, 9.0, 6.0, 0.0, 0.0, -0.45],
        "bored" => [5.0, 5.0, 3.0, 0.0, 0.0, -0.25],
        "dazed" => [4.0, 6.0, 2.0, 0.0, 0.0, -0.35],
        "embarrassed" => [6.0, 12.0, -4.0, 5.0, 6.0, -0.35],
        "tense" => [0.0, -2.0, -7.0, 6.0, 10.0, -0.35],
        "uncomfortable" => [3.0, 4.0, -5.0, 5.0, 6.0, -0.25],
        "angry" => [-2.0, 4.0, -4.0, 7.0, 16.0, -0.2],
        "disgusted" => [-3.0, -3.0, -3.0, 3.0, 0.0, 0.0],
        "focused" => [3.0, 5.0, 0.0, 0.0, 0.0, -0.1],
        "relaxed" => [2.0, 0.0, 4.0, -2.0, 0.0, -0.1],
        "happy" => [-3.0, -2.0, 0.0, -3.0, 0.0, 0.3],
        "energized" => [-4.0, -3.0, 0.0, -3.0, 6.0, 0.4],
        "playful" => [-2.0, -2.0, 0.0, -4.0, 0.0, 0.35],
        "confident" => [-4.0, -3.0, 2.0, -2.0, 0.0, 0.2],
        "inspired" => [-3.0, -3.0, 0.0, 0.0, 0.0, 0.15],
        "flirty" => [-3.0, -2.0, 0.0, 0.0, 0.0, 0.15],
        "surprised" => [-3.0, -4.0, -4.0, 0.0, 0.0, 0.0],
        _ => return None,
    })
}

/// What the body is free to change this frame (0..1 each): the back and shoulders, the arms, the head.
#[derive(Clone, Copy, Debug, Default)]
pub struct Freedom {
    pub posture: f64,
    pub arms: f64,
    pub head: f64,
}

/// How quickly a bearing eases in (1/s): about a second to settle.
const EASE: f64 = 3.0;
const D2R: f64 = std::f64::consts::PI / 180.0;

/// Eases `state` (a rig's `BEARING_FLOATS`) towards emotion `emotion`'s bearing and `free`, and adds the result to
/// `add`. `walk_phase`, `walk_w`: the walk clip's phase (0..1, the left heel's strike at 0) and weight, for the swing
/// (0 weight when not walking). Bones `b` by name.
#[allow(clippy::too_many_arguments)]
pub fn bearing(
    state: &mut [f32; BEARING_FLOATS],
    emotion: &str,
    free: Freedom,
    walk_phase: f64,
    walk_w: f64,
    dt: f64,
    add: &mut Additive,
    b: &HashMap<String, usize>,
) {
    let want = bearing_of(emotion);
    let f = 1.0 - (-dt * EASE).exp();
    let n = 6;
    for k in 0..n {
        let target = want.map_or(0.0, |w| w[k]);
        state[k] = (f64::from(state[k]) + (target - f64::from(state[k])) * f) as f32;
    }
    for (k, v) in [free.posture, free.arms, free.head].into_iter().enumerate() {
        state[n + k] = (f64::from(state[n + k]) + (v - f64::from(state[n + k])) * f) as f32;
    }
    let s = |k: usize| f64::from(state[k]);
    let (stoop, head, shoulders, arms, elbows, swing) = (s(0), s(1), s(2), s(3), s(4), s(5));
    let (wp, wa, wh) = (s(n), s(n + 1), s(n + 2));
    let bone = |name: &str| b[name];
    // (Model-space turns, as `add_rotation` takes them: + about x bends forward, the left side's + about z brings it down.)
    if wp > 1e-3 {
        let st = stoop * D2R * wp;
        add_rotation(add, bone("spine_01"), 1.0, 0.0, 0.0, 0.3 * st);
        add_rotation(add, bone("spine_02"), 1.0, 0.0, 0.0, 0.35 * st);
        add_rotation(add, bone("spine_03"), 1.0, 0.0, 0.0, 0.35 * st);
        let c = shoulders * D2R * wp;
        add_rotation(add, bone("clavicle_l"), 0.0, 0.0, 1.0, c);
        add_rotation(add, bone("clavicle_r"), 0.0, 0.0, 1.0, -c);
        add_rotation(add, bone("clavicle_l"), 0.0, 1.0, 0.0, 0.6 * c.max(0.0));
        add_rotation(add, bone("clavicle_r"), 0.0, 1.0, 0.0, -0.6 * c.max(0.0));
    }
    if wa > 1e-3 {
        let a = arms * D2R * wa;
        add_rotation(add, bone("upperarm_l"), 0.0, 0.0, 1.0, a);
        add_rotation(add, bone("upperarm_r"), 0.0, 0.0, 1.0, -a);
        let e = elbows * D2R * wa;
        add_rotation(add, bone("lowerarm_l"), 1.0, 0.0, 0.0, -e);
        add_rotation(add, bone("lowerarm_r"), 1.0, 0.0, 0.0, -e);
        if walk_w > 1e-3 {
            // The walk's arms swing 17 degrees forward and back against the legs (`WALK`), the left forward at the
            // right heel's strike: more or less of that.
            let sw = -(2.0 * std::f64::consts::PI * (walk_phase - 0.05)).cos()
                * 17.0
                * D2R
                * swing
                * wa
                * walk_w;
            add_rotation(add, bone("upperarm_l"), 1.0, 0.0, 0.0, -sw);
            add_rotation(add, bone("upperarm_r"), 1.0, 0.0, 0.0, sw);
        }
    }
    if wh > 1e-3 {
        let h = head * D2R * wh;
        add_rotation(add, bone("neck_01"), 1.0, 0.0, 0.0, 0.4 * h);
        add_rotation(add, bone("Head"), 1.0, 0.0, 0.0, 0.6 * h);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};
    use crate::characters::pose::make_additive;

    /// A bearing eased over a few frames (state and additive layer) against the TS's (tests/golden/make_misc.ts `bearing`).
    #[test]
    fn bearing_equals_the_ts() {
        let set = set_with_child();
        let nb = set.bones.len();
        let g = &misc()["bearing"];
        let mut state = [0f32; BEARING_FLOATS];
        for (n, emotion) in ["sad", "happy", "angry", "", "tense"].iter().enumerate() {
            let mut add = make_additive(nb);
            let free = Freedom {
                posture: 1.0,
                arms: 0.8,
                head: 0.6 + 0.1 * n as f64,
            };
            for k in 0..3 {
                bearing(
                    &mut state,
                    emotion,
                    free,
                    0.3 + 0.1 * k as f64,
                    0.7,
                    0.2,
                    &mut add,
                    &set.bone,
                );
            }
            let want = &g[n];
            for (i, w) in want["state"].as_array().unwrap().iter().enumerate() {
                assert!(
                    (f64::from(state[i]) - w.as_f64().unwrap()).abs() < 1e-6,
                    "{emotion} state {i}"
                );
            }
            for (i, w) in want["add"].as_array().unwrap().iter().enumerate() {
                assert!(
                    (f64::from(add.q[i]) - w.as_f64().unwrap()).abs() < 1e-6,
                    "{emotion} add {i}"
                );
            }
        }
    }
}
