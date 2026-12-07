//! Children's play inside things (`STEP_IN` steps them in and out): in the ball pit (over its rim, wading and
//! jumping in the balls, down to sit in them tossing balls up, and up again) and in the play tent (down on hands and
//! knees at its door, crawling in, sitting back on the heels to play on its mat, and crawling back out; the same in
//! the playhouse, through its doorway): a port of
//! characters/clips/play.ts (S-03). One size each, for a child (1.12 m: the share `s` of the reference body); the
//! objects' numbers in metres divided by `s` give the clip's.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Rot, Vec3, cycle};
use super::games::{BODY0, Body, TKey, arms, body, hp, moved, tk, tk_in, tk_out, track};
use super::idle::TAU;
use super::ik::{add_v, wrist};
use super::street::{Fit, Fitted, Size, sizes};
use client_base::noise::smooth;
use std::sync::LazyLock;

/// On the knees and the tops of the feet (as the yoga's table): the ankles, the feet's turn, the knees' way.
const KNEEL: Vec3 = [0.0, -0.035, -0.02];
const FLAT: Rot = [170.0, 0.0, 0.0];

// --- the ball pit -------------------------------------------------------------------------------

/// A rim stepped over on the way in and out: `at` m from the middle, `h` m high.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over {
    pub at: f64,
    pub h: f64,
}

#[derive(Clone, Copy, Debug)]
pub struct PitFit {
    pub fit: Fit,
    pub over: Over,
}
impl Fitted for PitFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}

/// The ball pit: 0.42 m inside, its rim 0.36-0.4 m up, the balls heaped to about 0.43 m, its middle 0.035 m to the
/// front. The child stands in its middle on the bottom (3 cm up), stepping in over the rim.
pub static BALL_PIT: LazyLock<Vec<Size<PitFit>>> = LazyLock::new(|| {
    sizes("ballPit", &[0.63], |s| PitFit {
        fit: Fit::new(s, 0.035).up(0.03),
        over: Over { at: 0.47, h: 0.4 },
    })
});
const PIT_S: f64 = 12.0;
/// The balls' top over the bottom (m).
const BALLS: f64 = 0.4;

fn pit_pose(f: PitFit) -> impl Fn(f64) -> PoseSpec {
    let s = f.fit.s;
    let top = BALLS / s;
    let at_keys: Vec<TKey<Vec3>> = vec![
        tk(0.0, [0.0, 0.0, 0.0]),
        tk(2.4, [0.0, 0.0, 0.0]),
        tk_out(2.7, [0.0, -0.2, -0.04]),
        tk_out(2.95, [0.0, 0.14, 0.02]),
        tk_in(3.2, [0.0, -0.2, -0.04]),
        tk(3.6, [0.0, 0.0, 0.0]),
        tk(4.1, [0.0, -0.46, -0.08]),
        tk(4.6, [0.0, -0.74, -0.12]),
        tk(9.4, [0.0, -0.74, -0.12]),
        tk(9.9, [0.0, -0.46, -0.06]),
        tk(10.5, [0.0, 0.0, 0.0]),
    ];
    let hip_keys = vec![
        tk(0.0, 4.0),
        tk(2.4, 4.0),
        tk(2.7, 26.0),
        tk(2.95, 0.0),
        tk(3.2, 26.0),
        tk(3.6, 4.0),
        tk(4.1, 34.0),
        tk(4.6, -4.0),
        tk(9.4, -4.0),
        tk(9.9, 34.0),
        tk(10.5, 4.0),
    ];
    let feet_keys = vec![
        tk(0.0, [0.0, 0.0, 0.0]),
        tk(2.7, [0.0, 0.0, 0.0]),
        tk_out(2.95, [0.0, 0.16, -0.06]),
        tk_in(3.2, [0.0, 0.0, 0.0]),
        tk(4.1, [0.0, 0.0, 0.06]),
        tk(4.6, [0.0, 0.0, 0.42]),
        tk(9.4, [0.0, 0.0, 0.42]),
        tk(9.9, [0.0, 0.0, 0.08]),
        tk(10.5, [0.0, 0.0, 0.0]),
    ];
    let knee_keys = vec![
        tk(0.0, 0.0),
        tk(4.1, 0.0),
        tk(4.6, 1.0),
        tk(9.4, 1.0),
        tk(9.9, 0.0),
    ];
    let look_keys = vec![
        tk(0.0, 10.0),
        tk(2.4, 10.0),
        tk(2.95, -10.0),
        tk(3.6, 10.0),
        tk(4.6, 0.0),
        tk(9.4, 0.0),
        tk(10.5, 10.0),
    ];
    move |p| {
        let t = p * PIT_S;
        // Wading (a bounce in the knees), a jump, down to sit in the balls, up again.
        let wade = (if t < 2.4 || t > 10.8 { 1.0 } else { 0.0 })
            * 0.5
            * (1.0 - (((t % 0.8) / 0.8) * TAU).cos());
        let at = track(&at_keys, t);
        let hip = track(&hip_keys, t);
        // The feet: on the bottom, drawn up in the jump, out in front sitting (the knees up).
        let feet = moved(&feet_keys, t, [0.0, 0.05, 0.0]);
        let knee = track(&knee_keys, t);
        // Sitting, a ball scooped up and tossed: the left at 5.0, the right at 6.2, ... (1.2 s each).
        let toss = if t > 4.8 && t < 9.6 {
            ((t - 4.8) / 1.2) % 1.0
        } else {
            -1.0
        };
        let left_toss = t > 4.8 && t < 9.6 && ((t - 4.8) / 1.2).floor() % 2.0 == 0.0;
        let up = if toss < 0.0 {
            0.0
        } else {
            (std::f64::consts::PI * smooth(toss)).sin()
        };
        let look = track(&look_keys, t);
        let b = Body {
            at: add_v(at, [0.0, -0.035 * wade, 0.0], 1.0),
            hip: hip + 6.0 * wade,
            bend: 6.0,
            head: [look - 30.0 * up, 0.0, 0.0],
            breath: t / 4.0,
            l: feet,
            r: feet,
            kl: Some([-0.12 - 0.3 * knee, knee * 0.8, 1.0]),
            kr: Some([0.12 + 0.3 * knee, knee * 0.8, 1.0]),
            ..BODY0
        };
        let pose = body(b);
        // The hands through the balls standing (swishing them about), over the head in the jump, scooping and
        // tossing sitting.
        let swish = 0.08 * ((t / 1.6) * TAU).sin();
        let sitting = smooth(0f64.max(((t - 4.1) / 0.5).min((9.9 - t) / 0.5)));
        let jump = (1.0 - (t - 2.95).abs() / 0.3).max(0.0);
        let hand = |sx: f64, tossing: bool| -> Vec3 {
            let wading = [sx * 0.3 + swish, top + 0.04, 0.22];
            let air = [sx * 0.28, 1.9, 0.12];
            let low = [sx * 0.26, top - 0.02, 0.36];
            let high = [sx * 0.14, top + 0.75, 0.24];
            let seat = if tossing {
                [
                    low[0] + (high[0] - low[0]) * up,
                    low[1] + (high[1] - low[1]) * up,
                    low[2] + (high[2] - low[2]) * up,
                ]
            } else {
                low
            };
            let stood = [
                wading[0] + (air[0] - wading[0]) * jump,
                wading[1] + (air[1] - wading[1]) * jump,
                wading[2] + (air[2] - wading[2]) * jump,
            ];
            [
                stood[0] + (seat[0] - stood[0]) * sitting,
                stood[1] + (seat[1] - stood[1]) * sitting,
                stood[2] + (seat[2] - stood[2]) * sitting,
            ]
        };
        arms(
            &pose,
            Some(hp(
                hand(-1.0, left_toss),
                [-0.8, -0.5, -0.3],
                40.0,
                wrist('l', 10.0, 0.0),
            )),
            Some(hp(
                hand(1.0, !left_toss && toss >= 0.0),
                [0.8, -0.5, -0.3],
                40.0,
                wrist('r', 10.0, 0.0),
            )),
        )
    }
}

// --- the play tent ------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct TentFit {
    pub fit: Fit,
    pub crawl: f64,
    /// The floor's height (m), climbed onto crawling in over the sill.
    pub floor: f64,
}
impl Fitted for TentFit {
    fn set_s(&mut self, s: f64) {
        self.fit.s = s;
    }
    fn base(&self) -> Fit {
        self.fit
    }
}

/// The play tent: a six-sided teepee 0.46 m out to its corners, its front face 0.4 m from the middle with the door
/// in it (0.32 m wide at the foot, 0.56 m high), a mat on its floor (3 cm). The child kneels down at the door (the
/// feet `to` m out), crawls in `crawl` m (the hips to the middle) and sits back on the heels.
pub static PLAY_TENT: LazyLock<Vec<Size<TentFit>>> = LazyLock::new(|| {
    sizes("tentPlay", &[0.63], |s| TentFit {
        fit: Fit::new(s, 0.66),
        crawl: 0.64,
        floor: 0.0,
    })
});
/// The playhouse (`model.playhouse`, 2 x 2): its front 0.70 m from the middle with a doorway 0.66 m wide and 1.05 m
/// high in it, its floor 0.06 m up (`floor`, climbed onto crawling in over the sill), its back wall's inside 0.64 m
/// behind the middle. Knelt down as far out of the door as at the tent's, crawled in to its middle (3 cm short of it:
/// a crawl of 0.94 m drags a child's kneeling feet along the floor at a standing ankle's height, as `check-clips`
/// sees it).
pub static HOUSE_PLAY: LazyLock<Vec<Size<TentFit>>> = LazyLock::new(|| {
    sizes("housePlay", &[0.63], |s| TentFit {
        fit: Fit::new(s, 0.96),
        crawl: 0.93,
        floor: 0.06,
    })
});
const TENT_S: f64 = 24.0;
/// The tent's crawl: this far (m) in this long (s), in four steps; a longer one as long for its length, in as many more.
const TENT_CRAWL_M: f64 = 0.64;
const TENT_CRAWL_S: f64 = 3.0;
const TENT_CRAWL_STEPS: f64 = 4.0;
/// On hands and knees (the yoga's table, a child's): the pelvis, its pitch, the hands ahead.
const TABLE_AT: Vec3 = [0.0, -0.48, 0.32];
const TABLE_HIP: f64 = 85.0;
const TABLE_HANDS: f64 = 0.8;
const SEATED_AT: Vec3 = [0.0, -0.62, -0.02];
const SEATED_HIP: f64 = -2.0;

/// In steps: a limb's share of the way from `t0` to `t1` in `n` steps (each in its `half` of a step), and its lift.
fn gait(t: f64, t0: f64, t1: f64, n: f64, half: f64) -> (f64, f64) {
    if t <= t0 {
        return (0.0, 0.0);
    }
    if t >= t1 {
        return (1.0, 0.0);
    }
    let c = ((t - t0) / (t1 - t0)) * n;
    let i = c.floor();
    let k = ((c - i - half * 0.5) / 0.5).min(1.0).max(0.0);
    ((i + smooth(k)) / n, (std::f64::consts::PI * k).sin())
}

fn mixv(a: Vec3, b: Vec3, u: f64) -> Vec3 {
    [
        a[0] + (b[0] - a[0]) * u,
        a[1] + (b[1] - a[1]) * u,
        a[2] + (b[2] - a[2]) * u,
    ]
}

fn tent_pose(f: TentFit) -> impl Fn(f64) -> PoseSpec {
    let d = f.crawl / f.fit.s;
    // In, then out (the same steps backwards).
    let go = TENT_CRAWL_S * (f.crawl / TENT_CRAWL_M);
    let in_: [f64; 2] = [1.8, 1.8 + go];
    let out: [f64; 2] = [23.0 - go, 23.0];
    let steps = (TENT_CRAWL_STEPS * (f.crawl / TENT_CRAWL_M)).round();
    // The floor's height (the clip's m).
    let floor = f.floor / f.fit.s;
    let s = f.fit.s;
    let down_keys = vec![
        tk(0.0, 0.0),
        tk(0.7, 0.5),
        tk(1.6, 1.0),
        tk(19.9, 1.0),
        tk(23.2, 1.0),
        tk(23.6, 0.5),
        tk(24.0, 0.0),
    ];
    let sat_keys = vec![
        tk(0.0, 0.0),
        tk(in_[1] + 0.2, 0.0),
        tk(in_[1] + 1.0, 1.0),
        tk(out[0] - 1.0, 1.0),
        tk(out[0] - 0.2, 0.0),
    ];
    move |p| {
        let t = p * TENT_S;
        let going = if t < 12.0 { in_ } else { out };
        let way = |k: f64| if t < 12.0 { k } else { 1.0 - k };
        // The body's way in (or out), even; each limb's in its steps, the left hand with the right knee.
        let fk = ((t - going[0]) / (going[1] - going[0])).min(1.0).max(0.0);
        let reach = way(if t < going[0] { 0.0 } else { fk }) * d;
        let limb = |half: f64| -> (f64, f64) {
            let (k, lift) = gait(t, going[0], going[1], steps, half);
            (way(k) * d, lift)
        };
        let (hl, lift_hl) = limb(0.0);
        let (hr, lift_hr) = limb(1.0);
        // (The knees slide along the soft mat, the shins on it.)
        let (kr, _) = limb(0.0);
        let (kl, _) = limb(1.0);
        // Down to hands and knees, back onto the heels inside, forward again, up outside.
        let down = track(&down_keys, t);
        let sat = track(&sat_keys, t);
        // (Up onto the floor over the first half metre in; a foot, while the other limb steps: still as it rises.)
        let onto = |k: f64| -> Vec3 { [0.0, floor * smooth((k * s / 0.5).min(1.0)), 0.0] };
        let up = onto(reach);
        let stood = [0.0; 3];
        let crouched = [0.0, -0.42, -0.06];
        let table = add_v(TABLE_AT, [0.0, 0.0, reach], 1.0);
        let seated = add_v(SEATED_AT, [0.0, 0.0, d], 1.0);
        let pelvis = add_v(
            mixv(
                if down < 0.5 {
                    mixv(stood, crouched, down * 2.0)
                } else {
                    mixv(crouched, table, (down - 0.5) * 2.0)
                },
                seated,
                sat,
            ),
            up,
            1.0,
        );
        let hip = (if down < 0.5 {
            30.0 * down * 2.0
        } else {
            30.0 + (TABLE_HIP - 30.0) * (down - 0.5) * 2.0
        }) * (1.0 - sat)
            + SEATED_HIP * sat;
        // Playing, sat back: the hands busy on the mat in front, the head down to them; a look up now and then.
        let play = sat * (0.5 + 0.5 * ((t / 1.4) * TAU).sin());
        let look_up = sat * (1.0 - (t - 12.5).abs() / 1.2).max(0.0);
        // From the feet (crouched) onto the knees and the tops of the feet, the knees then stepping in (or out) in turn.
        let kneel = smooth(((down - 0.5) * 2.0).min(1.0).max(0.0));
        let ankle = |z: f64, other: f64| -> Vec3 {
            add_v(
                mixv([0.0; 3], add_v(KNEEL, [0.0, 0.0, z], 1.0), kneel),
                onto(other),
                1.0,
            )
        };
        let b = Body {
            at: pelvis,
            hip,
            bend: -6.0 * (1.0 - sat) + 8.0 * sat,
            head: [
                -6.0 * (1.0 - sat) + (22.0 - 34.0 * look_up) * sat,
                10.0 * ((t / 5.0) * TAU).sin() * sat,
                0.0,
            ],
            breath: t / 4.0,
            l: ankle(kl, kr),
            r: ankle(kr, kl),
            fl: if kneel > 0.5 { FLAT } else { [0.0, -4.0, 0.0] },
            fr: if kneel > 0.5 { FLAT } else { [0.0, 4.0, 0.0] },
            kl: Some([0.0, -0.3 * kneel, 1.0]),
            kr: Some([0.0, -0.3 * kneel, 1.0]),
            ..BODY0
        };
        let pose = body(b);
        let on_floor = |z: f64, lift: f64, sx: f64| -> Vec3 {
            [sx * 0.2, 0.03 + 0.05 * lift + up[1], TABLE_HANDS + z]
        };
        let toys = |sx: f64| -> Vec3 {
            [
                sx * (0.12 + 0.05 * play),
                0.12 + 0.06 * (if sx < 0.0 { play } else { 1.0 - play }) + up[1],
                d + 0.42,
            ]
        };
        let hand = |sx: f64, z: f64, lift: f64| -> Vec3 {
            let floor = on_floor(z, lift, sx);
            let knees = [sx * 0.14, 0.62, 0.3];
            let at = if down < 1.0 {
                mixv(knees, floor, (down * 2.0 - 1.0).max(0.0))
            } else {
                floor
            };
            mixv(at, toys(sx), sat)
        };
        arms(
            &pose,
            Some(hp(
                hand(-1.0, hl, lift_hl),
                [-0.8, -0.5, -0.3],
                85.0,
                wrist('l', -50.0 * (1.0 - sat), 0.0),
            )),
            Some(hp(
                hand(1.0, hr, lift_hr),
                [0.8, -0.5, -0.3],
                85.0,
                wrist('r', -50.0 * (1.0 - sat), 0.0),
            )),
        )
    }
}

pub fn play_clips() -> Vec<ClipDef> {
    let mut out = Vec::new();
    for s in BALL_PIT.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(PIT_S, true).open(),
            pit_pose(s.fit),
        ));
    }
    for s in PLAY_TENT.iter().chain(HOUSE_PLAY.iter()) {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(TENT_S, true).open(),
            tent_pose(s.fit),
        ));
    }
    out
}
