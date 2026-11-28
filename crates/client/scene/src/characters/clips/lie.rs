//! Lying down: `lie`, on the back in the standing convention (the runtime turns the resident flat with its -90
//! degree pitch): a port of characters/clips/lie.ts (S-03). Legs long and loose, hands resting on the belly, the
//! head propped on the pillow and turned a little aside, slow breathing.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, cycle};
use super::idle::TAU;
use super::ik::{ArmOptions, LegOptions, arm_ik, foot_ik, wrist};
use crate::spread;

/// The lying pose at phase `p` (made standing: the runtime turns it flat; the bunk's ladder ends in it).
pub fn lie_pose(p: f64) -> PoseSpec {
    let b = (p * TAU * 2.0).sin();
    let body = PoseSpec::new()
        .with_move([0.0, 0.0, 0.0])
        .with("pelvis", [-4.0, 0.0, 0.0])
        .with("spine_01", [2.0, 0.0, 0.0])
        .with("spine_02", [-1.4 * b, 0.0, 0.0])
        .with("spine_03", [-b, 0.0, 0.0])
        .with("neck_01", [10.0, 4.0, 0.0])
        .with("Head", [8.0 + 0.6 * b, 9.0, 4.0]);
    let lift = 0.004 * b;
    let ll = foot_ik(
        'l',
        [-0.03, 0.002, -0.055],
        &body,
        LegOptions {
            foot: Some([30.0, -16.0, 0.0]),
            pole: Some([-0.2, 0.0, 1.0]),
            wide: None,
        },
    );
    let lr = foot_ik(
        'r',
        [0.03, 0.002, -0.055],
        &body,
        LegOptions {
            foot: Some([30.0, 16.0, 0.0]),
            pole: Some([0.2, 0.0, 1.0]),
            wide: None,
        },
    );
    let al = arm_ik(
        'l',
        [-0.08, 1.02, 0.14 + lift],
        &body,
        ArmOptions::new()
            .palm()
            .pole([-1.0, -0.4, -0.3])
            .pronate(60.0)
            .hand(wrist('l', 10.0, 0.0)),
    );
    let ar = arm_ik(
        'r',
        [0.07, 1.05, 0.15 + lift],
        &body,
        ArmOptions::new()
            .palm()
            .pole([1.0, -0.4, -0.3])
            .pronate(60.0)
            .hand(wrist('r', 10.0, 0.0)),
    );
    spread!(body.clone(), ll, lr, al, ar)
}

pub fn lie_clips() -> Vec<ClipDef> {
    vec![cycle("lie", ClipOptions::new(2.4, true), lie_pose)]
}
