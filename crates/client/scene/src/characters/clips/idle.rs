//! Standing clips on the relaxed stance: idle, talk, folded arms, nodding and shaking the head, the phone, reading
//! a book (`lantern`) and a wave: a port of characters/clips/idle.ts (S-03). The feet stay planted (leg IK) while
//! the weight shifts over them; hands are placed with arm IK in model space of the reference skeleton.

use super::dsl::{ClipDef, ClipOptions, Ease, PoseSpec, Vec3, clip, cycle, key};
use super::ik::{ArmOptions, LegOptions, arm_ik, elbow, foot_ik, hang, point_on, ramp, wrist};
use crate::spread;
use client_base::noise::smooth;

pub const TAU: f64 = std::f64::consts::PI * 2.0;

/// Overrides of one arm's `hangArms` numbers.
#[derive(Clone, Copy, Default)]
pub struct HangOver {
    pub fwd: Option<f64>,
    pub out: Option<f64>,
    pub bend: Option<f64>,
}

impl HangOver {
    pub fn fwd(f: f64) -> HangOver {
        HangOver {
            fwd: Some(f),
            ..HangOver::default()
        }
    }
    pub fn bend(b: f64) -> HangOver {
        HangOver {
            bend: Some(b),
            ..HangOver::default()
        }
    }
    pub fn fwd_bend(f: f64, b: f64) -> HangOver {
        HangOver {
            fwd: Some(f),
            bend: Some(b),
            ..HangOver::default()
        }
    }
}

/// Relaxed hanging arms: forward `fwd`, out `out` degrees, elbows bent `bend` (computed while baking).
pub fn hang_arms(fwd: f64, out: f64, bend: f64) -> PoseSpec {
    hang_arms_lr(fwd, out, bend, HangOver::default(), HangOver::default())
}

/// `hang_arms(4, 7, 14)`, the TS's defaults.
pub fn hang_arms_default() -> PoseSpec {
    hang_arms(4.0, 7.0, 14.0)
}

/// `hang_arms` with each arm's own numbers.
pub fn hang_arms_lr(fwd: f64, out: f64, bend: f64, l: HangOver, r: HangOver) -> PoseSpec {
    let one = |side: char, o: HangOver| {
        PoseSpec::new()
            .with(
                format!("upperarm_{side}"),
                hang(side, o.fwd.unwrap_or(fwd), o.out.unwrap_or(out)),
            )
            .with(
                format!("lowerarm_{side}"),
                elbow(side, o.bend.unwrap_or(bend), 12.0),
            )
            .with(format!("hand_{side}"), wrist(side, 8.0, 0.0))
    };
    one('l', l).merge(one('r', r))
}

/// Breathing (phase 0..1 of one breath; `depth` scales it): the chest lifts, shoulders rise a touch, the head stays level.
pub fn breathe(p: f64, depth: f64) -> PoseSpec {
    let s = (p * TAU).sin();
    PoseSpec::new()
        .with("spine_02", [-s * depth, 0.0, 0.0])
        .with("spine_03", [-0.8 * s * depth, 0.0, 0.0])
        .with("clavicle", [0.0, 0.0, -0.8 * s * depth])
        .with("neck_01", [0.6 * s * depth, 0.0, 0.0])
        .with("Head", [0.9 * s * depth, 0.0, 0.0])
        .with_move([0.0, 0.002 * s * depth, 0.0])
}

#[derive(Clone, Copy)]
pub struct StandOptions {
    /// Weight over the left (-1) .. right (+1) leg.
    pub shift: f64,
    /// Breath phase and depth.
    pub breath: f64,
    pub depth: f64,
    /// Pelvis lowered (m) and moved forward (m); back bent forward (deg, spread over the spine).
    pub sink: f64,
    pub fwd: f64,
    pub lean: f64,
    /// Turn of the chest (deg, + to the left) and the head's own turn / nod / tilt (deg).
    pub twist: f64,
    pub head: Vec3,
    /// Feet offsets from rest (left; the right mirrors unless given).
    pub feet: Vec3,
    pub foot_r: Option<Vec3>,
}

impl Default for StandOptions {
    fn default() -> Self {
        StandOptions {
            shift: 0.0,
            breath: 0.0,
            depth: 1.0,
            sink: 0.0,
            fwd: 0.0,
            lean: 0.0,
            twist: 0.0,
            head: [0.0; 3],
            feet: [0.0; 3],
            foot_r: None,
        }
    }
}

/// The standing body: pelvis over the feet, the weight shifted to one leg (the hip drops on the free side, the
/// chest stays upright), breathing, the feet planted where they are.
pub fn stand(o: StandOptions) -> PoseSpec {
    let shift = o.shift;
    let b = breathe(o.breath, o.depth);
    let (lean, twist, head) = (o.lean, o.twist, o.head);
    let bm = b.mv.unwrap_or([0.0; 3]);
    let bx = |k: &str| b.get(k).map_or(0.0, |v| v[0]);
    let body = PoseSpec::new()
        .with_move([0.022 * shift, -o.sink - 0.006 * shift.abs() + bm[1], o.fwd])
        .with("pelvis", [0.0, -2.0 * shift, 3.0 * shift])
        .with(
            "spine_01",
            [lean * 0.35, 1.0 * shift + twist * 0.2, -2.0 * shift],
        )
        .with(
            "spine_02",
            [lean * 0.35 + bx("spine_02"), twist * 0.35, -1.2 * shift],
        )
        .with(
            "spine_03",
            [
                lean * 0.3 + bx("spine_03"),
                twist * 0.45 + 1.0 * shift,
                -0.4 * shift,
            ],
        )
        .with_opt("clavicle_l", b.get("clavicle"))
        .with(
            "clavicle_r",
            [0.0, 0.0, -b.get("clavicle").map_or(0.0, |v| v[2])],
        )
        .with(
            "neck_01",
            [
                -lean * 0.35 + bx("neck_01") + head[0] * 0.3,
                -twist * 0.3 + head[1] * 0.35,
                -shift * 1.0 + head[2] * 0.3,
            ],
        )
        .with(
            "Head",
            [
                -lean * 0.35 + bx("Head") + head[0] * 0.7,
                -twist * 0.5 + head[1] * 0.65,
                head[2] * 0.7 + 1.5 * shift,
            ],
        );
    let fl = o.feet;
    let fr = o.foot_r.unwrap_or([-fl[0], fl[1], fl[2]]);
    let l = foot_ik('l', fl, &body, LegOptions::foot([0.0, -4.0, 0.0]));
    let r = foot_ik('r', fr, &body, LegOptions::foot([0.0, 4.0, 0.0]));
    spread!(body, l, r)
}

/// An arm's target and options for `reach`.
#[derive(Clone, Copy)]
pub struct ArmAt {
    pub at: Vec3,
    pub opts: ArmOptions,
}

impl ArmAt {
    pub fn at(at: Vec3) -> ArmAt {
        ArmAt {
            at,
            opts: ArmOptions::new(),
        }
    }
    pub fn pole(mut self, p: Vec3) -> ArmAt {
        self.opts.pole = Some(p);
        self
    }
    pub fn pronate(mut self, p: f64) -> ArmAt {
        self.opts.pronate = Some(p);
        self
    }
    pub fn hand(mut self, h: Vec3) -> ArmAt {
        self.opts.hand = Some(h);
        self
    }
    pub fn palm(mut self) -> ArmAt {
        self.opts.palm = true;
        self
    }
}

/// Both arms placed by IK on top of a body pose (omit a side to leave it).
pub fn reach(body: &PoseSpec, l: Option<ArmAt>, r: Option<ArmAt>) -> PoseSpec {
    let mut out = PoseSpec::new();
    if let Some(l) = l {
        out = out.merge(arm_ik('l', l.at, body, l.opts));
    }
    if let Some(r) = r {
        out = out.merge(arm_ik('r', r.at, body, r.opts));
    }
    out
}

/// A smooth bump: 0 outside a..b, rising to 1 by a+edge and falling from b-edge.
pub fn bump(t: f64, a: f64, b: f64, edge: f64) -> f64 {
    ramp(t, a, a + edge) * (1.0 - ramp(t, b - edge, b))
}

fn idle_pose(p: f64) -> PoseSpec {
    // One breath per loop, the weight drifting from leg to leg; a glance aside and a small fidget.
    let shift = 0.55 * (p * TAU - 0.6).sin();
    let look = 6.0 * (p * TAU + 0.9).sin() * smooth(0.5 + 0.5 * (p * TAU).sin());
    let body = stand(StandOptions {
        shift,
        breath: p,
        head: [1.5 * (p * TAU * 2.0).sin(), look, 1.5 * (p * TAU).sin()],
        ..Default::default()
    });
    let fidget = bump(p, 0.55, 0.85, 0.1);
    let arms = hang_arms_lr(
        4.0 + 1.5 * (p * TAU + 2.0).sin(),
        7.0,
        14.0,
        HangOver::fwd(3.0 - 1.5 * (p * TAU + 2.0).sin()),
        HangOver::fwd_bend(4.0 + 5.0 * fidget, 14.0 + 14.0 * fidget),
    );
    spread!(
        body,
        arms,
        PoseSpec::new().with(
            "hand_r",
            wrist(
                'r',
                8.0 + 12.0 * fidget * (p * TAU * 6.0).sin(),
                4.0 * fidget
            )
        )
    )
}

fn mix_v(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

/// Talking: three gestures in turn, nods on the beats.
fn talk_pose(p: f64) -> PoseSpec {
    let g1 = bump(p, 0.02, 0.34, 0.1);
    let g2 = bump(p, 0.34, 0.66, 0.1);
    let g3 = bump(p, 0.66, 0.98, 0.1);
    let beat = (p * TAU * 6.0).sin();
    let body = stand(StandOptions {
        shift: 0.35 * (p * TAU).sin(),
        breath: p,
        lean: 2.0 + 2.0 * g2,
        twist: 6.0 * g1 - 6.0 * g3,
        head: [
            3.0 * g2 + 2.5 * beat.max(0.0) * (g1 + g3),
            5.0 * g3 - 6.0 * g1,
            3.0 * g1 - 3.0 * g3,
        ],
        ..Default::default()
    });
    // Rest places of the hands (in front of the thighs), and the gesture places.
    let rest_l = [-0.2, 0.9, 0.08];
    let rest_r = [0.2, 0.9, 0.08];
    let offer = [
        0.3 + 0.03 * (p * TAU * 3.0).sin(),
        1.07 + 0.02 * beat * g1,
        0.3,
    ];
    let shape_l = [-0.15 - 0.04 * (p * TAU * 3.0).sin(), 1.12, 0.3];
    let shape_r = [0.15 + 0.04 * (p * TAU * 3.0).sin(), 1.12, 0.3];
    let point = [-0.2, 1.15 + 0.035 * beat * g3, 0.32];
    let l = mix_v(mix_v(rest_l, shape_l, g2), point, g3);
    let r = mix_v(mix_v(rest_r, offer, g1), shape_r, g2);
    let al = arm_ik(
        'l',
        l,
        &body,
        ArmOptions::new()
            .pronate(-50.0 * g2 - 10.0 * g3)
            .hand(wrist('l', 10.0 - 20.0 * g2, 0.0)),
    );
    let ar = arm_ik(
        'r',
        r,
        &body,
        ArmOptions::new()
            .pronate(-70.0 * g1 - 50.0 * g2)
            .hand(wrist('r', 10.0 - 25.0 * g1 - 20.0 * g2, 0.0)),
    );
    spread!(body, al, ar)
}

/// Arms folded across the chest, the left forearm over the right; weight on one leg.
fn fold_pose(p: f64) -> PoseSpec {
    let body = stand(StandOptions {
        shift: -0.6 + 0.12 * (p * TAU).sin(),
        breath: p,
        depth: 1.2,
        head: [-1.0, 4.0 * (p * TAU + 1.0).sin(), 3.0],
        ..Default::default()
    });
    let lift = 0.004 * (p * TAU).sin();
    let l = arm_ik(
        'l',
        [0.15, 1.17 + lift, 0.18],
        &body,
        ArmOptions::new()
            .pole([-0.3, -1.0, 0.05])
            .pronate(10.0)
            .hand(wrist('l', 25.0, 0.0)),
    );
    let r = arm_ik(
        'r',
        [-0.14, 1.14 + lift, 0.14],
        &body,
        ArmOptions::new()
            .pole([0.3, -1.0, 0.05])
            .pronate(10.0)
            .hand(wrist('r', 25.0, 0.0)),
    );
    spread!(body, l, r)
}

/// The palm on the phone at the right ear, from the head joint (m, the head's frame), and the wrist turned to the
/// little finger so the fingers go up.
const PHONE_AT: Vec3 = [0.11, 0.04, 0.03];
const PHONE_DEV: f64 = -30.0;

/// Phone to the right ear, the left arm across the waist holding the right elbow; small nods and shifts.
fn phone_pose(p: f64) -> PoseSpec {
    let talk = (p * TAU * 2.0).sin().max(0.0);
    let body = stand(StandOptions {
        shift: 0.5 + 0.15 * (p * TAU).sin(),
        breath: p,
        twist: -4.0,
        head: [
            4.0 + 3.0 * talk * (p * TAU * 8.0).sin(),
            -6.0 + 4.0 * (p * TAU).sin(),
            -9.0,
        ],
        ..Default::default()
    });
    let r = arm_ik(
        'r',
        point_on(&body, "Head", PHONE_AT),
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.5, -1.0, 0.5])
            .pronate(60.0)
            .hand(wrist('r', -10.0, PHONE_DEV)),
    );
    let l = arm_ik(
        'l',
        [0.12, 1.06, 0.13],
        &body,
        ArmOptions::new()
            .pole([-0.3, -1.0, 0.0])
            .pronate(70.0)
            .hand(wrist('l', 30.0, 0.0)),
    );
    spread!(body, r, l)
}

/// Reading: an open book held in both hands at the chest, the head bowed over it; a page turns.
fn read_pose(p: f64) -> PoseSpec {
    let turn = bump(p, 0.6, 0.85, 0.08);
    let across = (std::f64::consts::PI * ramp(p, 0.6, 0.85)).sin();
    let body = stand(StandOptions {
        shift: 0.3 * (p * TAU).sin(),
        breath: p,
        lean: 3.0,
        head: [18.0 - 2.0 * turn, 3.0 * (p * TAU).sin() - 4.0 * across, 0.0],
        ..Default::default()
    });
    let l = arm_ik(
        'l',
        [-0.11, 1.22, 0.3],
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.3, -1.0, -0.2])
            .pronate(-60.0)
            .hand(wrist('l', -10.0, 0.0)),
    );
    let r = arm_ik(
        'r',
        [0.11 - 0.17 * across, 1.22 + 0.03 * turn, 0.3 + 0.02 * turn],
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.3, -1.0, -0.2])
            .pronate(-60.0 + 50.0 * turn)
            .hand(wrist('r', -10.0 + 20.0 * turn, 0.0)),
    );
    spread!(body, l, r)
}

fn yes_base(p: f64, nod: f64) -> PoseSpec {
    let body = stand(StandOptions {
        shift: 0.3,
        breath: p * 0.8,
        head: [nod, 0.0, 2.0],
        lean: nod * 0.08,
        ..Default::default()
    });
    spread!(body, hang_arms(5.0, 7.0, 16.0))
}

pub fn idle_clips() -> Vec<ClipDef> {
    let wave_keys = [0.0, 0.15, 0.25, 0.35, 0.45, 0.55, 0.65, 0.75, 0.86, 1.0];
    vec![
        cycle("idle", ClipOptions::new(2.5, true), idle_pose),
        cycle("talk", ClipOptions::new(88.0 / 30.0, true), talk_pose),
        cycle("foldArms", ClipOptions::new(2.5, true), fold_pose),
        // Nodding: a ready lift of the head, two nods (the second smaller), settling.
        clip(
            "yes",
            ClipOptions::new(2.5, false),
            vec![
                key(0.0, || yes_base(0.0, 0.0)),
                key(0.1, || yes_base(0.1, -5.0)).ease(Ease::Out),
                key(0.24, || yes_base(0.24, 16.0)),
                key(0.36, || yes_base(0.36, -3.0)),
                key(0.48, || yes_base(0.48, 12.0)),
                key(0.6, || yes_base(0.6, 0.0)),
                key(0.72, || yes_base(0.72, 4.0)),
                key(1.0, || yes_base(1.0, 0.0)),
            ],
        ),
        // Shaking the head (argue, disagree): side to side, the free hand turned out in protest.
        cycle("no", ClipOptions::new(2.5, true), |p| {
            let amp = 0.75 + 0.25 * (p * TAU).cos();
            let shake = (p * TAU * 3.0).sin();
            let body = stand(StandOptions {
                shift: -0.4 * (p * TAU).cos(),
                breath: p,
                lean: -1.0,
                head: [2.0, 15.0 * amp * shake, -2.0 * shake],
                twist: -3.0 * shake,
                ..Default::default()
            });
            let up = 0.5 + 0.5 * (p * TAU).cos();
            let r = arm_ik(
                'r',
                [0.24 + 0.03 * shake, 1.0 + 0.06 * up, 0.24],
                &body,
                ArmOptions::new()
                    .pronate(-40.0)
                    .hand(wrist('r', -20.0, 0.0)),
            );
            spread!(body, hang_arms(5.0, 7.0, 16.0), r)
        }),
        cycle("phone", ClipOptions::new(88.0 / 30.0, true), phone_pose),
        cycle("lantern", ClipOptions::new(2.5, true), read_pose),
        // A friendly wave (phase 2): the right hand up beside the head, three waves, down again.
        clip(
            "wave",
            ClipOptions::new(2.2, false),
            wave_keys
                .iter()
                .enumerate()
                .map(|(i, &t)| {
                    key(t, move || {
                        let up = if t > 0.05 && t < 0.9 { 1.0 } else { 0.0 };
                        let body = stand(StandOptions {
                            shift: -0.3,
                            breath: t,
                            twist: 4.0 * up,
                            head: [-2.0 * up, -4.0 * up, 4.0 * up],
                            ..Default::default()
                        });
                        let side = if i % 2 == 1 { 0.05 } else { -0.05 };
                        let mut pose = spread!(body.clone(), hang_arms_default());
                        if up != 0.0 {
                            pose = pose.merge(arm_ik(
                                'r',
                                [0.33 + side, 1.63, 0.12],
                                &body,
                                ArmOptions::new()
                                    .pole([1.0, -0.7, -0.2])
                                    .pronate(-10.0)
                                    .hand(wrist('r', -10.0, side * 200.0)),
                            ));
                        }
                        pose
                    })
                })
                .collect(),
        ),
    ]
}
