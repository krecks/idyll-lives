//! Shooting hoops (`basketballHoop`, `STEP_IN`: out on the court, a lane each for two): from `SHOT.to` m out from the
//! hoop's middle, its rim 2.94 m up and 0.27 m out; and at the streetball hoop (`STREET_SHOT`), its rim 2.4 m up and
//! 0.22 m out, from 2.2 m out, where its two players stand. A round of a
//! few dribbles, the ball gathered to the chest, the dip and a jump shot, the right hand under the ball and the left
//! at its side, let go at the top with the wrist flicked through, a landing on bent knees and the follow-through held
//! while the ball drops in, a look up at it. A child heaves it up two-handed from the chest instead, with a little
//! hop. In sizes like the street's: the rim's height and distance divided by the size give the clip's. The ball goes
//! with the round (`ball_at`): bounced on the dribbles, in both hands from the gather, in an arc to the rim and back.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, cycle};
use super::games::{BODY0, Body, TKey, arms, body, hp, tk, tk_in, tk_out, track};
use super::idle::TAU;
use super::ik::wrist;
use super::street::{Fit, Fitted, SHARES_177, Size, sizes};
use std::sync::LazyLock;

/// The rim's height and how far out it is from the hoop's middle (m): the park's hoop and the streetball hoop.
#[derive(Clone, Copy, Debug)]
pub struct Rim {
    pub y: f64,
    pub z: f64,
}
const RIM: Rim = Rim { y: 2.94, z: 0.27 };
const STREET_RIM: Rim = Rim { y: 2.4, z: 0.22 };

#[derive(Clone, Copy, Debug)]
pub struct ShotFit {
    pub fit: Fit,
    pub push: bool,
    pub rim: Rim,
}
impl Fitted for ShotFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}

/// Three sizes; the smallest shoots two-handed from the chest.
pub static SHOT: LazyLock<Vec<Size<ShotFit>>> = LazyLock::new(|| {
    sizes("hoopShot", &SHARES_177, |s| ShotFit {
        fit: Fit::new(s, 2.5),
        push: s < 0.7,
        rim: RIM,
    })
});
pub static STREET_SHOT: LazyLock<Vec<Size<ShotFit>>> = LazyLock::new(|| {
    sizes("streetShot", &SHARES_177, |s| ShotFit {
        fit: Fit::new(s, 2.2),
        push: s < 0.7,
        rim: STREET_RIM,
    })
});
const SHOT_S: f64 = 3.2;
/// When (s into the round) the ball is gathered, the dip, the jump, the release and the landing.
struct Times {
    gather: f64,
    dip: f64,
    jump: f64,
    release: f64,
    land: f64,
    settle: f64,
}
const T: Times = Times {
    gather: 1.05,
    dip: 1.35,
    jump: 1.55,
    release: 1.72,
    land: 1.95,
    settle: 2.3,
};

/// A round at the hoop: three dribbles at the right hip, the ball gathered to the chest, the knees dipping, up off
/// the floor with the ball to the set point over the forehead, let go at the top towards the rim, down onto bent
/// knees with the follow-through held, and the arms down as the ball drops.
fn shot_pose(fit: ShotFit) -> impl Fn(f64) -> PoseSpec {
    let (s, to, push) = (fit.fit.s, fit.fit.to, fit.push);
    // The rim from the eyes' place, in the clip's frame: its height and how far ahead.
    let rim = [0.0, fit.rim.y / s, (to - fit.rim.z) / s];
    let aim = ((rim[1] - 1.6).atan2(rim[2]) * 180.0) / std::f64::consts::PI;
    // The pelvis: low for the dip, up off the floor in the jump (a child's hop smaller), and the knees bent on landing.
    let up = if push { 0.06 } else { 0.13 };
    let y_keys = vec![
        tk(0.0, -0.04),
        tk(T.gather, -0.03),
        tk(T.dip, -0.12),
        tk_out(T.jump, 0.0),
        tk_out(T.release, up),
        tk_in(T.land, -0.02),
        tk_out(T.land + 0.12, -0.1),
        tk(T.settle, -0.03),
        tk(SHOT_S, -0.04),
    ];
    // The feet: off the floor while the pelvis is up past standing (toes pointed), back where they were.
    let lift_keys = vec![
        tk(0.0, 0.0),
        tk(T.jump, 0.0),
        tk_out(T.release, up * 0.9),
        tk_in(T.land, 0.0),
        tk(SHOT_S, 0.0),
    ];
    let bend_keys = vec![
        tk(0.0, 14.0),
        tk(T.gather, 10.0),
        tk(T.dip, 18.0),
        tk(T.jump, 4.0),
        tk(T.release, -2.0),
        tk(T.land + 0.12, 14.0),
        tk(T.settle, 6.0),
        tk(SHOT_S, 14.0),
    ];
    // The right hand: the dribbles at the hip (down, up), to the chest, the set point, let go up towards the rim, the
    // follow-through, down.
    let bounce = |t: f64| -> Vec3 {
        [
            0.25,
            0.85 - 0.18 * (0.5 - 0.5 * ((t / 0.3) * TAU).cos()),
            0.3,
        ]
    };
    let chest = [0.06, 1.2, 0.3];
    let set = if push {
        [0.08, 1.28, 0.32]
    } else {
        [0.12, 1.75, 0.16]
    };
    let out = if push {
        [0.08, 1.6, 0.6]
    } else {
        [0.1, 2.05, 0.45]
    };
    let r_keys: Vec<TKey<Vec3>> = vec![
        tk(T.gather - 0.15, [0.25, 0.85, 0.3]),
        tk(T.gather + 0.1, chest),
        tk(T.dip, chest),
        tk(T.jump + 0.05, set),
        tk(T.release, set),
        tk_out(T.release + 0.1, out),
        tk(T.settle, out),
        tk(SHOT_S - 0.35, [0.22, 1.0, 0.28]),
        tk(SHOT_S, [0.25, 0.85, 0.3]),
    ];
    let l_set = if push {
        [-0.08, 1.28, 0.32]
    } else {
        [-0.04, 1.78, 0.22]
    };
    let l_keys: Vec<TKey<Vec3>> = vec![
        tk(0.0, [-0.2, 0.95, 0.2]),
        tk(T.gather - 0.1, [-0.15, 1.0, 0.3]),
        tk(T.gather + 0.1, [-0.1, 1.2, 0.33]),
        tk(T.dip, [-0.1, 1.2, 0.33]),
        tk(T.jump + 0.05, l_set),
        tk(T.release, l_set),
        tk_out(
            T.release + 0.1,
            if push {
                [-0.08, 1.6, 0.6]
            } else {
                [-0.12, 1.85, 0.3]
            },
        ),
        tk(
            T.settle,
            if push {
                [-0.08, 1.55, 0.58]
            } else {
                [-0.14, 1.8, 0.28]
            },
        ),
        tk(SHOT_S - 0.3, [-0.2, 0.95, 0.2]),
        tk(SHOT_S, [-0.2, 0.95, 0.2]),
    ];
    // The wrist: cocked back under the ball, flicked through at the release.
    let flick_keys = vec![
        tk(T.gather - 0.15, 0.0),
        tk(T.jump, -45.0),
        tk(T.release, -50.0),
        tk_out(T.release + 0.1, 55.0),
        tk(T.settle, 50.0),
        tk(SHOT_S - 0.3, 0.0),
    ];
    // The palm down on the dribble, turned up under the ball from the gather.
    let pron_keys = vec![
        tk(T.gather - 0.15, 70.0),
        tk(T.gather + 0.1, if push { -60.0 } else { -30.0 }),
        tk(T.settle, if push { -60.0 } else { -30.0 }),
        tk(SHOT_S - 0.2, 70.0),
    ];
    move |p| {
        let t = p * SHOT_S;
        let lift = track(&lift_keys, t);
        let y = track(&y_keys, t);
        // Looking down at the dribble, up at the rim from the gather.
        let look = ((t - 0.85) / 0.4).max(0.0).min(1.0)
            * (1.0 - ((t - (SHOT_S - 0.4)) / 0.4).max(0.0).min(1.0));
        let nod = 22.0 * (1.0 - look) - look * 40.0f64.min(aim * 0.9);
        let b = body(Body {
            breath: p,
            at: [0.005, y, -0.02 - 0.06 * (-y).max(0.0)],
            hip: 8.0 + 50.0 * (-y).max(0.0),
            bend: track(&bend_keys, t),
            head: [nod, 0.0, 0.0],
            l: [-0.02, lift, 0.03],
            r: [0.03, lift, -0.04],
            fl: [lift * 160.0, -8.0, 0.0],
            fr: [lift * 160.0, 6.0, 0.0],
            ..BODY0
        });
        let r = if t < T.gather - 0.15 {
            bounce(t)
        } else {
            track(&r_keys, t)
        };
        let flick = track(&flick_keys, t);
        arms(
            &b,
            Some(hp(
                track(&l_keys, t),
                [-0.8, -0.5, -0.4],
                if push { -60.0 } else { -80.0 },
                wrist('l', -10.0, 0.0),
            )),
            Some(hp(
                r,
                [0.6, -0.7, -0.3],
                track(&pron_keys, t),
                wrist(
                    'r',
                    if t < T.gather - 0.15 {
                        20.0 * ((t / 0.3) * TAU).sin()
                    } else {
                        flick
                    },
                    0.0,
                ),
            )),
        )
    }
}

/// The basketball's radius (m; the held `basketball`, its middle that far up from its origin).
pub const BALL_R: f64 = 0.1254;
/// The rim (its height and how far out from the hoop's middle, m) of clip `clip`'s round, if it is one.
pub fn rim_of(clip: &str) -> Option<Rim> {
    fit_of(clip).map(|f| f.rim)
}
fn fit_of(clip: &str) -> Option<ShotFit> {
    SHOT.iter()
        .chain(STREET_SHOT.iter())
        .find(|s| s.clip == clip)
        .map(|s| s.fit)
}
/// When (s into the round) the ball reaches the rim, and the floor under it after dropping through the net.
const RIM_AT: f64 = T.release + 0.5;
const DOWN_AT: f64 = RIM_AT + 0.28;

fn ease(u: f64) -> f64 {
    let v = u.max(0.0).min(1.0);
    v * v * (3.0 - 2.0 * v)
}

/// Where the basketball's middle is `t` s into a round of clip `clip` at the hoop, into `out` (x, y, z): bounced
/// under the right palm on the dribbles (to the floor and back up to the hand every 0.3 s), taken into both hands at
/// the gather and held up to the set point, then let go in an arc to the rim (`rim`: its middle, in the world), down
/// through the net to the floor and back to the hand in two bounces for the next round. `palms`: the right's, then
/// the left's, as just posed; `feet` (x, z) and `yaw` the shooter's; `floor` the floor's height; `scale` the body's,
/// `size` the ball's (the hands'). False for a clip that isn't a round at a hoop.
pub fn ball_at(
    clip: &str,
    t: f64,
    palms: &[f32],
    rim: &[f32],
    feet: &[f32],
    yaw: f64,
    floor: f64,
    scale: f64,
    size: f64,
    out: &mut [f32],
) -> bool {
    let Some(fit) = fit_of(clip) else {
        return false;
    };
    let r = BALL_R * size;
    let (fx, fz) = (yaw.sin(), yaw.cos());
    let pl = |i: usize| f64::from(palms[i]);
    let low = floor + r;
    let rm = |i: usize| f64::from(rim[i]);
    if t < T.gather - 0.15 {
        // To the floor and back: at the hand on the hand's top, on the floor half way.
        let y = low + (pl(1) - r - low) * (std::f64::consts::PI * t / 0.3).cos().abs();
        out[0] = palms[0];
        out[1] = y as f32;
        out[2] = palms[2];
        return true;
    }
    if t < T.release {
        // From under the right hand into both, gathered to the chest, up to the set point.
        let w = ease((t - (T.gather - 0.15)) / 0.25);
        let h = [
            (pl(0) + pl(3)) / 2.0,
            (pl(1) + pl(4)) / 2.0 + 0.8 * r,
            (pl(2) + pl(5)) / 2.0,
        ];
        out[0] = (pl(0) + (h[0] - pl(0)) * w) as f32;
        out[1] = (pl(1) - r + (h[1] - (pl(1) - r)) * w) as f32;
        out[2] = (pl(2) + (h[2] - pl(2)) * w) as f32;
        return true;
    }
    if t < RIM_AT {
        // Let go from the set point (the clip's hands there, on this body) in an arc to the rim, a little over it.
        let set = if fit.push {
            [0.0, 1.28, 0.32]
        } else {
            [0.04, 1.77, 0.19]
        };
        let sx = f64::from(feet[0]) + (fz * set[0] + fx * set[2]) * scale;
        let sy = floor + set[1] * scale + 0.8 * r;
        let sz = f64::from(feet[1]) + (-fx * set[0] + fz * set[2]) * scale;
        let u = (t - T.release) / (RIM_AT - T.release);
        out[0] = (sx + (rm(0) - sx) * u) as f32;
        out[2] = (sz + (rm(2) - sz) * u) as f32;
        out[1] = (sy + (rm(1) + r * 0.3 - sy) * u + 4.0 * 0.55 * u * (1.0 - u)) as f32;
        return true;
    }
    if t < DOWN_AT {
        // Through the net, down to the floor under the rim.
        let u = (t - RIM_AT) / (DOWN_AT - RIM_AT);
        out[0] = rim[0];
        out[2] = rim[2];
        out[1] = (rm(1) + r * 0.3 + (low - rm(1) - r * 0.3) * u * u) as f32;
        return true;
    }
    // Back to the shooter in two bounces, up into the right hand for the next round's first dribble.
    let u = (t - DOWN_AT) / (SHOT_S - DOWN_AT);
    let bounce = 0.45
        * (2.0 * std::f64::consts::PI * u.min(0.75) / 0.75)
            .sin()
            .abs()
        * (1.0 - u);
    let lift = ease((u - 0.75) / 0.25);
    out[0] = (rm(0) + (pl(0) - rm(0)) * ease(u)) as f32;
    out[2] = (rm(2) + (pl(2) - rm(2)) * ease(u)) as f32;
    out[1] = (low + bounce + (pl(1) - r - low) * lift) as f32;
    true
}

pub fn shot_clips() -> Vec<ClipDef> {
    SHOT.iter()
        .chain(STREET_SHOT.iter())
        .map(|s| cycle(&s.clip, ClipOptions::new(SHOT_S, true), shot_pose(s.fit)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each round at a hoop: the ball one radius under the right palm as it starts, by the rim when it gets there,
    /// never through the floor; a clip that isn't a round has no rim and no ball.
    #[test]
    fn the_ball_starts_in_the_hand_and_reaches_the_rim() {
        let palms = [0.3f32, 1.0, 0.2, -0.1, 1.05, 0.25];
        let (rim, feet) = ([0.5f32, 2.94, 4.0], [0.0f32, 0.0]);
        let mut out = [0f32; 9];
        assert!(rim_of("walk").is_none());
        assert!(!ball_at(
            "walk", 0.0, &palms, &rim, &feet, 0.0, 0.0, 1.0, 1.0, &mut out
        ));
        for clip in SHOT
            .iter()
            .chain(STREET_SHOT.iter())
            .map(|s| s.clip.as_str())
        {
            assert!(rim_of(clip).is_some(), "{clip}");
            let at = |t: f64, out: &mut [f32; 9]| {
                assert!(ball_at(
                    clip, t, &palms, &rim, &feet, 0.0, 0.0, 1.0, 1.0, out
                ));
                [out[0], out[1], out[2]].map(f64::from)
            };
            let start = at(0.0, &mut out);
            let under = [0.3, 1.0 - BALL_R, 0.2];
            assert!(
                (0..3).all(|i| (start[i] - under[i]).abs() < 1e-5),
                "{clip}: {start:?}"
            );
            let top = at(RIM_AT - 1e-6, &mut out);
            let to_rim = (0..3)
                .map(|i| (top[i] - f64::from(rim[i])).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(to_rim < BALL_R, "{clip}: {to_rim} m from the rim");
            for k in 0..=64 {
                let p = at(SHOT_S * f64::from(k) / 64.0, &mut out);
                assert!(p[1] >= BALL_R - 1e-5, "{clip} at {k}/64: {p:?}");
            }
        }
    }
}
