//! Rides and climbs at things: a child's round on the slide, the upper bunk's ladder (up it and onto the mattress
//! getting into bed, down it getting up), and the rides sat astride with the hands on the grips: the rocking horse
//! and the spring rider, the seesaw, the merry-go-round and the swing (the legs pumping in time with it), bikes and
//! e-scooters ridden: a port of characters/clips/rides.ts (S-03).
//!
//! The things are at fixed heights, so the clips come in sizes, fitted as the climbing frame's but by the legs: each
//! size is for a body whose legs are `s` of the reference skeleton's, so a place on the object `m` metres from where
//! the clip's root is put is `m / s` of the clip's metres from it.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, cycle, mix, reference};
use super::idle::{StandOptions, TAU, breathe, hang_arms_default, stand};
use super::ik::{ArmOptions, LegOptions, add_v, arm_ik, foot_ik, lerp_v, sub, turned, wrist};
use super::lie::lie_pose;
use super::seated::{SEAT_MOVE, SeatOptions, seated_body};
use super::street::{Fit, REF_HEIGHT, Size, js_round, sizes};
use crate::char_vehicles::{Mount, mount};
use client_base::noise::smooth;
use std::cell::RefCell;
use std::rc::Rc;
use std::sync::LazyLock;

// --- tracks -------------------------------------------------------------------------------------

/// How a key is moved into: smoothly, `Lin` at an even pace (for a slide), `Lift` a foot or a hand lifted clear on
/// its way (`LIFT`).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum How {
    Smooth,
    Lin,
    Lift,
}

/// A key: at `t` (a share of the clip) the value `v`, eased into from the key before.
#[derive(Clone, Copy)]
struct K<T> {
    t: f64,
    v: T,
    how: How,
}

/// How far a foot or hand is lifted (the clip's metres) at the middle of a lifted move: up and back towards the body.
const LIFT: Vec3 = [0.0, 0.07, -0.03];

/// A value a track carries.
trait V: Copy {
    fn mix(a: Self, b: Self, e: f64) -> Self;
    /// `v` lifted by `lift` at the middle of the move from `a` to `b`, if it is a lifted one.
    fn lifted(v: Self, a: Self, b: Self, lift: Vec3, u: f64) -> Self;
}
impl V for f64 {
    fn mix(a: f64, b: f64, e: f64) -> f64 {
        a + (b - a) * e
    }
    fn lifted(v: f64, _: f64, _: f64, _: Vec3, _: f64) -> f64 {
        v
    }
}
impl V for Vec3 {
    fn mix(a: Vec3, b: Vec3, e: f64) -> Vec3 {
        lerp_v(a, b, e)
    }
    fn lifted(v: Vec3, a: Vec3, b: Vec3, lift: Vec3, u: f64) -> Vec3 {
        let moved =
            ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2) + (b[2] - a[2]).powi(2)).sqrt() > 1e-3;
        if moved {
            add_v(v, lift, (std::f64::consts::PI * u).sin())
        } else {
            v
        }
    }
}

fn value<T: V>(keys: &[K<T>], t: f64, lift: Vec3) -> T {
    if t <= keys[0].t {
        return keys[0].v;
    }
    for i in 1..keys.len() {
        let (t1, b, how) = (keys[i].t, keys[i].v, keys[i].how);
        if t > t1 {
            continue;
        }
        let (t0, a) = (keys[i - 1].t, keys[i - 1].v);
        let u = if t1 > t0 { (t - t0) / (t1 - t0) } else { 1.0 };
        let e = if how == How::Lin { u } else { smooth(u) };
        let v = T::mix(a, b, e);
        return if how == How::Lift {
            T::lifted(v, a, b, lift, u)
        } else {
            v
        };
    }
    keys[keys.len() - 1].v
}

fn val<T: V>(keys: &[K<T>], t: f64) -> T {
    value(keys, t, LIFT)
}

fn last<T: Copy>(keys: &[K<T>]) -> T {
    keys[keys.len() - 1].v
}

/// Keys `v` at `t`, held from the last key until `from` (a share; default: moving from the last key on).
fn to<T: Copy>(keys: &mut Vec<K<T>>, t: f64, v: T, how: How, from: Option<f64>) {
    if let Some(from) = from
        && !keys.is_empty()
        && from > keys[keys.len() - 1].t
    {
        let l = last(keys);
        keys.push(K {
            t: from,
            v: l,
            how: How::Smooth,
        });
    }
    keys.push(K { t, v, how });
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    L,
    R,
}
impl Side {
    fn i(self) -> usize {
        match self {
            Side::L => 0,
            Side::R => 1,
        }
    }
    fn sx(self) -> f64 {
        match self {
            Side::L => -1.0,
            Side::R => 1.0,
        }
    }
    fn ch(self) -> char {
        match self {
            Side::L => 'l',
            Side::R => 'r',
        }
    }
    fn other(self) -> Side {
        match self {
            Side::L => Side::R,
            Side::R => Side::L,
        }
    }
}
const SIDES: [Side; 2] = [Side::L, Side::R];

/// Options of `Round::step`.
#[derive(Default, Clone, Copy)]
struct StepO {
    pitch: Option<f64>,
    knee: Option<f64>,
    yaw: Option<f64>,
    from: Option<f64>,
    /// None: lifted on its way; `Some(How::Smooth)`: set (smooth, not lifted).
    how: Option<How>,
}
/// Options of `Round::grab`.
#[derive(Default, Clone, Copy)]
struct GrabO {
    from: Option<f64>,
    elbow: Option<f64>,
    how: Option<How>,
}
/// Options of `Round::body`.
#[derive(Default, Clone, Copy)]
struct BodyO {
    at: Option<Vec3>,
    yaw: Option<f64>,
    hip: Option<f64>,
    bend: Option<f64>,
    nod: Option<f64>,
}

/// A round of keys (the clip's metres, absolute: the pelvis joint, the ankles, the palms): the body's place, turn
/// (`yaw`, deg, + to the right), the pelvis pitched forward `hip` and the back bent `bend` (deg), the head's nod (+
/// down); each foot's place and pitch (+ toes down) and where its knee points (`knee`: 0 forward, 1 up, -1 down);
/// each hand's palm and how much it holds there (`hold`: 0 hanging by the side, 1 at its place) and where its elbow
/// points (`elbow`: 0 down and out, 1 back).
#[derive(Default, Clone)]
struct Round {
    pel: Vec<K<Vec3>>,
    yaw: Vec<K<f64>>,
    hip: Vec<K<f64>>,
    bend: Vec<K<f64>>,
    nod: Vec<K<f64>>,
    foot: [Vec<K<Vec3>>; 2],
    pitch: [Vec<K<f64>>; 2],
    /// Each foot's own turn (deg): planted, it keeps the turn it landed with while the body turns over it.
    turn: [Vec<K<f64>>; 2],
    knee: [Vec<K<f64>>; 2],
    hand: [Vec<K<Vec3>>; 2],
    hold: [Vec<K<f64>>; 2],
    elbow: [Vec<K<f64>>; 2],
}

fn done_track<T: Copy>(keys: &mut Vec<K<T>>) {
    keys.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    if keys[keys.len() - 1].t < 1.0 {
        let l = last(keys);
        keys.push(K {
            t: 1.0,
            v: l,
            how: How::Smooth,
        });
    }
}

fn reverse_track<T: V>(
    keys: &[K<T>],
    out: &mut Vec<K<T>>,
    a: f64,
    b: f64,
    at: &dyn Fn(f64) -> f64,
) {
    let zero = [0.0; 3];
    let mut all: Vec<K<T>> = vec![K {
        t: a,
        v: value(keys, a, zero),
        how: How::Smooth,
    }];
    all.extend(keys.iter().filter(|k| k.t > a && k.t < b).copied());
    all.push(K {
        t: b,
        v: value(keys, b, zero),
        how: How::Smooth,
    });
    // (A move's way, kept on the key it ends at: backwards it ends at the key it started from.)
    for k in (0..all.len()).rev() {
        let how = if k + 1 < all.len() {
            all[k + 1].how
        } else {
            How::Smooth
        };
        out.push(K {
            t: at(all[k].t),
            v: all[k].v,
            how,
        });
    }
}

impl Round {
    /// The body at `t`: where and how (unset: as it was).
    fn body(&mut self, t: f64, o: BodyO, how: How) {
        let at = o.at.unwrap_or_else(|| last(&self.pel));
        to(&mut self.pel, t, at, how, None);
        let v = o.yaw.unwrap_or_else(|| last(&self.yaw));
        to(&mut self.yaw, t, v, how, None);
        let v = o.hip.unwrap_or_else(|| last(&self.hip));
        to(&mut self.hip, t, v, how, None);
        let v = o.bend.unwrap_or_else(|| last(&self.bend));
        to(&mut self.bend, t, v, how, None);
        let v = o.nod.unwrap_or_else(|| last(&self.nod));
        to(&mut self.nod, t, v, how, None);
    }
    fn body0(&mut self, t: f64, o: BodyO) {
        self.body(t, o, How::Smooth);
    }
    /// Foot `side` at `at` by `t` (lifted on its way unless `how` says), its toes pitched `pitch`, from `from`
    /// (default the last key).
    fn step(&mut self, side: Side, t: f64, at: Vec3, o: StepO) {
        let i = side.i();
        let how = o.how.unwrap_or(How::Lift);
        to(&mut self.foot[i], t, at, how, o.from);
        let y = o.yaw.unwrap_or_else(|| last(&self.yaw));
        to(&mut self.turn[i], t, y, How::Smooth, o.from);
        let pitch = o.pitch.unwrap_or_else(|| last(&self.pitch[i]));
        to(
            &mut self.pitch[i],
            t,
            pitch,
            if how == How::Lin {
                How::Lin
            } else {
                How::Smooth
            },
            o.from,
        );
        let knee = o.knee.unwrap_or_else(|| last(&self.knee[i]));
        to(&mut self.knee[i], t, knee, How::Smooth, o.from);
    }
    /// A foot set (not lifted on its way: `how: 'set'`).
    fn set_step(&mut self, side: Side, t: f64, at: Vec3, o: StepO) {
        self.step(
            side,
            t,
            at,
            StepO {
                how: Some(How::Smooth),
                ..o
            },
        );
    }
    /// Hand `side` onto `at` by `t` (lifted on its way), holding (`hold` 1) or let go to hang (0).
    fn grab(&mut self, side: Side, t: f64, at: Option<Vec3>, o: GrabO) {
        let i = side.i();
        let how = o.how.unwrap_or(How::Lift);
        // (Taking hold from hanging: the arm swings up to the place itself, `posed` blending in the reach.)
        let hanging = self.hand[i].is_empty() || last(&self.hold[i]) < 0.5;
        if let Some(a) = at
            && hanging
            && !self.hand[i].is_empty()
        {
            let f = o.from.unwrap_or(self.hand[i][self.hand[i].len() - 1].t);
            to(&mut self.hand[i], f, a, How::Smooth, None);
        }
        let target = at.unwrap_or_else(|| {
            if self.hand[i].is_empty() {
                [0.0; 3]
            } else {
                last(&self.hand[i])
            }
        });
        to(
            &mut self.hand[i],
            t,
            target,
            if hanging { How::Smooth } else { how },
            if hanging { None } else { o.from },
        );
        to(
            &mut self.hold[i],
            t,
            if at.is_some() { 1.0 } else { 0.0 },
            How::Smooth,
            o.from,
        );
        let e = o.elbow.unwrap_or_else(|| last(&self.elbow[i]));
        to(&mut self.elbow[i], t, e, How::Smooth, o.from);
    }
    fn set_grab(&mut self, side: Side, t: f64, at: Option<Vec3>, o: GrabO) {
        self.grab(
            side,
            t,
            at,
            GrabO {
                how: Some(How::Smooth),
                ..o
            },
        );
    }
    /// Both hands.
    fn grab_both(&mut self, t: f64, l: Option<Vec3>, r: Option<Vec3>, o: GrabO) {
        self.grab(Side::L, t, l, o);
        self.grab(Side::R, t, r, o);
    }
    /// Every track sorted (keys pushed out of order by `from`) and ended at `t = 1` with its value there.
    fn done(mut self) -> Round {
        done_track(&mut self.pel);
        done_track(&mut self.yaw);
        done_track(&mut self.hip);
        done_track(&mut self.bend);
        done_track(&mut self.nod);
        for i in 0..2 {
            done_track(&mut self.foot[i]);
            done_track(&mut self.pitch[i]);
            done_track(&mut self.turn[i]);
            done_track(&mut self.knee[i]);
            done_track(&mut self.hand[i]);
            done_track(&mut self.hold[i]);
            done_track(&mut self.elbow[i]);
        }
        self
    }
    /// This round's part from `a` to `b` played backwards from `c0` to `c1` (climbing back down what it climbed up,
    /// backing out the way it crawled in), as a new round to go on from. Each move keeps its own way of moving.
    fn reversed(&self, a: f64, b: f64, c0: f64, c1: f64) -> Round {
        let mut out = Round::default();
        let at = move |t: f64| c0 + ((b - t) * (c1 - c0)) / (b - a);
        reverse_track(&self.pel, &mut out.pel, a, b, &at);
        reverse_track(&self.yaw, &mut out.yaw, a, b, &at);
        reverse_track(&self.hip, &mut out.hip, a, b, &at);
        reverse_track(&self.bend, &mut out.bend, a, b, &at);
        reverse_track(&self.nod, &mut out.nod, a, b, &at);
        for i in 0..2 {
            reverse_track(&self.foot[i], &mut out.foot[i], a, b, &at);
            reverse_track(&self.pitch[i], &mut out.pitch[i], a, b, &at);
            reverse_track(&self.turn[i], &mut out.turn[i], a, b, &at);
            reverse_track(&self.knee[i], &mut out.knee[i], a, b, &at);
            reverse_track(&self.hand[i], &mut out.hand[i], a, b, &at);
            reverse_track(&self.hold[i], &mut out.hold[i], a, b, &at);
            reverse_track(&self.elbow[i], &mut out.elbow[i], a, b, &at);
        }
        out
    }
}

/// Sizes named by their heights (m, the tallest first: the clip's name in cm), each for residents from half way to
/// the next one down, fitted by `fit` (as `street::sizes`, but by height and with the legs' share given).
fn by_height<F>(name: &str, heights: &[f64], fit: impl Fn(f64, usize) -> F) -> Vec<Size<F>> {
    heights
        .iter()
        .enumerate()
        .map(|(i, &h)| Size {
            clip: format!("{name}{}", js_round(h * 100.0) as i64),
            min: if i < heights.len() - 1 {
                (h + heights[i + 1]) / 2.0
            } else {
                0.0
            },
            fit: fit(h, i),
        })
        .collect()
}

/// The reference skeleton's rest places (the clip's metres), found while baking.
fn rest() -> (Vec3, [Vec3; 2]) {
    let r = reference();
    (r.joint("pelvis"), [r.joint("foot_l"), r.joint("foot_r")])
}

/// Turning over a planted foot, it pivots on its ball (`ball` m ahead of the ankle): the heel lifts `rate` m per
/// radian the body has turned from the foot, `most` m at most.
struct Pivot {
    ball: f64,
    rate: f64,
    most: f64,
}
const PIVOT: Pivot = Pivot {
    ball: 0.17,
    rate: 0.25,
    most: 0.05,
};

/// The pose of a round at `p`, breathing at `breath` (phase of a breath).
fn posed(r: &Round, p: f64, breath: f64) -> PoseSpec {
    let at = val(&r.pel, p);
    let yaw = val(&r.yaw, p);
    let hip = val(&r.hip, p);
    let bend = val(&r.bend, p);
    let nod = val(&r.nod, p);
    let b = breathe(breath, 0.6);
    let (pelvis, ankle) = rest();
    let bx = |k: &str| b.get(k).map_or(0.0, |v| v[0]);
    let spec = PoseSpec::new()
        .with_move(sub(at, pelvis))
        .with("pelvis", [hip, yaw, 0.0])
        .with("spine_01", [bend * 0.35, 0.0, 0.0])
        .with("spine_02", [bend * 0.35 + bx("spine_02"), 0.0, 0.0])
        .with("spine_03", [bend * 0.3 + bx("spine_03"), 0.0, 0.0])
        .with_opt("clavicle_l", b.get("clavicle"))
        .with(
            "clavicle_r",
            [0.0, 0.0, -b.get("clavicle").map_or(0.0, |v| v[2])],
        )
        .with("neck_01", [nod * 0.4, 0.0, 0.0])
        .with("Head", [nod * 0.6, 0.0, 0.0]);
    let mut out = spec.clone();
    for side in SIDES {
        let (sx, i) = (side.sx(), side.i());
        let k = val(&r.knee[i], p);
        // Forward and a touch out, up (sat with the legs out), or down (kneeling), turned with the body.
        let pole = if k >= 0.0 {
            lerp_v([0.12 * sx, 0.0, 1.0], [0.15 * sx, 1.0, 0.25], k)
        } else {
            lerp_v([0.12 * sx, 0.0, 1.0], [0.1 * sx, -1.0, 0.35], -k)
        };
        // The body turning over a planted foot: up on its ball (`PIVOT`), the heel lifting with the turn.
        let fy = val(&r.turn[i], p);
        let lift = PIVOT
            .most
            .min(PIVOT.rate * (((yaw - fy) * std::f64::consts::PI) / 180.0).abs());
        let a = (lift / PIVOT.ball).asin();
        let heel = turned([0.0, lift, -PIVOT.ball * (1.0 - a.cos())], fy);
        let ft = add_v(val(&r.foot[i], p), heel, 1.0);
        out.assign(foot_ik(
            side.ch(),
            sub(ft, ankle[i]),
            &spec,
            LegOptions {
                foot: Some([
                    val(&r.pitch[i], p) + (a * 180.0) / std::f64::consts::PI,
                    fy + 4.0 * sx,
                    0.0,
                ]),
                pole: Some(turned(pole, yaw)),
                wide: None,
            },
        ));
    }
    // The hands: hanging by the sides, blended into holding (arm IK) as they take hold.
    let hung = hang_arms_default();
    for side in SIDES {
        let (sx, i, ch) = (side.sx(), side.i(), side.ch());
        let w = val(&r.hold[i], p);
        let e = val(&r.elbow[i], p);
        let mut free = PoseSpec::new();
        for bone in ["upperarm", "lowerarm", "hand"] {
            let key = format!("{bone}_{ch}");
            free = free.with_opt(key.clone(), hung.get(&key));
        }
        if w <= 0.001 {
            out.assign(free);
            continue;
        }
        let pole = turned(
            lerp_v([0.6 * sx, -0.7, -0.3], [0.35 * sx, 0.1, -1.0], e),
            yaw,
        );
        let held = arm_ik(
            ch,
            val(&r.hand[i], p),
            &spec,
            ArmOptions::new()
                .palm()
                .pole(pole)
                .pronate(60.0 + 20.0 * e)
                .hand(wrist(ch, -15.0, 0.0)),
        );
        if w >= 0.999 {
            out.assign(held);
        } else {
            for (bone, hv) in &held.bones {
                let fv = free.bones[bone];
                out.bones.insert(bone.clone(), lerp_v(fv, *hv, w));
            }
        }
    }
    out
}

/// Options of `walk`.
#[derive(Default, Clone, Copy)]
struct WalkO {
    first: Option<Side>,
    face: Option<f64>,
    stride: Option<f64>,
}

/// Walking `r` along `path` (the clip's metres, on the ground) from `t0` to `t1`: steps of about `stride` m, the
/// feet either side of the way, the body between them facing along it, then turning on the spot to `face` (deg) if
/// given. Starts with the foot `first`.
fn walk(r: &mut Round, path: &[Vec3], t0: f64, t1: f64, o: WalkO) {
    let (pelvis, ankle) = rest();
    let ankle_y = ankle[0][1];
    let hip_y = pelvis[1] - 0.015;
    let stride = o.stride.unwrap_or(0.55);
    struct Seg {
        a: Vec3,
        b: Vec3,
        len: f64,
    }
    let segs: Vec<Seg> = path
        .windows(2)
        .map(|w| Seg {
            a: w[0],
            b: w[1],
            len: (w[1][0] - w[0][0]).hypot(w[1][2] - w[0][2]),
        })
        .collect();
    let total: f64 = segs.iter().fold(0.0, |n, s| n + s.len);
    // The direction of travel at a distance along the way (deg, unwrapped near the body's turn now).
    let mut yaw_now = last(&r.yaw);
    let near = |y: f64, yaw_now: f64| y + 360.0 * js_round((yaw_now - y) / 360.0);
    let where_ = |d: f64, yaw_now: f64| -> (Vec3, f64) {
        let mut left = d;
        for (i, s) in segs.iter().enumerate() {
            if left <= s.len + 1e-6 || i == segs.len() - 1 {
                let u = if s.len > 0.0 {
                    1.0f64.min(left / s.len)
                } else {
                    1.0
                };
                return (
                    lerp_v(s.a, s.b, u),
                    near(
                        ((s.b[0] - s.a[0]).atan2(s.b[2] - s.a[2]) * 180.0) / std::f64::consts::PI,
                        yaw_now,
                    ),
                );
            }
            left -= s.len;
        }
        (path[path.len() - 1], yaw_now)
    };
    let turns = match o.face {
        None => 0.0,
        Some(f) => ((near(f, yaw_now) - where_(total, yaw_now).1).abs() / 60.0).ceil(),
    };
    let n = 2.0f64.max((total / stride).ceil());
    let steps = n + 1.0 + 2.0 * turns;
    let dt = (t1 - t0) / steps;
    let mut side = o.first.unwrap_or(Side::R);
    // (A foot at its rest place beside the body's: standing still at the end, the feet are where they rest.)
    let place = |at: Vec3, yaw: f64, s: Side| -> Vec3 {
        let a = ankle[s.i()];
        let off = turned([a[0], 0.0, a[2]], yaw);
        [at[0] + off[0], ankle_y, at[2] + off[2]]
    };
    let put =
        |r: &mut Round, k: f64, at: Vec3, yaw: f64, s: Side, body: Vec3, yaw_now: &mut f64| {
            let t = t0 + dt * k;
            r.step(
                s,
                t,
                place(at, yaw, s),
                StepO {
                    from: Some(t - dt * 0.8),
                    pitch: Some(0.0),
                    knee: Some(0.0),
                    yaw: Some(yaw),
                    how: None,
                },
            );
            r.body0(
                t,
                BodyO {
                    at: Some([body[0], hip_y, body[2]]),
                    yaw: Some(yaw),
                    hip: Some(0.0),
                    bend: Some(3.0),
                    nod: Some(4.0),
                },
            );
            *yaw_now = yaw;
        };
    r.body0(t0, BodyO::default());
    let n_i = n as i32;
    for k in 1..=n_i {
        let w = where_((total * f64::from(k)) / n, yaw_now);
        let mid = where_((total * (f64::from(k) - 0.5)) / n, yaw_now);
        put(
            r,
            f64::from(k),
            w.0,
            w.1,
            side,
            if k == n_i { w.0 } else { mid.0 },
            &mut yaw_now,
        );
        side = side.other();
    }
    // The other foot alongside, then turning on the spot a step each.
    let end = where_(total, yaw_now);
    put(r, n + 1.0, end.0, end.1, side, end.0, &mut yaw_now);
    side = side.other();
    let target = match o.face {
        None => end.1,
        Some(f) => near(f, yaw_now),
    };
    for k in 1..=(2.0 * turns) as i32 {
        let yaw = end.1 + ((target - end.1) * (f64::from(k) / 2.0).ceil()) / turns;
        put(
            r,
            n + 1.0 + f64::from(k),
            end.0,
            yaw,
            side,
            end.0,
            &mut yaw_now,
        );
        side = side.other();
    }
}

// --- the slide ----------------------------------------------------------------------------------

/// The slide: a ladder up the back of its tower, its rails from the ground 0.94 m behind the middle to the deck's
/// back edge (1.42 m up, 0.7 m behind) 0.5 m apart, five rungs 0.237 m apart; the deck's top 1.43 m up, 0.72 m to
/// 0.28 m behind the middle, open at its back between the ladder's handrails, the roof's eaves 2.46 m up; an arch
/// over the chute's mouth; the chute from the deck's front (1.43 m up, 0.29 m behind) down a smoothstep to its
/// run-out, 0.28 m up and level at 0.95 m in front, its floor 2.5 cm thick.
struct Ladder {
    rail: f64,
    foot: f64,
    top: [f64; 2],
    rung: f64,
}
const SLIDE_LADDER: Ladder = Ladder {
    rail: 0.25,
    foot: -0.94,
    top: [1.42, -0.7],
    rung: 0.2367,
};
const SLIDE_DECK: f64 = 1.43;
struct Hoop {
    y: f64,
    z: f64,
    r: f64,
    rise: f64,
}
const SLIDE_HOOP: Hoop = Hoop {
    y: 1.43,
    z: -0.27,
    r: 0.27,
    rise: 0.55,
};
struct Chute {
    top: [f64; 2],
    end: [f64; 2],
    floor: f64,
}
const CHUTE: Chute = Chute {
    top: [1.43, -0.29],
    end: [0.28, 0.95],
    floor: 0.025,
};
/// The chute's floor (m up) at a depth `z` (m in front of the middle).
fn chute_y(z: f64) -> f64 {
    let t = ((z - CHUTE.top[1]) / (CHUTE.end[1] - CHUTE.top[1]))
        .max(0.0)
        .min(1.0);
    CHUTE.top[0] + (CHUTE.end[0] - CHUTE.top[0]) * t * t * (3.0 - 2.0 * t) + CHUTE.floor
}
/// The chute's slope (deg down from level) at a depth `z`.
fn chute_slope(z: f64) -> f64 {
    ((chute_y(z - 0.01) - chute_y(z + 0.01)) / 0.02).atan() * 180.0 / std::f64::consts::PI
}
/// Heights (m) the slide's round comes in for: children's (a teen and up isn't let on it).
const SLIDE_HEIGHTS: [f64; 3] = [1.25, 1.12, 0.99];
/// A child's legs for their height (`pelvisScale` / height, rig.json).
const CHILD_LEGS: f64 = 0.509;
/// The round in a size per height: the climber stands `to` m in front of the slide's middle, at the run-out's foot.
pub static SLIDE: LazyLock<Vec<Size<Fit>>> = LazyLock::new(|| {
    by_height("slide", &SLIDE_HEIGHTS, |h, _| {
        Fit::new(CHILD_LEGS * h, 1.25)
    })
});
/// A round's length (s).
const SLIDE_S: f64 = 14.0;

/// A round on the slide, from standing at the run-out's foot facing it: round its right side to the ladder (the walk
/// on the left of the way, clear of the chute), hands onto the rails and up the five rungs, hand and foot in turn;
/// the hands up the handrails, a step up off the top rung onto the deck and the other foot after it, stood up under
/// the roof; the hands onto the arch's sides, sat down at the top, the legs into the chute, a look down; a pull on
/// the arch and a push, the hands let go onto the chute's sides, down it sat up, the back leant back a little (25
/// deg down the steep middle), the legs out ahead along it; upright on the run-out, the feet down, up off it, and a
/// turn round back to where the round began.
fn slide_round(fit: Fit) -> Round {
    let (s, to_) = (fit.s, fit.to);
    // The slide's metres (to its right of the middle, up, in front of it) in the clip's (from the start, facing it).
    let c = move |x: f64, y: f64, z: f64| -> Vec3 { [-x / s, y / s, (to_ - z) / s] };
    let mut r = Round::default();
    let (pelvis, ankle) = rest();
    let hip_y = pelvis[1];
    let a_y = ankle[0][1];
    // (A child's pelvis joint over what it sits on, for the legs' length: rig.json `seatDrop`.)
    let sd = 0.174;
    // Standing at the start, facing the slide.
    r.body0(
        0.0,
        BodyO {
            at: Some(pelvis),
            yaw: Some(0.0),
            hip: Some(0.0),
            bend: Some(0.0),
            nod: Some(0.0),
        },
    );
    for side in SIDES {
        r.set_step(
            side,
            0.0,
            ankle[side.i()],
            StepO {
                pitch: Some(0.0),
                knee: Some(0.0),
                ..Default::default()
            },
        );
        r.set_grab(
            side,
            0.0,
            None,
            GrabO {
                elbow: Some(0.0),
                ..Default::default()
            },
        );
    }
    r.body0(0.03, BodyO::default());
    // 1. Round its right side (the clip's left) to behind the ladder, and turn to face it.
    let z_foot = SLIDE_LADDER.foot - 0.05 - 0.14 * s;
    walk(
        &mut r,
        &[
            c(0.0, 0.0, to_),
            c(0.62, 0.0, 0.95),
            c(0.62, 0.0, -1.02),
            c(0.0, 0.0, z_foot),
        ],
        0.03,
        0.25,
        WalkO {
            first: Some(Side::L),
            face: Some(180.0),
            stride: None,
        },
    );
    let yaw = 180.0;
    // On the ladder (the slide's metres): a rung's middle, the rails at a height.
    let rung = |i: f64| -> [f64; 2] {
        [
            SLIDE_LADDER.rung * i + 0.015,
            SLIDE_LADDER.foot + (0.24 * i) / 6.0,
        ]
    };
    let rail_z = |y: f64| {
        if y <= SLIDE_LADDER.top[0] {
            SLIDE_LADDER.foot + (0.24 * y) / SLIDE_LADDER.top[0]
        } else {
            SLIDE_LADDER.top[1] + (0.01 * (y - SLIDE_LADDER.top[0])) / 0.3
        }
    };
    let foot = |side: Side, i: f64| -> Vec3 {
        let [y, z] = rung(i);
        c(side.sx() * 0.1 * s, y + a_y * s, z - 0.12 * s)
    };
    let palm = |side: Side, y: f64| -> Vec3 {
        c(side.sx() * (SLIDE_LADDER.rail - 0.03), y, rail_z(y) - 0.035)
    };
    // The hips over the higher foot (on rung height `y`), back from the ladder's line, the knee bent.
    let climb_hips = |y: f64| -> Vec3 { c(0.0, y + 0.72 * s, rail_z(y + 0.72 * s) - 0.25 * s) };
    // 2. Hands onto the rails at the chest, then hand and foot in turn up the rungs.
    let c0 = 0.27;
    let c1 = 0.47;
    let reach_y = |y: f64| y + 1.05 * s;
    r.grab(
        Side::R,
        c0 + 0.01,
        Some(palm(Side::R, reach_y(0.0) - 0.05 * s)),
        GrabO {
            from: Some(c0 - 0.02),
            elbow: Some(0.0),
            how: None,
        },
    );
    r.grab(
        Side::L,
        c0 + 0.02,
        Some(palm(Side::L, reach_y(0.0))),
        GrabO {
            from: Some(c0 - 0.01),
            elbow: Some(0.0),
            how: None,
        },
    );
    let pel_z = last(&r.pel)[2];
    r.body0(
        c0 + 0.02,
        BodyO {
            at: Some([0.0, hip_y - 0.03, pel_z + 0.04]),
            hip: Some(6.0),
            nod: Some(-10.0),
            ..Default::default()
        },
    );
    let moves = 5;
    let dm = (c1 - c0 - 0.02) / f64::from(moves);
    for i in 1..=moves {
        let t = c0 + 0.02 + dm * f64::from(i);
        let side = if i % 2 == 1 { Side::R } else { Side::L };
        let other = side.other();
        r.step(
            side,
            t - dm * 0.35,
            foot(side, f64::from(i)),
            StepO {
                from: Some(t - dm),
                pitch: Some(-8.0),
                ..Default::default()
            },
        );
        r.body0(
            t - dm * 0.1,
            BodyO {
                at: Some(climb_hips(rung(f64::from(i))[0])),
                yaw: Some(yaw),
                hip: Some(12.0),
                nod: Some(-18.0),
                ..Default::default()
            },
        );
        // The hand on the other side up a rung's height on the rail as the weight comes onto the foot.
        r.grab(
            other,
            t,
            Some(palm(
                other,
                1.7f64.min(reach_y(rung(f64::from(i))[0]) + 0.05 * s),
            )),
            GrabO {
                from: Some(t - dm * 0.3),
                ..Default::default()
            },
        );
        r.grab(
            side,
            t + dm * 0.4,
            Some(palm(
                side,
                1.68f64.min(reach_y(rung(f64::from(i))[0]) + 0.15 * s),
            )),
            GrabO {
                from: Some(t + dm * 0.05),
                ..Default::default()
            },
        );
    }
    // 3. Over the top: the hands up the handrails, a step up off the top rung onto the deck and the other foot after
    // it, stood up on the deck under the roof (its eaves 1.03 m over the deck: the head bowed a little), the hands
    // let go of the handrails.
    let o0 = c1;
    let o1 = 0.55;
    let ok = |k: f64| o0 + (o1 - o0) * k;
    let deck_foot =
        |side: Side, z: f64| -> Vec3 { c(side.sx() * 0.096 * s, SLIDE_DECK + a_y * s, z) };
    let z_stand = -0.6;
    r.grab(
        Side::R,
        ok(0.15),
        Some(palm(Side::R, SLIDE_DECK + 0.5 * s)),
        GrabO {
            from: Some(ok(0.02)),
            ..Default::default()
        },
    );
    r.grab(
        Side::L,
        ok(0.25),
        Some(palm(Side::L, SLIDE_DECK + 0.45 * s)),
        GrabO {
            from: Some(ok(0.1)),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        ok(0.42),
        deck_foot(Side::R, -0.66),
        StepO {
            from: Some(ok(0.2)),
            pitch: Some(0.0),
            knee: Some(0.0),
            ..Default::default()
        },
    );
    r.body0(
        ok(0.5),
        BodyO {
            at: Some(c(0.0, SLIDE_DECK + 0.84 * hip_y * s, -0.7)),
            hip: Some(14.0),
            bend: Some(6.0),
            nod: Some(-10.0),
            ..Default::default()
        },
    );
    r.step(
        Side::L,
        ok(0.68),
        deck_foot(Side::L, z_stand),
        StepO {
            from: Some(ok(0.48)),
            pitch: Some(0.0),
            knee: Some(0.0),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        ok(0.82),
        deck_foot(Side::R, z_stand),
        StepO {
            from: Some(ok(0.66)),
            pitch: Some(0.0),
            knee: Some(0.0),
            ..Default::default()
        },
    );
    r.body0(
        ok(0.85),
        BodyO {
            at: Some(c(0.0, SLIDE_DECK + 0.95 * hip_y * s, z_stand)),
            hip: Some(4.0),
            bend: Some(4.0),
            nod: Some(12.0),
            ..Default::default()
        },
    );
    r.grab_both(
        ok(1.0),
        None,
        None,
        GrabO {
            from: Some(ok(0.82)),
            elbow: Some(0.0),
            how: None,
        },
    );
    // 4. Sat at the top: the hands onto the arch's sides, down onto the bottom at the deck's front, the legs out into
    // the chute (under the arch), a look down the slide.
    let t0 = o1;
    let t1 = 0.61;
    let tk = |k: f64| t0 + (t1 - t0) * k;
    let z_sit = -0.5;
    let sit_at = c(0.0, SLIDE_DECK + sd * s, z_sit);
    let leg_out =
        |side: Side, z: f64| -> Vec3 { c(side.sx() * 0.09 * s, chute_y(z) + 0.07 * s, z) };
    let hoop = |side: Side, a: f64| -> Vec3 {
        let ar = (a * std::f64::consts::PI) / 180.0;
        c(
            side.sx() * SLIDE_HOOP.r * ar.cos(),
            SLIDE_HOOP.y + SLIDE_HOOP.rise * ar.sin(),
            SLIDE_HOOP.z - 0.03,
        )
    };
    r.grab(
        Side::L,
        tk(0.25),
        Some(hoop(Side::L, 55.0)),
        GrabO {
            from: Some(tk(0.02)),
            elbow: Some(0.0),
            how: None,
        },
    );
    r.grab(
        Side::R,
        tk(0.3),
        Some(hoop(Side::R, 55.0)),
        GrabO {
            from: Some(tk(0.07)),
            elbow: Some(0.0),
            how: None,
        },
    );
    r.body0(
        tk(0.45),
        BodyO {
            at: Some(c(0.0, SLIDE_DECK + 0.5 * hip_y * s, z_sit - 0.04)),
            hip: Some(35.0),
            bend: Some(10.0),
            nod: Some(5.0),
            ..Default::default()
        },
    );
    r.step(
        Side::L,
        tk(0.6),
        leg_out(Side::L, z_sit + 0.72 * s),
        StepO {
            from: Some(tk(0.3)),
            pitch: Some(-20.0),
            knee: Some(1.0),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        tk(0.7),
        leg_out(Side::R, z_sit + 0.72 * s),
        StepO {
            from: Some(tk(0.4)),
            pitch: Some(-20.0),
            knee: Some(1.0),
            ..Default::default()
        },
    );
    r.body0(
        tk(0.75),
        BodyO {
            at: Some(sit_at),
            hip: Some(10.0),
            bend: Some(6.0),
            nod: Some(10.0),
            ..Default::default()
        },
    );
    r.grab(
        Side::L,
        tk(0.85),
        Some(hoop(Side::L, 35.0)),
        GrabO {
            from: Some(tk(0.6)),
            ..Default::default()
        },
    );
    r.grab(
        Side::R,
        tk(0.9),
        Some(hoop(Side::R, 35.0)),
        GrabO {
            from: Some(tk(0.65)),
            ..Default::default()
        },
    );
    r.body0(
        t1,
        BodyO {
            nod: Some(18.0),
            ..Default::default()
        },
    );
    // 5. A pull on the arch, the hands let go at the push and down onto the chute's sides; down it sat up, the back
    // leant back a little (more down the steep middle), the legs out ahead along it, the heels on it; upright on the
    // run-out.
    let s0 = t1 + 0.02;
    let s1 = 0.71;
    r.body0(
        s0,
        BodyO {
            at: Some(c(0.0, SLIDE_DECK + sd * s, -0.42)),
            hip: Some(-5.0),
            bend: Some(4.0),
            nod: Some(12.0),
            ..Default::default()
        },
    );
    let n = 12;
    let z_end = CHUTE.end[1] - 0.12;
    let z_from = -0.38;
    let side_at = |sx: f64, z: f64| -> Vec3 { c(sx * 0.235, chute_y(z) + 0.14, z + 0.02) };
    for k in 1..=n {
        let u = f64::from(k) / f64::from(n);
        // Quick down the steep middle, slowing on the level run-out.
        let e = 1.0 - (1.0 - u) * (1.0 - u);
        let t = s0 + (s1 - s0) * u;
        let z = z_from + (z_end - z_from) * e;
        // Leant back 25 deg from upright down the steep part, 8 at the last on the level.
        let steep = 1.0f64.min(chute_slope(z) / 30.0);
        let y = chute_y(z) + (sd + 0.01) * s;
        r.body(
            t,
            BodyO {
                at: Some(c(0.0, y, z)),
                hip: Some(-8.0 - 17.0 * steep),
                bend: Some(2.0),
                nod: Some(10.0 + 6.0 * steep),
                ..Default::default()
            },
            How::Lin,
        );
        // The legs out ahead along the chute (the heels on it, the knees a little bent), off its end at the last.
        let mut zf = z;
        while zf < CHUTE.end[1] + 0.05 && (zf - z).hypot(chute_y(zf) - y) < 0.72 * s {
            zf += 0.01;
        }
        for sd2 in SIDES {
            r.step(
                sd2,
                t,
                leg_out(sd2, zf),
                StepO {
                    pitch: Some(-15.0),
                    knee: Some(0.6),
                    how: Some(How::Lin),
                    ..Default::default()
                },
            );
        }
        if k == 1 {
            r.grab_both(
                t,
                Some(side_at(-1.0, z)),
                Some(side_at(1.0, z)),
                GrabO {
                    elbow: Some(0.3),
                    ..Default::default()
                },
            );
        } else {
            r.grab_both(
                t,
                Some(side_at(-1.0, z)),
                Some(side_at(1.0, z)),
                GrabO {
                    how: Some(How::Lin),
                    ..Default::default()
                },
            );
        }
    }
    r.grab_both(
        s1 + 0.01,
        None,
        None,
        GrabO {
            elbow: Some(0.0),
            ..Default::default()
        },
    );
    // 6. The feet down off the end onto the ground, up off the run-out over them, a turn round and back.
    let g0 = s1;
    let g1 = 0.82;
    let gk = |k: f64| g0 + (g1 - g0) * k;
    let z_land = CHUTE.end[1] + 0.24 * s;
    r.step(
        Side::L,
        gk(0.2),
        c(-0.096 * s, a_y * s, z_land),
        StepO {
            pitch: Some(0.0),
            knee: Some(0.0),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        gk(0.28),
        c(0.096 * s, a_y * s, z_land),
        StepO {
            pitch: Some(0.0),
            knee: Some(0.0),
            ..Default::default()
        },
    );
    r.body0(
        gk(0.4),
        BodyO {
            at: Some(c(0.0, chute_y(z_end) + 0.15 * s, z_end + 0.02)),
            hip: Some(30.0),
            bend: Some(15.0),
            nod: Some(-10.0),
            ..Default::default()
        },
    );
    r.body0(
        gk(0.75),
        BodyO {
            at: Some(c(0.0, 0.6 * s, z_land - 0.12 * s)),
            hip: Some(25.0),
            bend: Some(10.0),
            nod: Some(-5.0),
            ..Default::default()
        },
    );
    r.body0(
        g1,
        BodyO {
            at: Some(c(0.0, hip_y * s - 0.01, z_land)),
            hip: Some(0.0),
            bend: Some(3.0),
            nod: Some(4.0),
            ..Default::default()
        },
    );
    walk(
        &mut r,
        &[c(0.0, 0.0, z_land), c(0.0, 0.0, to_)],
        g1 + 0.01,
        0.97,
        WalkO {
            first: Some(Side::L),
            face: Some(360.0),
            stride: Some(0.4),
        },
    );
    r.body0(
        1.0,
        BodyO {
            at: Some(pelvis),
            yaw: Some(360.0),
            hip: Some(0.0),
            bend: Some(0.0),
            nod: Some(0.0),
        },
    );
    r.done()
}

fn slide_pose(fit: Fit) -> impl Fn(f64) -> PoseSpec {
    let made: Rc<RefCell<Option<Round>>> = Rc::new(RefCell::new(None));
    move |p| {
        if made.borrow().is_none() {
            *made.borrow_mut() = Some(slide_round(fit));
        }
        posed(made.borrow().as_ref().unwrap(), p, p * 4.0)
    }
}

// --- the bunk bed's ladder ----------------------------------------------------------------------

/// The bunk bed (the clip's root at its middle, facing its foot end, the bed's metres the clip's in its size): the
/// ladder flat against its right side at the foot end, 0.465 m to the right of the middle, its rails 0.42 m and 0.86
/// m towards the foot, rungs 0.32, 0.62, 0.92 and 1.22 m up; the upper mattress 1.38 m up, 0.84 m wide and 1.8 m
/// long; its guard rail along the right side as far as 0.38 m towards the foot, so the way in is between it and the
/// foot end. The tile in front of the foot end is 1.5 m from the middle.
struct Bunk {
    x: f64,
    rails: [f64; 2],
    rungs: [f64; 4],
    top: f64,
    tile: f64,
}
const BUNK: Bunk = Bunk {
    x: 0.465,
    rails: [0.42, 0.86],
    rungs: [0.32, 0.62, 0.92, 1.22],
    top: 1.38,
    tile: 1.5,
};
/// The ladder's middle (m towards the foot end), where the climber goes up it.
const BUNK_Z: f64 = 0.64;
/// The sizes of the climb (heights, m, and the legs' share of the reference's): a grown-up's, a teen's and a child's.
/// Each lies down as the runtime lies a body of its height: the feet `h - 0.91` m towards the foot from the middle,
/// the back `0.1 h / 1.77` m over the mattress.
const BUNK_SIZES: [(f64, f64); 3] = [(1.72, 0.97), (1.47, 0.83), (1.12, 0.57)];
#[derive(Clone, Copy, Debug)]
pub struct BunkFit {
    pub fit: Fit,
    pub h: f64,
}
fn bunk_sizes(name: &str) -> Vec<Size<BunkFit>> {
    let heights: Vec<f64> = BUNK_SIZES.iter().map(|(h, _)| *h).collect();
    by_height(name, &heights, |h, i| BunkFit {
        fit: Fit::new(BUNK_SIZES[i].1, 0.0),
        h,
    })
}
/// Up the ladder into the upper bunk and lain down (getting into bed), and back down it getting up.
pub static BUNK_UP: LazyLock<Vec<Size<BunkFit>>> = LazyLock::new(|| bunk_sizes("bunkUp"));
pub static BUNK_DOWN: LazyLock<Vec<Size<BunkFit>>> = LazyLock::new(|| bunk_sizes("bunkDown"));
/// Their lengths (s).
const BUNK_UP_S: f64 = 7.0;
const BUNK_DOWN_S: f64 = 6.5;
/// Up: the walk round to the ladder ends (`walk`), the climb from the rails to sitting on the mattress (`sat`), then lain back.
const BUNK_WALK: f64 = 0.2;
const BUNK_SAT: f64 = 0.86;
/// Down: lain to sitting up (`sat`), the climb back down to the ground (`down`), then the walk round to the tile.
const BUNK_DOWN_SAT: f64 = 0.12;
const BUNK_DOWN_DOWN: f64 = 0.8;

/// Lain on the upper bunk as the runtime has the `lie` clip (turned flat by its root's -90 degree pitch about the
/// feet, `h - 0.91` m towards the foot): the same pose with the pelvis turned flat instead.
fn lain_on_bunk(fit: BunkFit) -> PoseSpec {
    let lie = lie_pose(0.0);
    let root = [
        0.0,
        (BUNK.top + (0.1 * fit.h) / REF_HEIGHT) / fit.fit.s,
        (fit.h - 0.91) / fit.fit.s,
    ];
    let (pelvis, _) = rest();
    let p = lie.get("pelvis").unwrap_or([0.0; 3]);
    // (Turned a whole way round, as the round ends sat facing the foot end: blended into, it doesn't turn back.)
    lie.with("pelvis", [p[0] - 90.0, p[1] + 360.0, p[2]])
        .with_move([0.0, root[1] - pelvis[1], root[2] - pelvis[1]])
}

/// Up the ladder into the upper bunk: from the tile in front of the foot end round the bed's right side to the
/// ladder, turned to face it; hands onto its rails and up the four rungs, hand and foot in turn; hands onto the
/// mattress, a knee up onto it and the other, in on hands and knees through the gap in the guard rail; sat down, the
/// legs swung round to lie along the bed, sitting up; lain back (into `lie`).
fn bunk_up_round(fit: BunkFit) -> Round {
    let s = fit.fit.s;
    let c = move |x: f64, y: f64, z: f64| -> Vec3 { [x / s, y / s, z / s] };
    let mut r = Round::default();
    let (pelvis, ankle) = rest();
    let a_y = ankle[0][1];
    // Standing on the tile, facing the bed.
    let start = c(0.0, 0.0, BUNK.tile);
    r.body0(
        0.0,
        BodyO {
            at: Some([start[0], pelvis[1], start[2]]),
            yaw: Some(180.0),
            hip: Some(0.0),
            bend: Some(0.0),
            nod: Some(0.0),
        },
    );
    for side in SIDES {
        let a = ankle[side.i()];
        let a = turned([a[0], 0.0, a[2]], 180.0);
        r.set_step(
            side,
            0.0,
            [start[0] + a[0], a_y, start[2] + a[2]],
            StepO {
                pitch: Some(0.0),
                knee: Some(0.0),
                yaw: Some(180.0),
                ..Default::default()
            },
        );
        r.set_grab(
            side,
            0.0,
            None,
            GrabO {
                elbow: Some(0.0),
                ..Default::default()
            },
        );
    }
    // 1. Round the foot end's corner to the ladder, and a turn to face it (the body's right towards the foot).
    let x_foot = BUNK.x + 0.05 + 0.12 * s;
    walk(
        &mut r,
        &[start, c(0.72, 0.0, 1.25), c(x_foot + 0.1 * s, 0.0, BUNK_Z)],
        0.01,
        BUNK_WALK,
        WalkO {
            first: Some(Side::R),
            face: Some(270.0),
            stride: None,
        },
    );
    let yaw = 270.0;
    // The ladder (the bed's metres): a foot on rung `i` (0 the ground), a palm on a rail at a height.
    let foot = |side: Side, i: usize| -> Vec3 {
        c(
            BUNK.x + 0.12 * s,
            (if i > 0 {
                BUNK.rungs[i - 1] + 0.016
            } else {
                0.0
            }) + a_y * s,
            BUNK_Z + side.sx() * 0.1 * s,
        )
    };
    let palm = |side: Side, y: f64| -> Vec3 {
        c(
            BUNK.x + 0.035,
            y.min(1.6),
            if side == Side::L {
                BUNK.rails[0] + 0.03
            } else {
                BUNK.rails[1] - 0.03
            },
        )
    };
    let hips = |y: f64| -> Vec3 { c(BUNK.x + 0.3 * s, y + 0.74 * s, BUNK_Z) };
    // 2. Hands onto the rails at the chest, then up the rungs, hand and foot in turn.
    let c0 = BUNK_WALK + 0.02;
    let c1 = 0.52;
    r.grab(
        Side::R,
        c0 + 0.02,
        Some(palm(Side::R, 1.0 * s)),
        GrabO {
            from: Some(c0 - 0.02),
            ..Default::default()
        },
    );
    r.grab(
        Side::L,
        c0 + 0.03,
        Some(palm(Side::L, 1.08 * s)),
        GrabO {
            from: Some(c0 - 0.01),
            ..Default::default()
        },
    );
    r.body0(
        c0 + 0.03,
        BodyO {
            at: Some(hips(0.0)),
            yaw: Some(yaw),
            hip: Some(6.0),
            nod: Some(-12.0),
            ..Default::default()
        },
    );
    let n = BUNK.rungs.len();
    let dm = (c1 - c0 - 0.03) / n as f64;
    for i in 1..=n {
        let t = c0 + 0.03 + dm * i as f64;
        let side = if i % 2 == 1 { Side::R } else { Side::L };
        let other = side.other();
        r.step(
            side,
            t - dm * 0.35,
            foot(side, i),
            StepO {
                from: Some(t - dm),
                pitch: Some(-8.0),
                ..Default::default()
            },
        );
        r.body0(
            t - dm * 0.1,
            BodyO {
                at: Some(hips(BUNK.rungs[i - 1])),
                yaw: Some(yaw),
                hip: Some(10.0),
                nod: Some(-15.0),
                ..Default::default()
            },
        );
        r.grab(
            other,
            t,
            Some(palm(other, BUNK.rungs[i - 1] + 1.05 * s)),
            GrabO {
                from: Some(t - dm * 0.3),
                ..Default::default()
            },
        );
        // (The trailing foot up beside it at the top.)
        if i == n {
            r.step(
                other,
                t + dm * 0.4,
                foot(other, i),
                StepO {
                    from: Some(t + dm * 0.05),
                    pitch: Some(-8.0),
                    ..Default::default()
                },
            );
        } else {
            r.grab(
                side,
                t + dm * 0.4,
                Some(palm(side, BUNK.rungs[i - 1] + 1.12 * s)),
                GrabO {
                    from: Some(t + dm * 0.05),
                    ..Default::default()
                },
            );
        }
    }
    // 3. Hands onto the mattress, leant in over it, a knee up onto it and the other, in on hands and knees towards
    // the head end.
    let o0 = c1;
    let o1 = 0.7;
    let ok = |k: f64| o0 + (o1 - o0) * k;
    let top = BUNK.top;
    // On hands and knees on the mattress, the hips over the knees at (x, z) of the bed, facing `y` (deg).
    struct Kneel {
        at: Vec3,
        l: Vec3,
        r: Vec3,
        lh: Vec3,
        rh: Vec3,
    }
    let kneel = |x: f64, z: f64, y: f64| -> Kneel {
        let at = c(x, top + 0.5 * s, z);
        let fwd = turned([0.0, 0.0, 1.0], y);
        let right = turned([1.0, 0.0, 0.0], y);
        let on = |side: Side, ahead: f64, out: f64, up: f64| -> Vec3 {
            let k = side.sx();
            [
                at[0] + fwd[0] * ahead + right[0] * k * out,
                (top + up * s) / s,
                at[2] + fwd[2] * ahead + right[2] * k * out,
            ]
        };
        Kneel {
            at,
            l: on(Side::L, -0.34, 0.1, 0.06),
            r: on(Side::R, -0.34, 0.1, 0.06),
            lh: on(Side::L, 0.45, 0.13, 0.02 / s),
            rh: on(Side::R, 0.45, 0.13, 0.02 / s),
        }
    };
    let edge = kneel(0.42, BUNK_Z, yaw);
    r.grab(
        Side::L,
        ok(0.2),
        Some(edge.lh),
        GrabO {
            from: Some(ok(0.02)),
            elbow: Some(1.0),
            how: None,
        },
    );
    r.grab(
        Side::R,
        ok(0.28),
        Some(edge.rh),
        GrabO {
            from: Some(ok(0.1)),
            elbow: Some(1.0),
            how: None,
        },
    );
    r.body0(
        ok(0.3),
        BodyO {
            at: Some(hips(BUNK.rungs[n - 1] + 0.05)),
            hip: Some(50.0),
            bend: Some(10.0),
            nod: Some(-30.0),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        ok(0.55),
        edge.r,
        StepO {
            from: Some(ok(0.3)),
            pitch: Some(140.0),
            knee: Some(-1.0),
            ..Default::default()
        },
    );
    r.body0(
        ok(0.6),
        BodyO {
            at: Some(kneel(0.5, BUNK_Z, yaw).at),
            hip: Some(82.0),
            bend: Some(5.0),
            nod: Some(-40.0),
            ..Default::default()
        },
    );
    r.step(
        Side::L,
        ok(0.72),
        edge.l,
        StepO {
            from: Some(ok(0.55)),
            pitch: Some(140.0),
            knee: Some(-1.0),
            ..Default::default()
        },
    );
    r.body0(
        ok(0.75),
        BodyO {
            at: Some(edge.at),
            ..Default::default()
        },
    );
    let inside = kneel(0.2, 0.48, 250.0);
    r.grab(
        Side::L,
        ok(0.82),
        Some(inside.lh),
        GrabO {
            from: Some(ok(0.7)),
            ..Default::default()
        },
    );
    r.grab(
        Side::R,
        ok(0.9),
        Some(inside.rh),
        GrabO {
            from: Some(ok(0.78)),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        ok(0.95),
        inside.r,
        StepO {
            from: Some(ok(0.82)),
            yaw: Some(250.0),
            ..Default::default()
        },
    );
    r.step(
        Side::L,
        ok(1.0),
        inside.l,
        StepO {
            from: Some(ok(0.88)),
            yaw: Some(250.0),
            ..Default::default()
        },
    );
    r.body0(
        o1,
        BodyO {
            at: Some(inside.at),
            yaw: Some(250.0),
            hip: Some(80.0),
            bend: Some(5.0),
            nod: Some(-40.0),
        },
    );
    // 4. Sat down onto the hip, a turn to face the foot end with the legs swung round along the bed, sitting up
    // where the hips will lie (near enough: lying back takes them the rest of the way).
    let t0 = o1;
    let t1 = BUNK_SAT;
    let tk = |k: f64| t0 + (t1 - t0) * k;
    let lie_z = fit.h - 0.91 - 0.947 * s + 0.15;
    let sat = c(0.0, top + 0.174 * s, lie_z);
    r.grab_both(
        tk(0.35),
        None,
        None,
        GrabO {
            from: Some(tk(0.05)),
            ..Default::default()
        },
    );
    r.body0(
        tk(0.45),
        BodyO {
            at: Some([
                (sat[0] + inside.at[0]) / 2.0,
                sat[1] + 0.1,
                (sat[2] + inside.at[2]) / 2.0,
            ]),
            yaw: Some(315.0),
            hip: Some(30.0),
            bend: Some(5.0),
            nod: Some(0.0),
        },
    );
    let out = |side: Side| -> Vec3 { c(side.sx() * 0.1 * s, top + 0.07 * s, lie_z + 0.78 * s) };
    r.step(
        Side::L,
        tk(0.75),
        out(Side::L),
        StepO {
            from: Some(tk(0.3)),
            pitch: Some(-30.0),
            knee: Some(1.0),
            yaw: Some(360.0),
            ..Default::default()
        },
    );
    r.step(
        Side::R,
        tk(0.85),
        out(Side::R),
        StepO {
            from: Some(tk(0.4)),
            pitch: Some(-30.0),
            knee: Some(1.0),
            yaw: Some(360.0),
            ..Default::default()
        },
    );
    r.body0(
        t1,
        BodyO {
            at: Some(sat),
            yaw: Some(360.0),
            hip: Some(-12.0),
            bend: Some(0.0),
            nod: Some(5.0),
        },
    );
    r.done()
}

/// Getting into the upper bunk: the round up to sitting on the mattress, then lain back into the `lie` pose.
fn bunk_up_pose(fit: BunkFit) -> impl Fn(f64) -> PoseSpec {
    let made: Rc<RefCell<Option<(Round, PoseSpec)>>> = Rc::new(RefCell::new(None));
    move |p| {
        if made.borrow().is_none() {
            *made.borrow_mut() = Some((bunk_up_round(fit), lain_on_bunk(fit)));
        }
        let m = made.borrow();
        let (r, lain) = m.as_ref().unwrap();
        let at = BUNK_SAT;
        if p <= at {
            posed(r, p, p * 2.0)
        } else {
            mix(&posed(r, at, at * 2.0), lain, smooth((p - at) / (1.0 - at)))
        }
    }
}

/// Getting up from the upper bunk: sitting up from lying, then the way up backwards (the legs swung round, onto
/// hands and knees facing the bed's far side, backing out to the ladder and down it facing it), and a walk round the
/// foot end's corner to the tile in front, facing away from the bed.
fn bunk_down_pose(fit: BunkFit) -> impl Fn(f64) -> PoseSpec {
    let made: Rc<RefCell<Option<(Round, PoseSpec)>>> = Rc::new(RefCell::new(None));
    move |p| {
        if made.borrow().is_none() {
            let up = bunk_up_round(fit);
            let mut r = up.reversed(BUNK_WALK, BUNK_SAT, BUNK_DOWN_SAT, BUNK_DOWN_DOWN);
            let s = fit.fit.s;
            let c = |x: f64, y: f64, z: f64| -> Vec3 { [x / s, y / s, z / s] };
            let from = last(&r.pel);
            walk(
                &mut r,
                &[from, c(0.72, 0.0, 1.2), c(0.0, 0.0, BUNK.tile)],
                BUNK_DOWN_DOWN,
                0.99,
                WalkO {
                    first: Some(Side::L),
                    face: Some(360.0),
                    stride: None,
                },
            );
            *made.borrow_mut() = Some((r.done(), lain_on_bunk(fit)));
        }
        let m = made.borrow();
        let (r, lain) = m.as_ref().unwrap();
        let at = BUNK_DOWN_SAT;
        if p >= at {
            posed(r, p, p * 2.0)
        } else {
            mix(lain, &posed(r, at, at * 2.0), smooth(p / at))
        }
    }
}

// --- the rides, sat astride ---------------------------------------------------------------------

/// Sat on a ride: the pelvis where `sit` has it (the runtime fits the seat to it), the hands on the ride's grips and
/// the legs astride it, placed from the ride's measures: metres from the seat's point under the hips, in the rider's
/// frame (to their right, up, ahead). A size is for a body whose legs are `s` of the reference's, its pelvis joint
/// `drop` m over the seat.
#[derive(Clone, Copy, Debug)]
pub struct RideFit {
    pub s: f64,
    pub drop: f64,
}
/// A grown-up's, a teen's and a child's (`h` m tall: the size's name, and the shortest it is for).
const RIDE_SIZES: [(f64, RideFit); 3] = [
    (
        1.72,
        RideFit {
            s: 0.97,
            drop: 0.146,
        },
    ),
    (
        1.47,
        RideFit {
            s: 0.83,
            drop: 0.123,
        },
    ),
    (
        1.12,
        RideFit {
            s: 0.57,
            drop: 0.099,
        },
    ),
];
/// A ride's clips in the sizes of `RIDE_SIZES` from `from` down to `to` (indices), named `name` and the height (cm).
fn ride_sizes(name: &str, from: usize, to: usize) -> Vec<Size<RideFit>> {
    let own = &RIDE_SIZES[from..=to];
    let heights: Vec<f64> = own.iter().map(|(h, _)| *h).collect();
    by_height(name, &heights, |_, i| own[i].1)
}
/// The seated pelvis (the clip's metres): `sit`'s.
fn sat() -> Vec3 {
    [0.0, 0.947 + SEAT_MOVE[1], SEAT_MOVE[2]]
}
/// A place on the ride (m from the seat's point, the rider's frame) in the clip's metres.
fn on_ride(f: RideFit, p: Vec3) -> Vec3 {
    let sat = sat();
    [
        p[0] / f.s,
        sat[1] + (p[1] - f.drop) / f.s,
        sat[2] + p[2] / f.s,
    ]
}

struct Astride {
    lean: f64,
    nod: f64,
    breath: f64,
    feet: Vec3,
    knees: f64,
    up: Option<f64>,
    toes: Option<f64>,
    hands: [Vec3; 2],
    pronate: Option<f64>,
}

/// A rider's pose: sat, leant forward `lean` deg, the head's nod; the ankles at `feet` (the left; the right mirrored;
/// the clip's metres, absolute), the knees pointing forward (`knees` 0) to out to the side (1), raised by `up`; the
/// palms at `hands` (the left and the right, absolute) on the grips, rolled by `pronate`.
fn astride(o: Astride) -> PoseSpec {
    let body = seated_body(SeatOptions {
        breath: o.breath,
        depth: Some(0.7),
        lean: o.lean,
        head: [o.nod, 0.0, 0.0],
        tilt: Some(-6.0 + o.lean * 0.3),
        ..Default::default()
    });
    let (_, ankle) = rest();
    let mut out = body.clone();
    for side in SIDES {
        let sx = side.sx();
        let at = if side == Side::L {
            o.feet
        } else {
            [-o.feet[0], o.feet[1], o.feet[2]]
        };
        let pole = [
            sx * (0.15 + 0.85 * o.knees),
            o.up.unwrap_or(0.2),
            1.0 - 0.5 * o.knees,
        ];
        out.assign(foot_ik(
            side.ch(),
            sub(at, ankle[side.i()]),
            &body,
            LegOptions {
                foot: Some([o.toes.unwrap_or(10.0), sx * (6.0 + 20.0 * o.knees), 0.0]),
                pole: Some(pole),
                wide: None,
            },
        ));
    }
    let [l, r] = o.hands;
    let pr = o.pronate.unwrap_or(70.0);
    let al = arm_ik(
        'l',
        l,
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.8, -0.6, -0.2])
            .pronate(pr)
            .hand(wrist('l', -10.0, 0.0)),
    );
    let ar = arm_ik(
        'r',
        r,
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.8, -0.6, -0.2])
            .pronate(pr)
            .hand(wrist('r', -10.0, 0.0)),
    );
    out.merge(al).merge(ar)
}

/// The rocking horse (a child's): its saddle 0.56 m up over the middle, the handle's grips 0.115 m either side, 0.12
/// m over it and 0.28 m ahead, at the head; the barrel 0.2 m across under the saddle. Astride, the thighs either
/// side of the barrel, the feet down by the rockers, leant to the handle; the horse rocks the rider with it.
pub static RIDE_HORSE: LazyLock<Vec<Size<RideFit>>> =
    LazyLock::new(|| ride_sizes("rideHorse", 2, 2));
fn horse_pose(f: RideFit) -> impl Fn(f64) -> PoseSpec {
    move |p| {
        astride(Astride {
            lean: 16.0 + 4.0 * (p * TAU).sin(),
            nod: -10.0,
            breath: p,
            feet: on_ride(f, [-0.17, -0.36, 0.06]),
            knees: 0.8,
            up: None,
            toes: None,
            hands: [
                on_ride(f, [-0.115, 0.12, 0.28]),
                on_ride(f, [0.115, 0.12, 0.28]),
            ],
            pronate: None,
        })
    }
}

/// The spring rider (a child's): its saddle 0.62 m up, the handles' ends 0.16 m either side, 0.15 m over it and 0.28
/// m ahead, the foot pegs 0.19 m either side, 0.28 m under it and 0.1 m ahead. Astride, the feet on the pegs, the
/// hands on the handles.
pub static RIDE_SPRING: LazyLock<Vec<Size<RideFit>>> =
    LazyLock::new(|| ride_sizes("rideSpring", 2, 2));
fn spring_pose(f: RideFit) -> impl Fn(f64) -> PoseSpec {
    move |p| {
        astride(Astride {
            lean: 12.0 + 3.0 * (p * TAU).sin(),
            nod: -6.0,
            breath: p,
            feet: on_ride(f, [-0.19, -0.23, 0.05]),
            knees: 0.7,
            up: None,
            toes: Some(0.0),
            hands: [
                on_ride(f, [-0.15, 0.15, 0.28]),
                on_ride(f, [0.15, 0.15, 0.28]),
            ],
            pronate: None,
        })
    }
}

/// The seesaw (a child's or a teen's): a seat at each end of the plank, 0.56 m up, the rider at its slot's place 0.78
/// m out facing along it to the middle, its handle bar 0.31 m ahead, 0.26 m over the seat, the grips 0.1 m either
/// side; the plank 0.24 m wide. Astride the plank, the feet down either side of it, tucked up clear of the ground at
/// the low end (the plank tips 12 deg).
pub static RIDE_SEESAW: LazyLock<Vec<Size<RideFit>>> =
    LazyLock::new(|| ride_sizes("rideSeesaw", 1, 2));
fn seesaw_pose(f: RideFit) -> impl Fn(f64) -> PoseSpec {
    // (A teen's longer legs tucked further back.)
    let feet = if f.s > 0.7 {
        [-0.2, -0.38, 0.05]
    } else {
        [-0.17, -0.34, 0.12]
    };
    move |p| {
        astride(Astride {
            lean: 12.0 + 3.0 * (p * TAU).sin(),
            nod: -4.0,
            breath: p,
            feet: on_ride(f, feet),
            knees: 0.6,
            up: None,
            toes: None,
            hands: [
                on_ride(f, [-0.1, 0.26, 0.31]),
                on_ride(f, [0.1, 0.26, 0.31]),
            ],
            pronate: Some(80.0),
        })
    }
}

/// The merry-go-round (a child's or a teen's): sat on its platform (0.26 m up) at a slot's place, 0.7 m out from its
/// middle facing in, between two of its four bent rails, which run on the diagonals from the column's top (0.9 m up)
/// out to 0.78 m and down to the platform. Leant in, a hand on each rail where it comes down beside them
/// (`round_grip`: m out along the rail, for the size's reach), the legs out ahead towards the middle, the knees up.
pub static RIDE_ROUND: LazyLock<Vec<Size<RideFit>>> =
    LazyLock::new(|| ride_sizes("rideRound", 1, 2));
struct RoundM {
    place: f64,
    seat: f64,
    top: f64,
    out: f64,
    column: f64,
    foot: f64,
}
const ROUND: RoundM = RoundM {
    place: 0.7,
    seat: 0.26,
    top: 0.9,
    out: 0.78,
    column: 0.05,
    foot: 0.25,
};
/// How far out along a rail (m from the middle) a rider of size `s` holds it: further down it for a child's shorter arms.
fn round_grip(s: f64) -> f64 {
    if s > 0.7 { 0.66 } else { 0.6 }
}
/// The rail's height (m) where it is `r` m out from the middle (the model's curve: level at the column, down at its end).
fn round_rail_y(r: f64) -> f64 {
    let u = ((ROUND.out - r) / (ROUND.out - ROUND.column))
        .max(0.0)
        .sqrt();
    ROUND.top - (ROUND.top - ROUND.foot) * (1.0 - u) * (1.0 - u)
}
fn round_pose(f: RideFit) -> impl Fn(f64) -> PoseSpec {
    let r = round_grip(f.s);
    // The rails on the rider's left and right, out along the diagonals (m from the seat's point, the rider's frame).
    let side = r / std::f64::consts::SQRT_2;
    let grip = move |k: f64| -> Vec3 {
        on_ride(
            f,
            [k * side, round_rail_y(r) - ROUND.seat, ROUND.place - side],
        )
    };
    let feet = if f.s > 0.7 {
        [-0.11, 0.08, 0.42]
    } else {
        [-0.1, 0.06, 0.36]
    };
    move |p| {
        astride(Astride {
            lean: 16.0 + 2.0 * (p * TAU).sin(),
            nod: -6.0,
            breath: p,
            feet: on_ride(f, feet),
            knees: 0.15,
            up: Some(1.0),
            toes: Some(-10.0),
            hands: [grip(-1.0), grip(1.0)],
            pronate: Some(20.0),
        })
    }
}

/// The swing (anyone's): its seat 0.5 m up, the chains 0.17 m either side of the rider's middle, straight up from the
/// seat. Both hands on the chains at the chest; pumping in time with the swing (the clip is synced to its loop, 1.6
/// s): leant back with the legs out straight on the way forward, sat up with them tucked under the seat on the way
/// back. The seat swings the rider with it.
pub static RIDE_SWING: LazyLock<Vec<Size<RideFit>>> =
    LazyLock::new(|| ride_sizes("rideSwing", 0, 2));
pub const SWING_S: f64 = 1.6;
fn swing_pose(f: RideFit) -> impl Fn(f64) -> PoseSpec {
    // (A hand's length under the shoulders: at their height the arms are folded shut, the hands beside the
    // shoulders, and the elbows flick over as the rider leans.)
    let grip = move |x: f64| -> Vec3 { on_ride(f, [x, 0.52 * f.s, 0.0]) };
    move |p| {
        // The swing is back at the loop's quarter, forward at three quarters: the legs out on the way forward.
        let e = 0.5 - 0.5 * (TAU * (p - 0.2)).cos();
        let tucked = [-0.1, 0.2, -0.2];
        let out = [-0.1, 0.44, 0.52];
        astride(Astride {
            lean: 8.0 - 30.0 * e,
            nod: 6.0 - 4.0 * e,
            breath: 0.0,
            feet: lerp_v(tucked, out, smooth(e)),
            knees: 0.0,
            up: Some(0.6),
            toes: Some(10.0 + 20.0 * e),
            hands: [grip(-0.17), grip(0.17)],
            pronate: Some(0.0),
        })
    }
}

/// The rowing machine (fitness, `model.rowingMachine`, anyone's): sat on its seat (0.33 m up) facing the housing, the
/// feet on the footplate and the hands on the handle, one stroke in time with its `stroke` loop (`actions::RIDES`
/// syncs the clip to it): the legs push the seat back, the body swings back and the arms pull the handle to the chest
/// (the finish), the hands go away, the body over, and the seat slides back up to the catch. The seat carries the
/// rider with it, so the footplate and the handle are placed from it: at the catch the ankles `ROWER_FEET` m ahead of
/// the seat's point and up, the toes 40 degrees up on the plate sloped as much, the palms on the handle `ROWER_HANDLE`
/// m ahead and up, out along its chain's line 10 degrees up; the seat's way back and the handle's out along the stroke,
/// and the lean (deg), as the model's `STROKE` keys (crates/art/things/src/fitness/row.rs, which builds its plate under
/// these soles and its handle at these palms). (A grown-up's legs are straight at the finish, 0.45 m back; a child's
/// don't reach.)
pub static ROW: LazyLock<Vec<Size<RideFit>>> = LazyLock::new(|| ride_sizes("row", 0, 2));
pub const ROW_S: f64 = 2.7;
const ROWER_FEET: [f64; 2] = [0.34, 0.02];
const ROWER_HANDLE: [f64; 2] = [0.36, 0.25];
const ROWER_GRIP: f64 = 0.2;
/// (t s, the seat's way back m, the handle's out m, the lean deg).
const STROKE: [[f64; 4]; 6] = [
    [0.0, 0.0, 0.0, 22.0],
    [0.6, 0.4, 0.44, 6.0],
    [0.9, 0.45, 0.7, -18.0],
    [1.25, 0.45, 0.48, -16.0],
    [1.5, 0.45, 0.42, 14.0],
    [ROW_S, 0.0, 0.0, 22.0],
];
fn stroke_keys(i: usize) -> Vec<K<f64>> {
    STROKE
        .iter()
        .map(|k| K {
            t: k[0] / ROW_S,
            v: k[i],
            how: How::Smooth,
        })
        .collect()
}
fn row_pose(f: RideFit) -> impl Fn(f64) -> PoseSpec {
    let (seat, handle, leans) = (stroke_keys(1), stroke_keys(2), stroke_keys(3));
    let rise = 10f64.to_radians().sin();
    move |p| {
        let back = val(&seat, p);
        let out = val(&handle, p);
        let lean = val(&leans, p);
        let grip = |x: f64| -> Vec3 {
            on_ride(
                f,
                [
                    x,
                    ROWER_HANDLE[1] + rise * out,
                    ROWER_HANDLE[0] + back - (1.0 - rise * rise).sqrt() * out,
                ],
            )
        };
        astride(Astride {
            lean,
            nod: -0.4 * lean,
            breath: p,
            feet: on_ride(f, [-0.1, ROWER_FEET[1], ROWER_FEET[0] + back]),
            knees: 0.0,
            up: Some(1.0),
            toes: Some(-40.0),
            hands: [grip(-ROWER_GRIP), grip(ROWER_GRIP)],
            pronate: Some(80.0),
        })
    }
}

// --- bikes and e-scooters, ridden (`char_vehicles::MOUNTS`) ---------------------------------------

/// On a bike (the city bike for a grown-up's and a teen's size, the kids' bike for a child's): sat on its saddle (the
/// rider's root over it, as on a seat), leant forward `lean` deg to the bars, the hands on its grips, the feet by its
/// pedals with the cranks level; the runtime puts the feet on the pedals as they go round. Places from the bike's
/// measures, from the saddle's top.
pub static RIDE_BIKE: LazyLock<Vec<Size<RideFit>>> = LazyLock::new(|| ride_sizes("rideBike", 0, 1));
pub static RIDE_BIKE_CHILD: LazyLock<Vec<Size<RideFit>>> =
    LazyLock::new(|| ride_sizes("rideBikeChild", 2, 2));
fn bike_pose(f: RideFit, m: Mount, lean: f64) -> impl Fn(f64) -> PoseSpec {
    let (sx, sh) = m.seat;
    let (gx, gh, gz) = m.grips;
    let c = m.cranks.expect("a bike has cranks");
    let grip = move |k: f64| -> Vec3 { on_ride(f, [k * gz, gh - sh, gx - sx]) };
    move |p| {
        astride(Astride {
            lean: lean + 1.5 * (p * TAU).sin(),
            nod: -lean * 0.6,
            breath: p,
            feet: on_ride(f, [-c.out, c.h - sh + 0.07, c.x - sx - 0.06]),
            knees: 0.1,
            up: Some(0.6),
            toes: Some(5.0),
            hands: [grip(-1.0), grip(1.0)],
            pronate: Some(85.0),
        })
    }
}

/// Stood on an e-scooter's deck (`MOUNTS.eScooter`; the runtime raises the root to it), the left foot forward and the
/// right behind it on the deck, leant in a little, the hands on the grips. A grown-up's and a teen's size.
pub static RIDE_SCOOTER: LazyLock<Vec<Size<Fit>>> =
    LazyLock::new(|| sizes("rideScooter", &[1.0, 0.83], |s| Fit::new(s, 0.0)));
fn scooter_pose(fit: Fit, m: Mount) -> impl Fn(f64) -> PoseSpec {
    let s = fit.s;
    let (sx, sh) = m.seat;
    let (gx, gh, gz) = m.grips;
    let grip = move |k: f64| -> Vec3 { [(k * gz) / s, (gh - sh) / s, (gx - sx) / s] };
    move |p| {
        let body = stand(StandOptions {
            shift: 0.2 * (p * TAU).sin(),
            breath: p,
            lean: 6.0,
            head: [-3.0, 0.0, 0.0],
            feet: [0.05 / s, 0.0, 0.13 / s],
            foot_r: Some([-0.04 / s, 0.0, -0.15 / s]),
            ..Default::default()
        });
        let l = arm_ik(
            'l',
            grip(-1.0),
            &body,
            ArmOptions::new()
                .palm()
                .pole([-0.5, -1.0, -0.4])
                .pronate(80.0)
                .hand(wrist('l', 0.0, 0.0)),
        );
        let r = arm_ik(
            'r',
            grip(1.0),
            &body,
            ArmOptions::new()
                .palm()
                .pole([0.5, -1.0, -0.4])
                .pronate(80.0)
                .hand(wrist('r', 0.0, 0.0)),
        );
        body.clone().merge(l).merge(r)
    }
}

pub fn ride_clips() -> Vec<ClipDef> {
    let mut out = Vec::new();
    let bicycle = *mount("bicycle").expect("bicycle");
    let child = *mount("bicycleChild").expect("bicycleChild");
    let scooter = *mount("eScooter").expect("eScooter");
    for s in RIDE_BIKE.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(3.0, true),
            bike_pose(s.fit, bicycle, 20.0),
        ));
    }
    for s in RIDE_BIKE_CHILD.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(3.0, true),
            bike_pose(s.fit, child, 14.0),
        ));
    }
    for s in RIDE_SCOOTER.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(3.0, true),
            scooter_pose(s.fit, scooter),
        ));
    }
    for s in SLIDE.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(SLIDE_S, true),
            slide_pose(s.fit),
        ));
    }
    for s in BUNK_UP.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(BUNK_UP_S, false),
            bunk_up_pose(s.fit),
        ));
    }
    for s in BUNK_DOWN.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(BUNK_DOWN_S, false),
            bunk_down_pose(s.fit),
        ));
    }
    for s in RIDE_HORSE.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(2.4, true),
            horse_pose(s.fit),
        ));
    }
    for s in RIDE_SPRING.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(2.0, true),
            spring_pose(s.fit),
        ));
    }
    for s in RIDE_SEESAW.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(2.8, true),
            seesaw_pose(s.fit),
        ));
    }
    for s in RIDE_ROUND.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(2.4, true),
            round_pose(s.fit),
        ));
    }
    for s in RIDE_SWING.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(SWING_S, true),
            swing_pose(s.fit),
        ));
    }
    for s in ROW.iter() {
        out.push(cycle(
            &s.clip,
            ClipOptions::new(ROW_S, true),
            row_pose(s.fit),
        ));
    }
    out
}
