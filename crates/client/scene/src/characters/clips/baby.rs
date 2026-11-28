//! A baby lying on its back in the crib, in the standing convention like `lie` (the runtime turns the baby flat and
//! plays these at their own speed): `babyLieAsleep` and `babyLieAwake`: a port of characters/clips/baby.ts (S-03).
//!
//! The base pose is a newborn's: hips and knees bent with the legs drawn up and fallen apart, the soles turned in;
//! the arms bent with the hands up by the head; the head turned a little. Asleep the baby is still, breathing
//! quickly and shallowly, with one small twitch of a hand and a foot each loop. Awake the legs kick in bursts, the
//! arms wave and the head turns from side to side.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, add, cycle};
use super::idle::TAU;
use super::ik::{ArmOptions, arm_ik, axis_angle, euler, mul, to_euler, wrist};
use client_base::noise::smooth;
use std::f64::consts::PI;

/// Seconds per loop: asleep six breaths of 1.5 s, awake four.
const ASLEEP_S: f64 = 9.0;
const AWAKE_S: f64 = 6.0;

#[derive(Clone, Copy)]
struct BabyOptions {
    /// Breath phase (0..1) and depth.
    breath: f64,
    depth: f64,
    /// The head's turn (deg, + to the baby's right), nod (+ chin down) and tilt.
    head: Vec3,
    /// Per leg: extension 0 (drawn up) .. 1 (kicked out), and a turn of the thigh out (deg); the hips' flex let go.
    kick_l: f64,
    kick_r: f64,
    out_l: f64,
    out_r: f64,
    ease: f64,
    /// Per arm: the wrist's offset from its place by the head (m, reference skeleton).
    arm_l: Vec3,
    arm_r: Vec3,
    /// Per hand: flex at the wrist (deg).
    flex_l: f64,
    flex_r: f64,
}

const REST: BabyOptions = BabyOptions {
    breath: 0.0,
    depth: 1.0,
    head: [0.0; 3],
    kick_l: 0.0,
    kick_r: 0.0,
    out_l: 0.0,
    out_r: 0.0,
    ease: 0.0,
    arm_l: [0.0; 3],
    arm_r: [0.0; 3],
    flex_l: 0.0,
    flex_r: 0.0,
};

/// One leg: drawn up (`kick` 0) or kicked out towards straight (1), the knee falling out by `out` more degrees.
fn leg(side: char, kick: f64, out: f64, ease: f64) -> PoseSpec {
    let s = if side == 'l' { 1.0 } else { -1.0 };
    let k = kick.max(0.0).min(1.0);
    // Hip: rolled out about the thigh's length, then flexed and spread apart; less of each as the leg kicks out.
    let roll = axis_angle([0.0, 1.0, 0.0], s * -(34.0 - 14.0 * k));
    let thigh = to_euler(&mul(
        &euler([
            -66.0 + ease + (38.0 - ease) * k,
            s * -(22.0 + out),
            s * -(12.0 + out * 0.4),
        ]),
        &roll,
    ));
    let calf = [94.0 - 64.0 * k, 0.0, 0.0];
    // The foot: pointed a little, the sole turned in.
    let foot = [22.0 - 10.0 * k, s * 6.0, s * 14.0];
    PoseSpec::new()
        .with(format!("thigh_{side}"), thigh)
        .with(format!("calf_{side}"), calf)
        .with(format!("foot_{side}"), foot)
}

/// The lying baby's pose.
fn baby_pose(o: BabyOptions) -> PoseSpec {
    let b = (o.breath * TAU).sin() * o.depth;
    // A rounded back: the pelvis tucked, the chest level; breathing lifts the belly more than the chest.
    let body = PoseSpec::new()
        .with_move([0.0, 0.0, 0.012 + 0.0015 * b])
        .with("pelvis", [-12.0, 0.0, 0.0])
        .with("spine_01", [7.0 - 1.6 * b, 0.0, 0.0])
        .with("spine_02", [4.0 - 0.8 * b, 0.0, 0.0])
        .with("spine_03", [1.0 - 0.4 * b, 0.0, 0.0])
        .with("clavicle", [0.0, 0.0, -6.0 - 0.6 * b])
        .with("neck_01", [2.0, o.head[0] * 0.3, 0.0])
        .with(
            "Head",
            [3.0 + o.head[1] + 0.4 * b, o.head[0] * 0.7, o.head[2]],
        );
    // The hands up by the head, the elbows out and down by the shoulders, the palms in, loosely closed.
    let hand_l = [-0.34 + o.arm_l[0], 1.6 + o.arm_l[1], 0.06 + o.arm_l[2]];
    let hand_r = [0.34 + o.arm_r[0], 1.6 + o.arm_r[1], 0.06 + o.arm_r[2]];
    let al = arm_ik(
        'l',
        hand_l,
        &body,
        ArmOptions::new()
            .pole([-1.0, -0.7, -0.15])
            .pronate(-30.0)
            .hand(wrist('l', 20.0 + o.flex_l, 0.0)),
    );
    let ar = arm_ik(
        'r',
        hand_r,
        &body,
        ArmOptions::new()
            .pole([1.0, -0.7, -0.15])
            .pronate(-30.0)
            .hand(wrist('r', 20.0 + o.flex_r, 0.0)),
    );
    body.clone()
        .merge(leg('l', o.kick_l, o.out_l, o.ease))
        .merge(leg('r', o.kick_r, o.out_r, o.ease))
        .merge(al)
        .merge(ar)
}

/// A bump at phase `at` (0..1 of the loop), `width` wide, wrapping round the loop.
fn bump(p: f64, at: f64, width: f64) -> f64 {
    let mut d = (p - at).abs();
    d = d.min(1.0 - d);
    if d < width {
        smooth(1.0 - d / width)
    } else {
        0.0
    }
}

/// Asleep: still, the head well over to one side, quick shallow breaths, a twitch of the right hand and the left foot.
fn asleep(p: f64) -> PoseSpec {
    let twitch = bump(p, 0.58, 0.018);
    let foot = bump(p, 0.63, 0.014);
    baby_pose(BabyOptions {
        breath: p * 6.0,
        depth: 1.0,
        head: [44.0, 0.0, 8.0],
        out_l: 18.0,
        out_r: 15.0,
        ease: 12.0,
        arm_l: [0.01, 0.0, 0.0],
        arm_r: [-0.02, -0.05, 0.03 + 0.03 * twitch],
        flex_r: 18.0 * twitch,
        kick_l: 0.18 * foot,
        ..REST
    })
}

/// Awake: kicking in bursts, one leg then the other; the arms waving; the head turning from side to side.
fn awake(p: f64) -> PoseSpec {
    let a = p * TAU;
    // Two bursts of kicking per loop, the legs out of step.
    let burst = 0.5 - 0.5 * (a * 2.0).cos();
    let kick_l = burst * (0.5 - 0.5 * (a * 6.0).cos());
    let kick_r = burst * (0.5 - 0.5 * (a * 6.0 + PI * 0.85).cos());
    // The arms wave up off the mattress and about, the right more than the left.
    let wave_l = (a * 4.0 + 0.6).sin();
    let wave_r = (a * 5.0 + 2.1).sin();
    let base = baby_pose(BabyOptions {
        breath: p * 4.0,
        depth: 1.4,
        head: [
            26.0 * a.sin(),
            -3.0 + 3.0 * (a * 2.0 + 1.0).sin(),
            3.0 * a.sin(),
        ],
        kick_l: 0.85 * kick_l,
        kick_r: 0.85 * kick_r,
        out_l: 4.0 * (a * 3.0).sin(),
        out_r: 4.0 * (a * 3.0 + 1.0).sin(),
        arm_l: [
            -0.02 + 0.07 * (a * 3.0).sin(),
            -0.14 + 0.09 * wave_l,
            0.12 + 0.1 * (0.5 + 0.5 * (a * 4.0 + 2.0).sin()),
        ],
        arm_r: [
            0.02 - 0.08 * (a * 2.0 + 0.4).sin(),
            -0.12 + 0.1 * wave_r,
            0.14 + 0.12 * (0.5 + 0.5 * (a * 5.0 + 3.5).sin()),
        ],
        flex_l: 10.0 * (a * 4.0).sin(),
        flex_r: 12.0 * (a * 5.0 + 1.0).sin(),
        ..REST
    });
    // A wriggle of the hips with the kicks.
    add(&[
        base,
        PoseSpec::new().with(
            "pelvis",
            [0.0, 3.0 * (a * 6.0).sin(), 2.0 * (a * 2.0).sin()],
        ),
    ])
}

pub fn baby_clips() -> Vec<ClipDef> {
    vec![
        cycle("babyLieAsleep", ClipOptions::new(ASLEEP_S, true), asleep),
        cycle("babyLieAwake", ClipOptions::new(AWAKE_S, true), awake),
    ]
}
