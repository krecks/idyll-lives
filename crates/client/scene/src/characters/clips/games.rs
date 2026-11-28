//! Games and sport at things (`ACTIONS.play`, `ACTIONS.exercise` and `STEP_IN` pick them by object): darts thrown at
//! the board, a pool shot bent over the rail, a foosball table's rods turned, a table-tennis rally, plates smashed
//! into the bin, a bouldering problem climbed on the wall and a yoga flow on the mat: a port of
//! characters/clips/games.ts (S-03). Things at fixed heights have their clips in sizes, as the climbing frame's
//! (`street`): each is fitted to a body of its share `s` of the reference skeleton's size, standing `to` m from the
//! object's middle. The darts, the rally and the yoga are body-relative: one size. The cue, the bat and the darts
//! are drawn in the hands, the hands close on them.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Rot, Vec3, cycle};
use super::idle::{ArmAt, TAU, breathe, hang_arms_default};
use super::ik::{
    ArmOptions, LegOptions, add_v, arm_ik, foot_ik, lerp_v, norm, point_on, sub, wrist,
};
use super::street::{Fit, SHARES_172, Size, climb_clip, sizes};
use client_base::noise::smooth;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::LazyLock;

// --- tracks: values keyed in time ---------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
pub enum TEase {
    Smooth,
    Out,
    In,
    Linear,
}

/// A key: at time `t` the value `v`, eased into from the key before.
#[derive(Clone, Copy)]
pub struct TKey<T> {
    pub t: f64,
    pub v: T,
    pub e: TEase,
}

pub fn tk<T>(t: f64, v: T) -> TKey<T> {
    TKey {
        t,
        v,
        e: TEase::Smooth,
    }
}
pub fn tk_out<T>(t: f64, v: T) -> TKey<T> {
    TKey {
        t,
        v,
        e: TEase::Out,
    }
}
pub fn tk_in<T>(t: f64, v: T) -> TKey<T> {
    TKey { t, v, e: TEase::In }
}

fn eased(e: TEase, u: f64) -> f64 {
    match e {
        TEase::Linear => u,
        TEase::Out => 1.0 - (1.0 - u) * (1.0 - u),
        TEase::In => u * u,
        TEase::Smooth => smooth(u),
    }
}

/// A value a track can carry: a number or a vector.
pub trait Track: Copy {
    fn lerp(a: Self, b: Self, u: f64) -> Self;
}
impl Track for f64 {
    fn lerp(a: f64, b: f64, u: f64) -> f64 {
        a + (b - a) * u
    }
}
impl Track for Vec3 {
    fn lerp(a: Vec3, b: Vec3, u: f64) -> Vec3 {
        lerp_v(a, b, u)
    }
}

/// The value of `keys` (in time order) at `t`: eased from key to key, held before the first and after the last.
pub fn track<T: Track>(keys: &[TKey<T>], t: f64) -> T {
    if t <= keys[0].t {
        return keys[0].v;
    }
    for i in 1..keys.len() {
        let (t1, b, e) = (keys[i].t, keys[i].v, keys[i].e);
        if t > t1 {
            continue;
        }
        let (t0, a) = (keys[i - 1].t, keys[i - 1].v);
        let u = eased(e, if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 });
        return T::lerp(a, b, u);
    }
    keys[keys.len() - 1].v
}

/// A foot (or a hand) going from place to place (`keys`): as `track`, lifted clear by `lift` (m, at the middle of
/// each move) between two places.
pub fn moved(keys: &[TKey<Vec3>], t: f64, lift: Vec3) -> Vec3 {
    let at = track(keys, t);
    for i in 1..keys.len() {
        let (t0, a) = (keys[i - 1].t, keys[i - 1].v);
        let (t1, b) = (keys[i].t, keys[i].v);
        if t <= t0
            || t >= t1
            || ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt() < 1e-3
        {
            continue;
        }
        let k = (std::f64::consts::PI * (t - t0) / (t1 - t0)).sin();
        return add_v(at, lift, k);
    }
    at
}

// --- the body -----------------------------------------------------------------------------------

#[derive(Clone, Copy)]
pub struct Body {
    /// The pelvis moved from rest (m), pitched forward `hip` and turned `yaw` (deg, + to the right).
    pub at: Vec3,
    pub hip: f64,
    pub yaw: f64,
    /// The back bent forward `bend`, turned `twist` (+ to the right) and bent `side` (+ to the left), deg, spread over the spine.
    pub bend: f64,
    pub twist: f64,
    pub side: f64,
    /// The head on the chest: nod (+ down), turn (+ right), tilt (deg).
    pub head: Vec3,
    pub breath: f64,
    /// The ankles from their rest places (m), the feet's world turn (DSL Euler) and where the knees point.
    pub l: Vec3,
    pub r: Vec3,
    pub fl: Rot,
    pub fr: Rot,
    pub kl: Option<Vec3>,
    pub kr: Option<Vec3>,
}

pub const BODY0: Body = Body {
    at: [0.0; 3],
    hip: 0.0,
    yaw: 0.0,
    bend: 0.0,
    twist: 0.0,
    side: 0.0,
    head: [0.0; 3],
    breath: 0.0,
    l: [0.0; 3],
    r: [0.0; 3],
    fl: [0.0, -4.0, 0.0],
    fr: [0.0, 4.0, 0.0],
    kl: None,
    kr: None,
};

impl Default for Body {
    fn default() -> Body {
        BODY0
    }
}

/// A body pose: pelvis, spine and head, the feet put where `o` says (leg IK). It breathes in the chest only: the
/// pelvis keeps still over planted feet.
pub fn body(o: Body) -> PoseSpec {
    let b = breathe(o.breath, 0.7);
    let (bend, tw, sd, h) = (o.bend, o.twist, o.side, o.head);
    let bx = |k: &str| b.get(k).map_or(0.0, |v| v[0]);
    let spec = PoseSpec::new()
        .with_move(o.at)
        .with("pelvis", [o.hip, o.yaw, 0.0])
        .with("spine_01", [bend * 0.35, tw * 0.25, sd * 0.3])
        .with(
            "spine_02",
            [bend * 0.35 + bx("spine_02"), tw * 0.35, sd * 0.35],
        )
        .with(
            "spine_03",
            [bend * 0.3 + bx("spine_03"), tw * 0.4, sd * 0.35],
        )
        .with_opt("clavicle_l", b.get("clavicle"))
        .with(
            "clavicle_r",
            [0.0, 0.0, -b.get("clavicle").map_or(0.0, |v| v[2])],
        )
        .with("neck_01", [h[0] * 0.4, h[1] * 0.35, h[2] * 0.3])
        .with("Head", [h[0] * 0.6, h[1] * 0.65, h[2] * 0.7]);
    let l = foot_ik(
        'l',
        o.l,
        &spec,
        LegOptions {
            foot: Some(o.fl),
            pole: o.kl,
            wide: None,
        },
    );
    let r = foot_ik(
        'r',
        o.r,
        &spec,
        LegOptions {
            foot: Some(o.fr),
            pole: o.kr,
            wide: None,
        },
    );
    spec.clone().merge(l).merge(r)
}

/// An arm's place and its IK options (`at` and the rest as `ArmOptions`).
pub type Hand = ArmAt;

/// A hand with `palm` on.
pub fn hp(at: Vec3, pole: Vec3, pronate: f64, hand: Rot) -> Hand {
    ArmAt {
        at,
        opts: ArmOptions::new()
            .palm()
            .pole(pole)
            .pronate(pronate)
            .hand(hand),
    }
}

/// The arms placed by IK on `b` (a side None: hanging).
pub fn arms(b: &PoseSpec, l: Option<Hand>, r: Option<Hand>) -> PoseSpec {
    let mut out = b.clone().merge(hang_arms_default());
    if let Some(l) = l {
        out = out.merge(arm_ik('l', l.at, b, l.opts));
    }
    if let Some(r) = r {
        out = out.merge(arm_ik('r', r.at, b, r.opts));
    }
    out
}

/// A hand held open (the clip's own fingers: the rest pose, not `GRIP`).
pub fn open(side: char) -> PoseSpec {
    let z = [0.0; 3];
    PoseSpec::new()
        .with(format!("fingers_01_{side}"), z)
        .with(format!("fingers_02_{side}"), z)
        .with(format!("thumb_01_{side}"), [0.0, 0.0, 6.0])
        .with(format!("thumb_02_{side}"), z)
}

/// The ankle raised on tiptoe by `tip` m (the heel up about the ball of the foot, 0.17 m ahead), and the foot's
/// pitch for it (deg).
pub fn tiptoe(tip: f64) -> (Vec3, f64) {
    let a = (tip / 0.17).min(0.9).asin();
    (
        [0.0, tip, -0.17 * (1.0 - a.cos())],
        (a * 180.0) / std::f64::consts::PI,
    )
}

// --- darts --------------------------------------------------------------------------------------

/// Darts (`dartboard`): side-on at the line, the right foot forward and the weight on it, the dart up by the eye;
/// three throws, then a step back off the line to read the score, and in again.
const DART_S: f64 = 7.2;
const THROWS: [f64; 3] = [0.1, 1.85, 3.6];
const AIM: Vec3 = [0.12, 1.6, 0.31];
const DRAW: Vec3 = [0.14, 1.63, 0.15];
const LET_GO: Vec3 = [0.12, 1.57, 0.62];
const FOLLOW: Vec3 = [0.12, 1.47, 0.62];
const LOW: Vec3 = [0.17, 1.0, 0.16];

struct Darts {
    hand: Vec<TKey<Vec3>>,
    flex: Vec<TKey<f64>>,
    in_hand: Vec<[f64; 2]>,
    r: Vec<TKey<Vec3>>,
    at: Vec<TKey<Vec3>>,
    yaw: Vec<TKey<f64>>,
}

static DARTS: LazyLock<Darts> = LazyLock::new(|| {
    let mut hand = vec![tk(0.0, AIM)];
    let mut flex = vec![tk(0.0, -35.0)];
    for (i, &t0) in THROWS.iter().enumerate() {
        hand.push(tk(t0 + 0.12, add_v(AIM, [0.0, 0.0, 0.025], 1.0)));
        hand.push(tk(t0 + 0.28, DRAW));
        hand.push(tk_out(t0 + 0.4, LET_GO));
        hand.push(tk(t0 + 0.6, FOLLOW));
        hand.push(tk(t0 + 0.85, FOLLOW));
        flex.push(tk(t0 + 0.28, -45.0));
        flex.push(tk_out(t0 + 0.4, 10.0));
        flex.push(tk(t0 + 0.6, 30.0));
        flex.push(tk(t0 + 0.85, 30.0));
        if i < THROWS.len() - 1 {
            hand.push(tk(t0 + 1.45, AIM));
            flex.push(tk(t0 + 1.45, -35.0));
        }
    }
    hand.push(tk(5.0, LOW));
    hand.push(tk(6.75, LOW));
    hand.push(tk(DART_S, AIM));
    // When a dart is in the throwing hand (shares of the clip): from taking the next from the left hand (1.2 s after
    // a throw) to letting it go (0.4 s into the throw), and back in hand for the first once the score is read.
    let mut in_hand: Vec<[f64; 2]> = THROWS
        .iter()
        .enumerate()
        .map(|(i, &t0)| {
            [
                if i > 0 {
                    (THROWS[i - 1] + 1.2) / DART_S
                } else {
                    0.0
                },
                (t0 + 0.4) / DART_S,
            ]
        })
        .collect();
    in_hand.push([6.8 / DART_S, 1.0]);
    flex.push(tk(5.0, 10.0));
    flex.push(tk(6.75, 10.0));
    flex.push(tk(DART_S, -35.0));
    // The feet: the right on the line, back a step to read the score, and in again.
    let on_line = [-0.02, 0.0, 0.14];
    let stepped = [0.02, 0.0, -0.1];
    let r = vec![
        tk(0.0, on_line),
        tk(5.05, on_line),
        tk(5.5, stepped),
        tk(6.3, stepped),
        tk(6.75, on_line),
    ];
    // The pelvis: over the front foot throwing, over the back one while the front steps.
    let at = vec![
        tk(0.0, [0.02, -0.012, 0.05]),
        tk(4.6, [0.02, -0.012, 0.05]),
        tk(5.05, [-0.06, -0.008, -0.1]),
        tk(5.5, [-0.03, -0.004, -0.12]),
        tk(6.3, [-0.06, -0.008, -0.11]),
        tk(6.75, [0.02, -0.012, 0.05]),
    ];
    let yaw = vec![
        tk(0.0, -30.0),
        tk(4.6, -30.0),
        tk(5.5, -14.0),
        tk(6.3, -14.0),
        tk(6.75, -30.0),
    ];
    Darts {
        hand,
        flex,
        in_hand,
        r,
        at,
        yaw,
    }
});

/// When a dart is in the throwing hand (shares of the clip; `PROPS.dart`).
pub fn dart_in_hand() -> &'static [[f64; 2]] {
    &DARTS.in_hand
}

fn dart_pose(p: f64) -> PoseSpec {
    let d = &*DARTS;
    let t = p * DART_S;
    let yaw = track(&d.yaw, t);
    // Leaning in a little more as each dart goes.
    let lean = 4.0
        + THROWS.iter().fold(0.0, |n, &t0| {
            n + 5.0 * (1.0 - (t - t0 - 0.42).abs() / 0.3).max(0.0)
        });
    let twist = -8.0;
    let b = body(Body {
        breath: p * 2.0,
        at: track(&d.at, t),
        yaw,
        twist,
        bend: lean,
        head: [-6.0 - lean * 0.5, -(yaw + twist), 0.0],
        l: [-0.06, 0.0, -0.16],
        fl: [0.0, -55.0, 0.0],
        r: moved(&d.r, t, [0.0, 0.06, 0.0]),
        fr: [0.0, -15.0, 0.0],
        ..BODY0
    });
    arms(
        &b,
        Some(hp(
            [-0.03, 1.1, 0.25],
            [-0.6, -1.0, -0.1],
            30.0,
            wrist('l', 20.0, 0.0),
        )),
        Some(hp(
            track(&d.hand, t),
            [0.1, -0.6, 0.8],
            0.0,
            wrist('r', track(&d.flex, t), 0.0),
        )),
    )
}

// --- pool ---------------------------------------------------------------------------------------

/// The pool table: the cloth 0.75 m up (the rails 0.785), the long rails' outer faces 0.7 m out from the middle. A
/// shot from the long side: bent over the rail, the left hand bridging on the cloth, the right forearm hanging from
/// the elbow; two practice strokes, a slow back swing and the stroke through, then up to watch the balls and chalk the cue.
pub static POOL: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("poolShot", &SHARES_172, |s| Fit::new(s, 0.72 + 0.32 * s)));
const BED: f64 = 0.75;
const POOL_S: f64 = 8.0;

fn pool_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    // The stroke (m along the cue, + through): two practice strokes, the back swing, the shot.
    let stroke = vec![
        tk(0.0, 0.0),
        tk(1.2, 0.0),
        tk(1.55, -0.1),
        tk(1.9, 0.05),
        tk(2.25, -0.1),
        tk(2.6, 0.03),
        tk(2.9, 0.0),
        tk(3.3, -0.15),
        tk_out(3.45, 0.17),
        tk(4.2, 0.17),
        tk(4.9, 0.1),
    ];
    // How far down into the stance (0 up, 1 down over the cue).
    let down_keys = vec![tk(0.0, 0.0), tk(1.2, 1.0), tk(4.2, 1.0), tk(5.0, 0.0)];
    let bridge = [-0.02, (BED + 0.025) / s, (to - (0.62 - 0.2 * s)) / s];
    let goal = (BED + 0.27) / s;
    let stance = |lean: f64, down: f64, p: f64| -> PoseSpec {
        body(Body {
            breath: p * 3.0,
            at: [
                0.02,
                -0.03 * down,
                -0.1 * (lean * std::f64::consts::PI / 180.0).sin(),
            ],
            hip: 0.5 * lean,
            bend: 0.5 * lean + 3.0,
            yaw: -28.0,
            twist: 10.0 * down,
            head: [-0.8 * lean + 6.0, 18.0 + 6.0 * down, 0.0],
            l: [-0.04, 0.0, 0.1],
            fl: [0.0, -22.0, 0.0],
            r: [0.1, 0.0, -0.22],
            fr: [0.0, 40.0, 0.0],
            ..BODY0
        })
    };
    // How far over the cue (found on the first frame baked: the reference skeleton is there only then).
    let lean_c = Cell::new(-1.0f64);
    move |p| {
        if lean_c.get() < 0.0 {
            let mut lean = 20.0f64;
            for _ in 0..40 {
                lean = (lean
                    + (point_on(&stance(lean, 1.0, 0.0), "Head", [0.0; 3])[1] - goal) * 100.0)
                    .max(0.0)
                    .min(72.0);
            }
            lean_c.set(lean);
        }
        let lean = lean_c.get();
        let t = p * POOL_S;
        let down = track(&down_keys, t);
        let b = stance(4.0 + (lean - 4.0) * down, down, p);
        // The cue: from the grip by the right hip down to the bridge; the grip moves along it.
        let grip0 = [0.13, bridge[1] + 0.16, bridge[2] - 0.78];
        let grip = add_v(grip0, norm(sub(bridge, grip0)), track(&stroke, t));
        // Up: chalking the cue held upright in the left hand.
        let c = t * TAU * 1.5;
        let chalk_l = [-0.04, 1.18, 0.26];
        let chalk_r = [-0.01 + 0.02 * c.cos(), 1.34 + 0.01 * c.sin(), 0.27];
        let u = smooth(down);
        arms(
            &b,
            Some(hp(
                lerp_v(chalk_l, bridge, u),
                [-1.0, -0.4, -0.1],
                10.0 + 80.0 * u,
                wrist('l', 10.0 - 40.0 * u, 0.0),
            )),
            Some(hp(
                lerp_v(chalk_r, grip, u),
                lerp_v([0.6, -1.0, -0.2], [0.3, 1.0, -0.6], u),
                20.0,
                wrist('r', 10.0, 0.0),
            )),
        )
        .merge(open('l'))
    }
}

// --- foosball -----------------------------------------------------------------------------------

/// The foosball table: eight rods 0.15 m apart, the front team's handles 0.84 m up and 0.46 m out from the middle; a
/// player at each pair (`STEP_IN` lanes, a clip each: `foos_clip`, the hands `FOOS_HANDS` either side).
pub static FOOS: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("foosball", &SHARES_172, |s| Fit::new(s, 0.47 + 0.33 * s)));
pub const FOOS_LANES: [f64; 2] = [-0.45, 0.075];
/// Half the spacing of each lane's two handles (m).
const FOOS_HANDS: [f64; 2] = [0.075, 0.15];
/// The clip of size `clip` for lane `lane` (an index of `FOOS_LANES`), named as the climbing frame's.
pub fn foos_clip(clip: &str, lane: usize) -> String {
    climb_clip(clip, lane)
}
const FOOS_S: f64 = 3.2;

fn foos_pose(fit: Fit, lane: usize) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    let hy = 0.84 / s;
    let hz = (to - 0.47) / s;
    let hx = FOOS_HANDS[lane] / s;
    move |p| {
        let t = p * FOOS_S;
        let kick = ((t / 0.8) * TAU).sin();
        let block = ((t / 1.6) * TAU + 1.0).sin();
        let follow = (p * TAU).sin();
        let b = body(Body {
            breath: p * 2.0,
            at: [0.015 * follow, -0.035, 0.02],
            bend: 14.0 + 2.0 * kick.abs(),
            twist: 4.0 * follow,
            head: [28.0, 6.0 * follow, 0.0],
            l: [-0.05, 0.0, 0.0],
            r: [0.05, 0.0, 0.0],
            ..BODY0
        });
        arms(
            &b,
            Some(hp(
                [-hx, hy, hz - 0.025 * (p * TAU * 2.0).sin()],
                [-0.7, -0.6, -0.4],
                70.0 + 30.0 * block,
                wrist('l', 15.0, 0.0),
            )),
            Some(hp(
                [hx, hy, hz + 0.03 * (p * TAU * 2.0 + 1.0).sin()],
                [0.7, -0.6, -0.4],
                70.0 + 45.0 * kick,
                wrist('r', 15.0, 0.0),
            )),
        )
    }
}

// --- table tennis -------------------------------------------------------------------------------

/// A table-tennis rally: the ready stance (knees bent, leant in, the bat hand in front), a forehand and a backhand,
/// the weight going with each, the bat in the closed right hand.
const PONG_S: f64 = 1.8;
const READY: Vec3 = [0.16, 1.0, 0.38];

struct Pong {
    hand: Vec<TKey<Vec3>>,
    twist: Vec<TKey<f64>>,
    pron: Vec<TKey<f64>>,
    flex: Vec<TKey<f64>>,
    shift: Vec<TKey<f64>>,
}

static PONG: LazyLock<Pong> = LazyLock::new(|| Pong {
    hand: vec![
        tk(0.0, READY),
        tk(0.3, [0.44, 0.93, 0.04]),
        tk_out(0.42, [0.06, 1.2, 0.54]),
        tk(0.55, [-0.06, 1.3, 0.5]),
        tk(0.9, READY),
        tk(1.15, [-0.06, 0.98, 0.2]),
        tk_out(1.27, [0.25, 1.12, 0.5]),
        tk(1.4, [0.35, 1.18, 0.42]),
        tk(PONG_S, READY),
    ],
    twist: vec![
        tk(0.0, 0.0),
        tk(0.3, 32.0),
        tk_out(0.42, -14.0),
        tk(0.55, -22.0),
        tk(0.9, 0.0),
        tk(1.15, -14.0),
        tk_out(1.27, 8.0),
        tk(1.4, 14.0),
        tk(PONG_S, 0.0),
    ],
    pron: vec![
        tk(0.0, 20.0),
        tk(0.3, -30.0),
        tk(0.55, 10.0),
        tk(0.9, 20.0),
        tk(1.15, 75.0),
        tk(1.4, 60.0),
        tk(PONG_S, 20.0),
    ],
    flex: vec![
        tk(0.0, 0.0),
        tk(0.3, -25.0),
        tk(0.42, 15.0),
        tk(0.9, 0.0),
        tk(1.15, 40.0),
        tk(1.27, -10.0),
        tk(PONG_S, 0.0),
    ],
    shift: vec![
        tk(0.0, 0.0),
        tk(0.3, 0.04),
        tk(0.5, -0.02),
        tk(0.9, 0.0),
        tk(1.15, -0.02),
        tk(1.35, 0.03),
        tk(PONG_S, 0.0),
    ],
});

fn pong_pose(p: f64) -> PoseSpec {
    let g = &*PONG;
    let t = p * PONG_S;
    let tw = track(&g.twist, t);
    let shift = track(&g.shift, t);
    let b = body(Body {
        breath: p,
        at: [shift, -0.07, 0.03],
        hip: 10.0,
        bend: 16.0,
        twist: tw,
        head: [12.0, -0.8 * tw, 0.0],
        l: [-0.09, 0.0, 0.03],
        fl: [0.0, -12.0, 0.0],
        r: [0.09, 0.0, -0.03],
        fr: [0.0, 12.0, 0.0],
        ..BODY0
    });
    arms(
        &b,
        Some(hp(
            [-0.22 - 0.4 * shift, 1.02, 0.28 - 0.003 * tw],
            [-0.6, -1.0, -0.2],
            20.0,
            wrist('l', 10.0, 0.0),
        )),
        Some(hp(
            track(&g.hand, t),
            [0.7, -1.0, -0.3],
            track(&g.pron, t),
            wrist('r', track(&g.flex, t), 0.0),
        )),
    )
}

// --- smashing plates ----------------------------------------------------------------------------

/// The plate-smash bin: the crate 0.6 m high, its front 0.09 m out from the middle and 0.08 m to the right of it, the
/// plates stacked to 0.58 m on the stool 0.28 m to their left, 0.25 m out. Turned and bent to the stack, a plate
/// taken in both hands, up and back over the right shoulder, and thrown down into the crate overarm; a look in
/// after it. The plate is mimed.
pub static SMASH: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("smashPlate", &SHARES_172, |s| Fit::new(s, 0.48 + 0.15 * s)));
const SMASH_S: f64 = 3.4;

fn smash_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    let plate = [-0.28 / s, 0.6 / s, (to - 0.25) / s];
    let crate_ = [0.08 / s, 0.62 / s, (to - 0.09) / s];
    // Bent to the stack as far as its height needs.
    let reach = ((1.1 - plate[1]) / 0.5).max(0.0).min(1.0);
    let lower = [0.18, 0.98, 0.14];
    let hand = vec![
        tk(0.0, lower),
        tk(0.75, add_v(plate, [0.05, 0.03, 0.0], 1.0)),
        tk(0.95, add_v(plate, [0.05, 0.03, 0.0], 1.0)),
        tk(1.5, [0.27, 1.72, -0.1]),
        tk_out(1.72, [crate_[0] - 0.02, crate_[1] + 0.35, crate_[2] + 0.02]),
        tk(2.3, [crate_[0] - 0.02, crate_[1] + 0.3, crate_[2]]),
        tk(SMASH_S, lower),
    ];
    let other = vec![
        tk(0.0, [-0.18, 0.98, 0.14]),
        tk(0.75, add_v(plate, [-0.07, 0.02, -0.02], 1.0)),
        tk(0.95, add_v(plate, [-0.07, 0.02, -0.02], 1.0)),
        tk(1.5, [-0.1, 1.3, 0.42]),
        tk(1.72, [-0.24, 1.02, 0.02]),
        tk(2.3, [-0.22, 1.0, 0.06]),
        tk(SMASH_S, [-0.18, 0.98, 0.14]),
    ];
    let bend_k = vec![
        tk(0.0, 2.0),
        tk(0.75, 8.0 + 40.0 * reach),
        tk(0.95, 8.0 + 40.0 * reach),
        tk(1.5, -6.0),
        tk_out(1.72, 26.0),
        tk(2.3, 28.0),
        tk(SMASH_S, 2.0),
    ];
    let twist_k = vec![
        tk(0.0, 0.0),
        tk(0.75, -26.0),
        tk(0.95, -26.0),
        tk(1.5, 30.0),
        tk_out(1.72, -16.0),
        tk(2.3, -6.0),
        tk(SMASH_S, 0.0),
    ];
    let sink_k = vec![
        tk(0.0, 0.0),
        tk(0.75, 0.1 * reach),
        tk(0.95, 0.1 * reach),
        tk(1.5, 0.0),
        tk(1.72, 0.03),
        tk(2.3, 0.03),
        tk(SMASH_S, 0.0),
    ];
    move |p| {
        let t = p * SMASH_S;
        let bend = track(&bend_k, t);
        let tw = track(&twist_k, t);
        let b = body(Body {
            breath: p,
            at: [
                -0.03 * (-tw / 26.0).max(0.0),
                -track(&sink_k, t),
                0.02 - 0.08 * ((bend - 10.0) / 40.0).max(0.0),
            ],
            hip: 0.4 * bend.max(0.0),
            bend: 0.6 * bend,
            yaw: 0.15 * tw,
            twist: 0.85 * tw,
            head: [8.0 + 0.3 * bend, -0.6 * tw, 0.0],
            l: [-0.04, 0.0, 0.06],
            fl: [0.0, -14.0, 0.0],
            r: [0.05, 0.0, -0.08],
            fr: [0.0, 14.0, 0.0],
            ..BODY0
        });
        arms(
            &b,
            Some(hp(
                track(&other, t),
                [-0.6, -1.0, -0.2],
                40.0,
                wrist('l', 10.0, 0.0),
            )),
            Some(hp(
                track(&hand, t),
                [0.8, -0.5, -0.4],
                30.0,
                wrist('r', 10.0, 0.0),
            )),
        )
    }
}

// --- bouldering ---------------------------------------------------------------------------------

/// The home bouldering wall: a plywood panel from 0.02 m up at 0.38 m behind the middle, leaning 12 degrees over the
/// climber, its holds (`HOLDS`, along the panel from its foot), and the crash mat in front 0.22 m high, where the
/// climber stands. A problem up the middle: hands to the start holds, feet onto the low ones, then a foot, a hand, a
/// foot and a hand to the top, a look down, and a drop to the mat, landing on bent knees; up, and a shake of the
/// arms. The route is made for the reference body and scaled to each size, each place moved onto the nearest real
/// hold in reach.
pub static BOULDER: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    sizes("boulder", &SHARES_172, |s| {
        Fit::new(s, 0.12 + 0.05 * s).up(0.22)
    })
});
const WALL_LEAN: f64 = 12.0 * std::f64::consts::PI / 180.0;
const WALL_Y: f64 = 0.02;
const WALL_Z: f64 = -0.38;
/// The holds: (m to the wall's right of its middle, m up the panel from its foot), as the model has them.
const HOLDS: [[f64; 2]; 18] = [
    [-0.62, 0.35],
    [-0.18, 0.42],
    [0.35, 0.3],
    [0.7, 0.55],
    [-0.45, 0.75],
    [0.05, 0.8],
    [0.52, 0.95],
    [-0.75, 1.1],
    [-0.25, 1.2],
    [0.28, 1.3],
    [0.72, 1.42],
    [-0.55, 1.55],
    [0.0, 1.62],
    [0.45, 1.75],
    [-0.3, 1.95],
    [0.2, 2.05],
    [0.66, 2.1],
    [-0.7, 1.9],
];
/// The crash mat's top (m).
const CRASH: f64 = 0.22;
/// A point `up` m up the panel from its foot and `out` m out of it, `x` to the wall's right (the object's metres).
fn on_panel(x: f64, up: f64, out: f64) -> Vec3 {
    [
        x,
        WALL_Y + up * WALL_LEAN.cos() - out * WALL_LEAN.sin(),
        WALL_Z + up * WALL_LEAN.sin() + out * WALL_LEAN.cos(),
    ]
}
/// The panel's face (m out from the middle) at height y.
fn face_z(y: f64) -> f64 {
    WALL_Z + (y - WALL_Y) * WALL_LEAN.tan()
}
#[derive(Clone, Copy, PartialEq)]
enum Limb {
    Lh,
    Rh,
    Lf,
    Rf,
}
impl Limb {
    fn hand(self) -> bool {
        matches!(self, Limb::Lh | Limb::Rh)
    }
}
/// The problem (the reference body's): each move a limb onto a place, `x` m to the climber's right (scaled by the
/// size) and `up` m over the panel at the mat's top (in the body's size), from `t0` to `t1` of the round.
struct Move {
    limb: Limb,
    x: f64,
    up: f64,
    t0: f64,
    t1: f64,
}
const fn mv(limb: Limb, x: f64, up: f64, t0: f64, t1: f64) -> Move {
    Move {
        limb,
        x,
        up,
        t0,
        t1,
    }
}
const ROUTE: [Move; 8] = [
    mv(Limb::Lh, -0.45, 1.5, 0.05, 0.09),
    mv(Limb::Rh, 0.55, 1.4, 0.07, 0.11),
    mv(Limb::Lf, -0.35, 0.1, 0.13, 0.18),
    mv(Limb::Rf, 0.18, 0.22, 0.2, 0.25),
    mv(Limb::Rf, 0.45, 0.57, 0.28, 0.33),
    mv(Limb::Rh, 0.3, 1.78, 0.36, 0.41),
    mv(Limb::Lf, -0.68, 0.36, 0.44, 0.49),
    mv(Limb::Lh, -0.2, 1.9, 0.52, 0.57),
];
const BOULDER_S: f64 = 16.0;
/// The round after the top: the feet come off (`off`), the hands let go (`drop`), the landing (`land`), up again (`up`).
struct Drop {
    off: f64,
    drop: f64,
    land: f64,
    up: f64,
}
const DROP: Drop = Drop {
    off: 0.66,
    drop: 0.69,
    land: 0.72,
    up: 0.8,
};
const NAN3: Vec3 = [f64::NAN; 3];

struct Climb {
    lh: Vec<TKey<Vec3>>,
    rh: Vec<TKey<Vec3>>,
    lf: Vec<TKey<Vec3>>,
    rf: Vec<TKey<Vec3>>,
    pelvis: Vec<TKey<Vec3>>,
    rest_l: Vec3,
    rest_r: Vec3,
}

fn boulder_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let (s, to) = (fit.s, fit.to);
    // The object's metres in the clip's (the climber at the wall's middle, the mat's top the clip's floor).
    let cv = move |v: Vec3| -> Vec3 { [-v[0] / s, (v[1] - CRASH) / s, (to - v[2]) / s] };
    let up_mat = (CRASH - WALL_Y) / WALL_LEAN.cos();
    // The nearest hold to a place (x the object's), if one is within reach of it.
    let snap = |x: f64, up: f64| -> [f64; 2] {
        let mut best = [x, up];
        let mut d = 0.17;
        for h in HOLDS {
            let e = (h[0] - x).hypot(h[1] - up);
            if e < d {
                best = h;
                d = e;
            }
        }
        best
    };
    // Found on the first frame baked (the reference skeleton is there only while baking).
    let made: Rc<RefCell<Option<Climb>>> = Rc::new(RefCell::new(None));
    let make = move || -> Climb {
        // The ankles' rest places, and the holds' in the clip's metres.
        let foot_rest_l = point_on(&PoseSpec::new(), "foot_l", [0.0; 3]);
        let foot_rest_r = point_on(&PoseSpec::new(), "foot_r", [0.0; 3]);
        let hand = |x: f64, up: f64| -> Vec3 { cv(on_panel(x, up, 0.05)) };
        let foot = |x: f64, up: f64| -> Vec3 {
            let toe = on_panel(x, up + 0.06, 0.03);
            cv([toe[0], toe[1], toe[2] + 0.12 * s])
        };
        let mut where_lh: Option<Vec3> = None;
        let mut where_rh: Option<Vec3> = None;
        let mut where_lf = foot_rest_l;
        let mut where_rf = foot_rest_r;
        let (mut lf_moved, mut rf_moved) = (false, false);
        let mut lh = Vec::new();
        let mut rh = Vec::new();
        let mut lf = vec![tk(0.0, foot_rest_l)];
        let mut rf = vec![tk(0.0, foot_rest_r)];
        let rest_p = [0.0, 0.947, 0.0];
        let mut pelvis = vec![tk(0.0, rest_p), tk(0.05, rest_p)];
        // The pelvis for the limbs' places: over the feet (bent legs) but up to the higher hand, out from the face.
        let hips =
            |lf_: Vec3, rf_: Vec3, lh_: Option<Vec3>, rh_: Option<Vec3>, mat: bool| -> Vec3 {
                let hands: Vec<Vec3> = [lh_, rh_].into_iter().flatten().collect();
                let foot_y = (lf_[1] + rf_[1]) / 2.0;
                let low_foot = lf_[1].min(rf_[1]);
                let top = hands.iter().fold(f64::NEG_INFINITY, |a, h| a.max(h[1]));
                // (Both feet still on the mat: standing, the knees soft.)
                let y = if mat {
                    0.92
                } else {
                    (foot_y + 0.55).max((low_foot + 0.84).min(top - 1.0))
                };
                // Out from the face (the object's depth at that height, in the clip's metres: forward is towards it).
                let y_obj = y * s + CRASH;
                let z = (to - face_z(y_obj)) / s - 0.26;
                let x = (lf_[0]
                    + rf_[0]
                    + hands.iter().fold(0.0, |n, h| n + h[0])
                        * (2.0 / 1.0f64.max(hands.len() as f64)))
                    / 4.0;
                [x, y, z.min(0.06)]
            };
        for m in &ROUTE {
            let [hx, hu] = snap(-m.x * s, up_mat + m.up * s);
            let at = if m.limb.hand() {
                hand(hx, hu)
            } else {
                foot(hx, hu)
            };
            let (keys, was) = match m.limb {
                Limb::Lh => (&mut lh, where_lh),
                Limb::Rh => (&mut rh, where_rh),
                Limb::Lf => (&mut lf, Some(where_lf)),
                Limb::Rf => (&mut rf, Some(where_rf)),
            };
            if m.limb.hand() && was.is_none() {
                keys.push(tk(m.t0, NAN3));
            } else {
                keys.push(tk(m.t0, was.unwrap()));
            }
            keys.push(tk(m.t1, at));
            match m.limb {
                Limb::Lh => where_lh = Some(at),
                Limb::Rh => where_rh = Some(at),
                Limb::Lf => {
                    where_lf = at;
                    lf_moved = true;
                }
                Limb::Rf => {
                    where_rf = at;
                    rf_moved = true;
                }
            }
            pelvis.push(tk(
                m.t1 + 0.01,
                hips(
                    where_lf,
                    where_rf,
                    where_lh,
                    where_rh,
                    !lf_moved && !rf_moved,
                ),
            ));
        }
        // At the top: a look down; the feet off the holds, hanging; the hands let go; the drop onto the mat.
        let top = hips(
            where_lf,
            where_rf,
            where_lh,
            where_rh,
            !lf_moved && !rf_moved,
        );
        pelvis.push(tk(DROP.off, top));
        let hang = [top[0], top[1] - 0.12, top[2] - 0.08];
        pelvis.push(tk(DROP.drop, hang));
        for (sx, keys, w, rest) in [
            (-1.0, &mut lf, where_lf, foot_rest_l),
            (1.0, &mut rf, where_rf, foot_rest_r),
        ] {
            keys.push(tk(DROP.off, w));
            keys.push(tk(DROP.drop, [sx * 0.12, hang[1] - 0.84, hang[2] - 0.05]));
            keys.push(tk(DROP.land, rest));
            keys.push(tk(1.0, rest));
        }
        for (keys, w) in [(&mut lh, where_lh), (&mut rh, where_rh)] {
            keys.push(tk(DROP.drop, w.unwrap()));
            keys.push(tk(DROP.drop + 0.02, NAN3));
        }
        pelvis.push(tk_in(DROP.land, [0.0, 0.62, -0.06]));
        pelvis.push(tk(DROP.land + 0.015, [0.0, 0.6, -0.07]));
        pelvis.push(tk(DROP.up, rest_p));
        pelvis.push(tk(1.0, rest_p));
        Climb {
            lh,
            rh,
            lf,
            rf,
            pelvis,
            rest_l: foot_rest_l,
            rest_r: foot_rest_r,
        }
    };
    move |p| {
        if made.borrow().is_none() {
            let m = make();
            *made.borrow_mut() = Some(m);
        }
        let made = made.borrow();
        let made = made.as_ref().unwrap();
        let pel = track(&made.pelvis, p);
        let climbing = p > 0.1 && p < DROP.land;
        let on_wall = smooth((p - 0.05) / 0.08) * (1.0 - smooth((p - DROP.drop) / 0.03));
        // Looking up to the hand that goes, down to the foot.
        let mv = ROUTE.iter().find(|m| p >= m.t0 - 0.01 && p <= m.t1 + 0.01);
        let look = match mv {
            Some(m) => {
                if m.limb.hand() {
                    -32.0
                } else {
                    30.0
                }
            }
            None => {
                if p > 0.6 && p < DROP.off {
                    34.0
                } else {
                    -10.0 * on_wall
                }
            }
        };
        let land = (std::f64::consts::PI
            * ((p - DROP.land) / (DROP.up - DROP.land)).min(1.0).max(0.0))
        .sin();
        let shake = (p * TAU * 24.0).sin()
            * (std::f64::consts::PI * ((p - 0.82) / 0.12).min(1.0).max(0.0))
                .sin()
                .max(0.0);
        let foot = |keys: &[TKey<Vec3>]| moved(keys, p, [0.0, 0.06, -0.08]);
        let b = body(Body {
            breath: p * 5.0,
            at: [pel[0], pel[1] - 0.947, pel[2]],
            hip: 10.0 * on_wall + 30.0 * land,
            bend: -6.0 * on_wall + 20.0 * land,
            head: [look - 10.0 * land, 0.0, 0.0],
            l: sub(foot(&made.lf), made.rest_l),
            r: sub(foot(&made.rf), made.rest_r),
            fl: [if climbing { -10.0 } else { 0.0 }, -8.0, 0.0],
            fr: [if climbing { -10.0 } else { 0.0 }, 8.0, 0.0],
            kl: if climbing {
                Some([-0.6, 0.0, 1.0])
            } else {
                None
            },
            kr: if climbing {
                Some([0.6, 0.0, 1.0])
            } else {
                None
            },
            ..BODY0
        });
        let arm = |side: char, keys: &[TKey<Vec3>]| -> Hand {
            let sx = if side == 'l' { -1.0 } else { 1.0 };
            let free = [
                pel[0] + sx * 0.24,
                pel[1] - 0.1 + 0.05 * shake,
                pel[2] + 0.06,
            ];
            // (A hand off the wall, NaN in its keys: by the side.)
            let k: Vec<TKey<Vec3>> = keys
                .iter()
                .map(|key| TKey {
                    t: key.t,
                    v: if key.v[0].is_nan() { free } else { key.v },
                    e: key.e,
                })
                .collect();
            let at = if k.is_empty() {
                free
            } else {
                moved(&k, p, [0.0, 0.04, -0.1])
            };
            hp(at, [0.9 * sx, -0.5, -0.2], 80.0, wrist(side, -20.0, 0.0))
        };
        arms(&b, Some(arm('l', &made.lh)), Some(arm('r', &made.rh)))
    }
}

// --- yoga ---------------------------------------------------------------------------------------

/// A yoga flow on the mat (`yogaMat`, used from its front end facing along it): mountain, the hands to the heart, an
/// upward salute, a forward fold, a half lift, the fold again, the hands walked out to a downward dog (the heels
/// pedalling), the right foot stepped up to a lunge and up into warrior I, back down to the dog, the knees down, a
/// child's pose, sitting up on the heels a while, then up through a squat.
const YOGA_S: f64 = 48.0;
/// Where the yogi stands (`STEP_IN`): the ankles 0.4 m out from the mat's middle, on its top.
pub struct YogaAt {
    pub to: f64,
    pub up: f64,
}
pub const YOGA_AT: YogaAt = YogaAt { to: 0.4, up: 0.012 };

#[derive(Clone, Copy)]
struct YogaPose {
    b: Body,
    hl: Vec3,
    hr: Vec3,
    /// Forearm roll (both hands, + palm down) and the hands' flex (+ to the palm).
    pron: f64,
    flex: f64,
}

const FLOOR: f64 = 0.03;

fn yoga_flow() -> Vec<(f64, YogaPose, f64)> {
    let mountain = YogaPose {
        b: BODY0,
        hl: [-0.21, 0.88, 0.05],
        hr: [0.21, 0.88, 0.05],
        pron: -10.0,
        flex: 5.0,
    };
    let heart = YogaPose {
        hl: [-0.03, 1.22, 0.2],
        hr: [0.03, 1.22, 0.2],
        pron: -5.0,
        flex: -70.0,
        b: Body {
            head: [6.0, 0.0, 0.0],
            ..mountain.b
        },
    };
    let salute = YogaPose {
        hl: [-0.11, 2.1, 0.06],
        hr: [0.11, 2.1, 0.06],
        pron: -10.0,
        flex: -10.0,
        b: Body {
            bend: -9.0,
            head: [-22.0, 0.0, 0.0],
            ..mountain.b
        },
    };
    let fold = YogaPose {
        b: Body {
            at: [0.0, -0.04, -0.13],
            hip: 78.0,
            bend: 42.0,
            head: [12.0, 0.0, 0.0],
            ..BODY0
        },
        hl: [-0.17, FLOOR, 0.3],
        hr: [0.17, FLOOR, 0.3],
        pron: 85.0,
        flex: -55.0,
    };
    let half = YogaPose {
        b: Body {
            at: [0.0, -0.03, -0.12],
            hip: 70.0,
            bend: 2.0,
            head: [-28.0, 0.0, 0.0],
            ..BODY0
        },
        hl: [-0.12, 0.47, 0.2],
        hr: [0.12, 0.47, 0.2],
        pron: 85.0,
        flex: -10.0,
    };
    let (tip, toes) = tiptoe(0.07);
    let dog = YogaPose {
        b: Body {
            at: [0.0, -0.08, 0.2],
            hip: 108.0,
            bend: -12.0,
            head: [8.0, 0.0, 0.0],
            l: tip,
            r: tip,
            fl: [toes, -4.0, 0.0],
            fr: [toes, 4.0, 0.0],
            ..BODY0
        },
        hl: [-0.2, FLOOR, 0.84],
        hr: [0.2, FLOOR, 0.84],
        pron: 85.0,
        flex: -60.0,
    };
    let front = [0.0, 0.0, 0.6];
    let lunge = YogaPose {
        b: Body {
            at: [0.0, -0.5, 0.3],
            hip: 62.0,
            bend: 18.0,
            head: [-16.0, 0.0, 0.0],
            r: front,
            fr: [0.0, 4.0, 0.0],
            kr: Some([0.0, 0.0, 1.0]),
            ..dog.b
        },
        hl: [-0.21, FLOOR, 0.74],
        hr: [0.21, FLOOR, 0.74],
        ..dog
    };
    // Warrior I: the hips square to the front of the mat, the back heel down and turned out, the arms up.
    let warrior = YogaPose {
        b: Body {
            at: [0.0, -0.21, 0.3],
            yaw: -6.0,
            hip: -4.0,
            bend: -8.0,
            head: [-14.0, 6.0, 0.0],
            l: [0.0; 3],
            fl: [0.0, -45.0, 0.0],
            kl: Some([-0.5, 0.0, 1.0]),
            r: front,
            fr: [0.0, 4.0, 0.0],
            kr: Some([0.0, 0.0, 1.0]),
            ..BODY0
        },
        hl: [-0.1, 1.86, 0.36],
        hr: [0.1, 1.86, 0.36],
        pron: -10.0,
        flex: -10.0,
    };
    // Kneeling: on the knees and the tops of the feet, sitting on the heels (`seated`), the hands on the thighs.
    let kneel = [0.0, -0.035, -0.02];
    let flat = [170.0, 0.0, 0.0];
    let table = YogaPose {
        b: Body {
            at: [0.0, -0.48, 0.32],
            hip: 85.0,
            bend: -6.0,
            head: [-6.0, 0.0, 0.0],
            l: kneel,
            r: kneel,
            fl: flat,
            fr: flat,
            kl: Some([0.0, -0.3, 1.0]),
            kr: Some([0.0, -0.3, 1.0]),
            ..BODY0
        },
        hl: [-0.2, FLOOR, 0.8],
        hr: [0.2, FLOOR, 0.8],
        pron: 85.0,
        flex: -60.0,
    };
    let child = YogaPose {
        b: Body {
            at: [0.0, -0.62, 0.0],
            hip: 112.0,
            bend: 30.0,
            head: [20.0, 0.0, 0.0],
            ..table.b
        },
        hl: [-0.16, FLOOR, 0.78],
        hr: [0.16, FLOOR, 0.78],
        ..table
    };
    let seated = YogaPose {
        b: Body {
            at: [0.0, -0.62, -0.02],
            hip: -2.0,
            bend: 2.0,
            head: [6.0, 0.0, 0.0],
            ..table.b
        },
        hl: [-0.13, 0.42, 0.3],
        hr: [0.13, 0.42, 0.3],
        pron: 85.0,
        flex: 10.0,
    };
    let tuck_pitch = 80.0;
    let tucked = YogaPose {
        b: Body {
            at: [0.0, -0.56, -0.02],
            l: [0.0, 0.07, -0.02],
            r: [0.0, 0.07, -0.02],
            fl: [tuck_pitch, -4.0, 0.0],
            fr: [tuck_pitch, 4.0, 0.0],
            ..seated.b
        },
        hl: [-0.15, 0.45, 0.35],
        hr: [0.15, 0.45, 0.35],
        ..seated
    };
    let squat = YogaPose {
        b: Body {
            at: [0.0, -0.52, -0.14],
            hip: 40.0,
            bend: 22.0,
            head: [-14.0, 0.0, 0.0],
            fl: [0.0, -18.0, 0.0],
            fr: [0.0, 18.0, 0.0],
            kl: Some([-0.4, 0.0, 1.0]),
            kr: Some([0.4, 0.0, 1.0]),
            ..BODY0
        },
        hl: [-0.14, 0.62, 0.42],
        hr: [0.14, 0.62, 0.42],
        pron: 30.0,
        flex: 0.0,
    };
    // The flow: (time, pose, go) a hold from each key to the next one's start, moved between them over `go` s.
    vec![
        (0.0, mountain, 0.0),
        (4.5, heart, 1.5),
        (8.0, salute, 1.5),
        (12.0, fold, 2.0),
        (15.5, half, 1.5),
        (18.5, fold, 1.5),
        (21.0, dog, 2.5),
        (27.5, lunge, 1.5),
        (29.5, warrior, 2.0),
        (35.5, lunge, 1.5),
        (37.0, dog, 1.5),
        (38.5, table, 1.5),
        (40.0, child, 1.5),
        (43.0, seated, 1.5),
        (44.5, tucked, 1.0),
        (46.0, squat, 1.5),
        (YOGA_S, mountain, 2.0),
    ]
}

/// The pose at time `t`: held, or moving from one to the next (numbers and places eased).
fn yoga_at(flow: &[(f64, YogaPose, f64)], t: f64) -> (YogaPose, f64, YogaPose, YogaPose) {
    for i in 1..flow.len() {
        let (t1, b, go) = (flow[i].0, flow[i].1, flow[i].2);
        if t > t1 {
            continue;
        }
        let a = flow[i - 1].1;
        let u = smooth(0f64.max((t - (t1 - go)) / go));
        let n = |x: f64, y: f64| x + (y - x) * u;
        let v = |x: Vec3, y: Vec3| lerp_v(x, y, u);
        let vk = |x: Option<Vec3>, y: Option<Vec3>, d: Vec3| {
            if x.is_some() || y.is_some() {
                Some(lerp_v(x.unwrap_or(d), y.unwrap_or(d), u))
            } else {
                None
            }
        };
        let (ab, bb) = (a.b, b.b);
        let pose = YogaPose {
            b: Body {
                at: v(ab.at, bb.at),
                hip: n(ab.hip, bb.hip),
                yaw: n(ab.yaw, bb.yaw),
                bend: n(ab.bend, bb.bend),
                twist: n(ab.twist, bb.twist),
                side: 0.0,
                head: v(ab.head, bb.head),
                breath: 0.0,
                l: v(ab.l, bb.l),
                r: v(ab.r, bb.r),
                fl: v(ab.fl, bb.fl),
                fr: v(ab.fr, bb.fr),
                kl: vk(ab.kl, bb.kl, [-0.12, 0.0, 1.0]),
                kr: vk(ab.kr, bb.kr, [0.12, 0.0, 1.0]),
            },
            hl: v(a.hl, b.hl),
            hr: v(a.hr, b.hr),
            pron: n(a.pron, b.pron),
            flex: n(a.flex, b.flex),
        };
        return (pose, u, a, b);
    }
    (flow[0].1, 0.0, flow[0].1, flow[0].1)
}

fn yoga_pose(flow: &[(f64, YogaPose, f64)], p: f64) -> PoseSpec {
    let t = p * YOGA_S;
    let (y, u, from, to) = yoga_at(flow, t);
    // (Lifted clear until it is all but there.)
    let lifting = if u > 0.0 && u < 1.0 {
        (std::f64::consts::PI * u).sin().sqrt()
    } else {
        0.0
    };
    // A foot that moves on along the mat steps (lifted); in the dog the heels pedal, in turn.
    let step = |a: Vec3, b: Vec3, yv: Vec3| -> Vec3 {
        if (b[0] - a[0]).hypot(b[2] - a[2]) > 0.2 {
            add_v(yv, [0.0, 0.1, 0.0], lifting)
        } else {
            yv
        }
    };
    let pedal = if t > 21.0 && t < 26.0 {
        (((t - 21.0) / 2.5) * TAU).sin()
    } else {
        0.0
    };
    let l = add_v(
        step(from.b.l, to.b.l, y.b.l),
        [0.0, -0.035 * pedal.max(0.0), 0.0],
        1.0,
    );
    let r = add_v(
        step(from.b.r, to.b.r, y.b.r),
        [0.0, -0.035 * (-pedal).max(0.0), 0.0],
        1.0,
    );
    let b = body(Body {
        breath: t / 5.0,
        l,
        r,
        ..y.b
    });
    // On the floor from place to place (walked out to the dog and back), the hands go in turn, lifted.
    let hand = |side: char| -> Vec3 {
        let (a, c, yv) = if side == 'l' {
            (from.hl, to.hl, y.hl)
        } else {
            (from.hr, to.hr, y.hr)
        };
        if a[1] != FLOOR || c[1] != FLOOR || (c[2] - a[2]).abs() < 0.2 {
            return yv;
        }
        let k = (2.0 * u - if side == 'l' { 0.0 } else { 1.0 })
            .max(0.0)
            .min(1.0);
        add_v(
            lerp_v(a, c, smooth(k)),
            [0.0, 0.05, 0.0],
            (std::f64::consts::PI * k).sin(),
        )
    };
    arms(
        &b,
        Some(hp(
            hand('l'),
            [-0.8, -0.5, -0.3],
            y.pron,
            wrist('l', y.flex, 0.0),
        )),
        Some(hp(
            hand('r'),
            [0.8, -0.5, -0.3],
            y.pron,
            wrist('r', y.flex, 0.0),
        )),
    )
}

pub fn game_clips() -> Vec<ClipDef> {
    let mut out = vec![
        cycle("dartThrow", ClipOptions::new(DART_S, true), dart_pose),
        cycle("pingPong", ClipOptions::new(PONG_S, true), pong_pose),
    ];
    let flow = Rc::new(yoga_flow());
    out.push(cycle(
        "yoga",
        ClipOptions::new(YOGA_S, true).open(),
        move |p| yoga_pose(&flow, p),
    ));
    for s in POOL.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(POOL_S, true),
            pool_pose(s.fit),
        ));
    }
    for s in FOOS.iter() {
        for lane in 0..FOOS_LANES.len() {
            out.push(cycle(
                &foos_clip(&s.clip, lane),
                ClipOptions::new(FOOS_S, true),
                foos_pose(s.fit, lane),
            ));
        }
    }
    for s in SMASH.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(SMASH_S, true),
            smash_pose(s.fit),
        ));
    }
    for s in BOULDER.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(BOULDER_S, true),
            boulder_pose(s.fit),
        ));
    }
    out
}
