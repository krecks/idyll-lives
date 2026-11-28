//! Clips of a resident on their own at a piece of furniture: brushing the hair at the dressing table's mirror
//! (`brushHair`, the seated upper body), dozing curled up on the side (`lieCurl`: a seat too short to lie on flat, the
//! window seat) and lying on the side at full length (`lieSide`: a daybed): a port of characters/clips/self.ts
//! (S-03). All are body-relative: one size.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, cycle};
use super::idle::{StandOptions, TAU, bump, stand};
use super::ik::{ArmOptions, LegOptions, arm_ik, foot_ik, lerp_v, point_on, wrist};
use crate::spread;

// --- brushing the hair --------------------------------------------------------------------------

/// A stroke of the brush (mimed, in the right fist) from the crown down the right side of the hair to below the ear:
/// the palm's place from the head's joint (m, reference skeleton, the head's frame), a hand's width off the hair.
const BRUSH: [Vec3; 4] = [
    [0.03, 0.25, -0.02],
    [0.12, 0.2, -0.05],
    [0.16, 0.08, -0.07],
    [0.15, -0.04, -0.05],
];
/// Strokes a round and their share of it; the rest of the round the left hand smooths the left side.
const STROKES: f64 = 4.0;
const BRUSHING: f64 = 0.7;
const BRUSH_S: f64 = 5.0;

/// Where along a stroke the brush is (0 at the crown, 1 at its end), the head's place.
fn stroke_at(k: f64) -> Vec3 {
    let n = (BRUSH.len() - 1) as f64;
    let i = (n - 1.0).min((k * n).floor());
    lerp_v(BRUSH[i as usize], BRUSH[i as usize + 1], k * n - i)
}

/// Brushing the hair in the mirror: four strokes from the crown down the right side, the head tilting into each, the
/// brush lifted out and back up between them; then the left hand smooths the left side down and the head turns to
/// look at it in the mirror. Made standing; the runtime plays it as the seated upper body.
fn brush_pose(p: f64) -> PoseSpec {
    let brushing = p < BRUSHING;
    let k = if brushing {
        (p / BRUSHING) * STROKES
    } else {
        0.0
    };
    let n = k % 1.0;
    // Down the hair in the first 70 % of a stroke, back up off it in the rest.
    let down = 1.0f64.min(n / 0.7);
    let off = if n < 0.7 {
        0.0
    } else {
        (std::f64::consts::PI * ((n - 0.7) / 0.3)).sin()
    };
    let on = bump(p, 0.0, BRUSHING + 0.06, 0.06);
    let smooth = bump(p, BRUSHING + 0.02, 0.98, 0.08);
    let tilt = 9.0 * on * (std::f64::consts::PI * down).sin() * if n < 0.7 { 1.0 } else { 0.4 };
    let body = stand(StandOptions {
        breath: p,
        depth: 0.5,
        lean: 4.0,
        head: [
            4.0 + 4.0 * on,
            -6.0 * on + 14.0 * smooth,
            -tilt + 6.0 * smooth,
        ],
        ..Default::default()
    });
    let head = |v: Vec3| point_on(&body, "Head", v);
    let at = stroke_at(if n < 0.7 { down } else { 1.0 - (n - 0.7) / 0.3 });
    let brush = head([at[0] + 0.05 * off, at[1], at[2] + 0.03 * off]);
    let lap = [0.16, 1.02, 0.25];
    // The left hand: resting at the front, then smoothing the left side from the temple down to the shoulder.
    let s = (p - BRUSHING) / (1.0 - BRUSHING);
    let side = head([
        -0.14,
        0.12 - 0.18 * (s * 1.6 - 0.2).max(0.0).min(1.0),
        -0.02,
    ]);
    let rest = [-0.14, 1.04, 0.24];
    let r = arm_ik(
        'r',
        lerp_v(lap, brush, on),
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.9, -0.3, -0.2])
            .pronate(-20.0)
            .hand(wrist('r', -10.0, 0.0)),
    );
    let l = arm_ik(
        'l',
        lerp_v(rest, side, smooth),
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.9, -0.3, -0.2])
            .pronate(-60.0 * smooth + 60.0 * (1.0 - smooth))
            .hand(wrist('l', 10.0, 0.0)),
    );
    spread!(body.clone(), r, l)
}

// --- curled up on the side ------------------------------------------------------------------------

/// Lying curled up on the left side, facing the room: the knees drawn up, the back rounded, the head bowed onto the
/// pillow, the left forearm under it and the right hand on the cushion in front of the chest. The body is moved
/// `along` towards the feet, `back` m back and `up` off the mattress.
struct Curl {
    along: f64,
    back: f64,
    up: f64,
    turn: f64,
}
const CURL: Curl = Curl {
    along: -0.25,
    back: 0.12,
    up: 0.07,
    turn: -90.0,
};

fn curl_pose(p: f64) -> PoseSpec {
    let b = (p * TAU * 2.0).sin();
    let body = PoseSpec::new()
        .with_move([CURL.back, CURL.along, CURL.up])
        .with("pelvis", [-18.0, CURL.turn, 0.0])
        .with("spine_01", [10.0, 0.0, 0.0])
        .with("spine_02", [10.0 - 1.2 * b, 0.0, 0.0])
        .with("spine_03", [8.0 - 0.8 * b, 0.0, 0.0])
        .with("neck_01", [12.0, 0.0, -8.0])
        .with("Head", [10.0 + 0.5 * b, -6.0, -8.0]);
    // The knees drawn up in front, the heels back under them, the soles to the back; the upper (right) leg a little
    // further up and forward.
    let legs = foot_ik(
        'r',
        [CURL.back - 0.36, 0.17, 0.14],
        &body,
        LegOptions {
            foot: Some([80.0, CURL.turn, 0.0]),
            pole: Some([-1.0, 0.2, 0.1]),
            wide: None,
        },
    )
    .merge(foot_ik(
        'l',
        [CURL.back - 0.12, 0.16, -0.06],
        &body,
        LegOptions {
            foot: Some([80.0, CURL.turn, 0.0]),
            pole: Some([-1.0, 0.1, -0.1]),
            wide: None,
        },
    ));
    let head = |v: Vec3| point_on(&body, "Head", v);
    // (The left hand under the cheek on the pillow, the right in front of the chest on the cushion.)
    let l = arm_ik(
        'l',
        head([-0.09, 0.02, 0.1]),
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.2, -1.0, -0.3])
            .pronate(0.0)
            .hand(wrist('l', 20.0, 0.0)),
    );
    let r = arm_ik(
        'r',
        [CURL.back - 0.3, 1.02 + 0.003 * b, -0.03],
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.2, 0.2, 1.0])
            .pronate(80.0)
            .hand(wrist('r', 20.0, 0.0)),
    );
    spread!(body.clone(), legs, l, r)
}

/// Lying on the right side at full length (a daybed lounged on): the body turned a quarter about its length so its
/// front faces +x and its back -x, the legs along the mattress, the right one straight and the left drawn up a little
/// over it, the right forearm under the cheek on the pillow and the left hand resting in front of the chest.
struct Side {
    back: f64,
    up: f64,
    turn: f64,
}
const SIDE: Side = Side {
    back: -0.05,
    up: 0.005,
    turn: 90.0,
};

fn side_pose(p: f64) -> PoseSpec {
    let b = (p * TAU * 2.0).sin();
    let body = PoseSpec::new()
        .with_move([SIDE.back, 0.0, SIDE.up])
        .with("pelvis", [-4.0, SIDE.turn, 0.0])
        .with("spine_01", [2.0, 0.0, 0.0])
        .with("spine_02", [-1.4 * b, 0.0, 0.0])
        .with("spine_03", [-b, 0.0, 0.0])
        .with("neck_01", [9.0, 4.0, 0.0])
        .with("Head", [7.0 + 0.6 * b, 7.0, 4.0]);
    let head = |v: Vec3| point_on(&body, "Head", v);
    let fr = foot_ik(
        'r',
        [0.02, 0.005, -0.14],
        &body,
        LegOptions {
            foot: Some([30.0, 16.0, 0.0]),
            pole: Some([1.0, 0.0, 0.2]),
            wide: None,
        },
    );
    let fl = foot_ik(
        'l',
        [0.09, 0.07, -0.11],
        &body,
        LegOptions {
            foot: Some([30.0, -10.0, 0.0]),
            pole: Some([1.0, 0.0, 0.4]),
            wide: None,
        },
    );
    // (The right hand under the cheek on the pillow, the left in front of the chest on the mattress.)
    let ar = arm_ik(
        'r',
        head([0.09, 0.02, 0.1]),
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.2, -1.0, -0.3])
            .pronate(0.0)
            .hand(wrist('r', 20.0, 0.0)),
    );
    let al = arm_ik(
        'l',
        [0.2, 1.05, -0.07],
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.6, 0.2, 0.1])
            .pronate(80.0)
            .hand(wrist('l', 20.0, 0.0)),
    );
    spread!(body.clone(), fr, fl, ar, al)
}

pub fn self_clips() -> Vec<ClipDef> {
    vec![
        cycle("brushHair", ClipOptions::new(BRUSH_S, true), brush_pose),
        cycle("lieCurl", ClipOptions::new(2.4, true), curl_pose),
        cycle("lieSide", ClipOptions::new(2.4, true), side_pose),
    ]
}
