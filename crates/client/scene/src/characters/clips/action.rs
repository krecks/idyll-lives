//! Dancing and fighting: a bouncing dance, the jab and the cross (heavy bag, fights) and the hit recoil: a port of
//! characters/clips/action.ts (S-03). Fighting clips start and end in a guard: fists up by the chin, the left foot
//! forward, knees soft, so the runtime can chain them.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, clip, cycle, key};
use super::idle::{ArmAt, StandOptions, TAU, stand};
use super::ik::{arm_ik, on_body, wrist};

fn hands(body: &PoseSpec, l: ArmAt, r: ArmAt, on_the_body: bool) -> PoseSpec {
    // (The fists by the chin and before the chest: places on the body, `on_body`.)
    let at = |v: Vec3| if on_the_body { on_body(v) } else { v };
    let mut lo = l.opts;
    lo.pole = lo.pole.or(Some([-0.4, -1.0, -0.2]));
    let mut ro = r.opts;
    ro.pole = ro.pole.or(Some([0.4, -1.0, -0.2]));
    body.clone()
        .merge(arm_ik('l', at(l.at), body, lo))
        .merge(arm_ik('r', at(r.at), body, ro))
}

#[derive(Clone, Copy)]
struct Fight {
    /// Turn of the hips and chest (deg, + to the left: the right shoulder forward), lean (deg), pelvis offset.
    turn: f64,
    lean: f64,
    fwd: f64,
    sink: f64,
    head: Vec3,
    l: Vec3,
    r: Vec3,
    /// Fist roll (deg, + palm down) per hand.
    roll_l: Option<f64>,
    roll_r: Option<f64>,
}

const GUARD: Fight = Fight {
    turn: -10.0,
    lean: 6.0,
    fwd: 0.0,
    sink: 0.03,
    head: [6.0, 8.0, 0.0],
    l: [-0.09, 1.38, 0.3],
    r: [0.11, 1.35, 0.22],
    roll_l: None,
    roll_r: None,
};

/// A fighting stance pose: left foot forward, right back, both planted.
fn fight(f: Fight) -> PoseSpec {
    let body = stand(StandOptions {
        sink: f.sink,
        fwd: f.fwd,
        lean: f.lean,
        twist: f.turn,
        head: f.head,
        shift: 0.15,
        feet: [0.02, 0.0, 0.13],
        foot_r: Some([0.03, 0.0, -0.13]),
        ..Default::default()
    });
    hands(
        &body,
        ArmAt::at(f.l)
            .pronate(f.roll_l.unwrap_or(30.0))
            .hand(wrist('l', 15.0, 0.0)),
        ArmAt::at(f.r)
            .pronate(f.roll_r.unwrap_or(30.0))
            .hand(wrist('r', 15.0, 0.0)),
        true,
    )
}

/// Dancing: two bounces a beat, hips swaying, arms pumping in turn, the head bopping a touch late.
fn dance_pose(p: f64) -> PoseSpec {
    let beat = (p * TAU).sin().abs();
    let s = (p * TAU).sin();
    let c = (p * TAU).cos();
    let body = stand(StandOptions {
        sink: 0.015 + 0.06 * (1.0 - beat),
        shift: 0.9 * s,
        twist: 12.0 * s,
        lean: 4.0,
        head: [4.0 + 5.0 * (p * TAU - 0.4).sin().abs(), 8.0 * s, -5.0 * s],
        ..Default::default()
    });
    let up = |k: f64| ((1.0 + k) / 2.0).powi(2);
    hands(
        &body,
        ArmAt::at([-0.22 + 0.04 * c, 1.08 + 0.48 * up(s), 0.2 + 0.1 * up(s)])
            .pole([-0.8, -1.0, -0.2])
            .pronate(20.0)
            .hand(wrist('l', 10.0, 0.0)),
        ArmAt::at([0.22 + 0.04 * c, 1.08 + 0.48 * up(-s), 0.2 + 0.1 * up(-s)])
            .pole([0.8, -1.0, -0.2])
            .pronate(20.0)
            .hand(wrist('r', 10.0, 0.0)),
        true,
    )
}

pub fn action_clips() -> Vec<ClipDef> {
    let f = |t: f64, g: Fight| key(t, move || fight(g));
    vec![
        cycle("dance", ClipOptions::new(1.0, true), dance_pose),
        // The jab: a small dip, the lead fist snaps straight out with the shoulder behind it, and back.
        clip(
            "punchJab",
            ClipOptions::new(26.0 / 30.0, false),
            vec![
                f(0.0, GUARD),
                f(
                    0.14,
                    Fight {
                        sink: 0.045,
                        l: [-0.06, 1.38, 0.2],
                        ..GUARD
                    },
                ),
                f(
                    0.32,
                    Fight {
                        turn: -24.0,
                        lean: 9.0,
                        fwd: 0.04,
                        l: [0.01, 1.42, 0.62],
                        roll_l: Some(85.0),
                        head: [6.0, 16.0, 0.0],
                        ..GUARD
                    },
                )
                .out(),
                f(
                    0.44,
                    Fight {
                        turn: -22.0,
                        lean: 8.0,
                        fwd: 0.035,
                        l: [0.0, 1.42, 0.58],
                        roll_l: Some(85.0),
                        head: [6.0, 15.0, 0.0],
                        ..GUARD
                    },
                ),
                f(
                    0.72,
                    Fight {
                        turn: -8.0,
                        ..GUARD
                    },
                ),
                f(1.0, GUARD),
            ],
        ),
        // The cross: the hips and chest turn the rear fist through, the back heel lifts with it.
        clip(
            "punchCross",
            ClipOptions::new(1.0, false),
            vec![
                f(0.0, GUARD),
                f(
                    0.16,
                    Fight {
                        turn: -20.0,
                        sink: 0.045,
                        r: [0.12, 1.36, 0.1],
                        ..GUARD
                    },
                ),
                f(
                    0.36,
                    Fight {
                        turn: 22.0,
                        lean: 12.0,
                        fwd: 0.05,
                        r: [0.0, 1.42, 0.64],
                        roll_r: Some(85.0),
                        l: [-0.14, 1.4, 0.16],
                        head: [8.0, -8.0, 0.0],
                        ..GUARD
                    },
                )
                .out(),
                f(
                    0.48,
                    Fight {
                        turn: 20.0,
                        lean: 11.0,
                        fwd: 0.045,
                        r: [0.0, 1.41, 0.6],
                        roll_r: Some(85.0),
                        l: [-0.14, 1.4, 0.16],
                        head: [8.0, -7.0, 0.0],
                        ..GUARD
                    },
                ),
                f(
                    0.78,
                    Fight {
                        turn: -4.0,
                        ..GUARD
                    },
                ),
                f(1.0, GUARD),
            ],
        ),
        // Hit: the head snaps back and aside, the chest folds back, the guard comes up late.
        clip(
            "hit",
            ClipOptions::new(10.0 / 30.0, false),
            vec![
                f(0.0, GUARD),
                f(
                    0.3,
                    Fight {
                        lean: -14.0,
                        fwd: -0.05,
                        sink: 0.05,
                        turn: 4.0,
                        head: [-16.0, -14.0, 8.0],
                        l: [-0.1, 1.5, 0.2],
                        r: [0.1, 1.46, 0.14],
                        ..GUARD
                    },
                )
                .out(),
                f(
                    1.0,
                    Fight {
                        lean: 0.0,
                        fwd: -0.02,
                        head: [4.0, 6.0, 2.0],
                        ..GUARD
                    },
                ),
            ],
        ),
    ]
}
