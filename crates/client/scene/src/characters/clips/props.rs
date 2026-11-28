//! Clips for what is done with a prop in the hand (G-70; the prop is drawn by `residents.ts` `writeHand`): a port of
//! characters/clips/props.ts (S-03). A cup held before the chest between sips (`holdCup`), a plate held in front
//! between bites eating standing (`holdPlate`), a coin tossed into the fountain (`toss`), seed scattered from a bag
//! on the lap for the birds (`scatter`, the seated upper layer) and a cocktail shaken in both hands (`shake`).

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, clip, cycle, key};
use super::idle::{StandOptions, TAU, bump, hang_arms_default, stand};
use super::ik::{ArmOptions, add_v, arm_ik, lerp_v, norm, wrist};
use super::seated::{CUP_HELD, SeatOptions, eat_pose, seated_body};
use crate::spread;

// --- a coin into the fountain ---------------------------------------------------------------------

/// The toss: seconds, and when the coin leaves the hand (share of the clip).
pub const TOSS_S: f64 = 3.2;
pub const TOSS_LET_GO: f64 = 0.63;

/// The coin in the palm looked at, held to the chest for the wish, then the arm back and an underarm toss over the rim.
fn toss_pose(hand: Vec3, flex: f64, pronate: f64, lean: f64, head: Vec3, t: f64) -> PoseSpec {
    let body = stand(StandOptions {
        shift: -0.3,
        breath: t,
        lean,
        head,
        ..Default::default()
    });
    let r = arm_ik(
        'r',
        hand,
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.5, -1.0, -0.2])
            .pronate(pronate)
            .hand(wrist('r', flex, 0.0)),
    );
    spread!(body.clone(), hang_arms_default(), r)
}

// --- seed for the birds -----------------------------------------------------------------------------

/// The bag held on the left palm over the lap (m, reference skeleton, seated), and where the right hand dips in.
const BAG: Vec3 = [-0.07, 0.75, 0.22];
const DIP: Vec3 = [-0.05, 0.8, 0.22];
const SCATTER_S: f64 = 3.0;

fn scatter_pose(p: f64) -> PoseSpec {
    let out = bump(p, 0.3, 0.95, 0.12);
    let fling = bump(p, 0.45, 0.8, 0.1);
    let body = seated_body(SeatOptions {
        breath: p,
        lean: 6.0 + 3.0 * fling,
        twist: -6.0 * fling,
        head: [16.0 - 4.0 * fling, -8.0 * fling, 0.0],
        ..Default::default()
    });
    let throw_at = [0.3, 0.93, 0.47];
    let r = lerp_v(lerp_v(DIP, [0.08, 0.86, 0.28], out), throw_at, fling);
    let l = arm_ik(
        'l',
        BAG,
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.4, -1.0, -0.3])
            .pronate(-60.0)
            .hand(wrist('l', -5.0, 0.0)),
    );
    let ar = arm_ik(
        'r',
        r,
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.5, -1.0, -0.3])
            .pronate(-20.0 - 40.0 * fling)
            .hand(wrist('r', 10.0 - 30.0 * fling, 0.0)),
    );
    spread!(body.clone(), l, ar)
}

// --- shaking a cocktail -------------------------------------------------------------------------

/// The shaker held before the chest (m, reference skeleton): the right hand round its tin, the left over its cap,
/// its top tipped back over the right shoulder.
const SHAKER: Vec3 = [0.12, 1.24, 0.3];
const SHAKE_S: f64 = 2.0;

fn shake_pose(p: f64) -> PoseSpec {
    let axis = norm([0.25, 0.8, -0.55]);
    // Four hard shakes along the shaker's line each second, a pause to look at it once a loop.
    let look = bump(p, 0.78, 1.0, 0.08);
    let go = (p * TAU * 8.0).sin() * (1.0 - look);
    let body = stand(StandOptions {
        shift: 0.3,
        breath: p,
        lean: 2.0,
        twist: -4.0 + 3.0 * go,
        head: [8.0 + 6.0 * look, -12.0, 0.0],
        ..Default::default()
    });
    let r = add_v(SHAKER, axis, 0.045 * go);
    let l = add_v(r, axis, 0.13);
    let ar = arm_ik(
        'r',
        r,
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.6, -1.0, -0.2])
            .pronate(70.0)
            .hand(wrist('r', 0.0, 0.0)),
    );
    let al = arm_ik(
        'l',
        l,
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.5, -1.0, -0.3])
            .pronate(-10.0)
            .hand(wrist('l', 20.0, 0.0)),
    );
    spread!(body.clone(), ar, al)
}

/// The cup held where the sip starts and ends, bobbing a little with the breath, the head turning now and then.
fn hold_cup_pose(p: f64) -> PoseSpec {
    let b = 0.006 * (p * TAU).sin();
    eat_pose(
        p,
        [CUP_HELD[0], CUP_HELD[1] + b, CUP_HELD[2]],
        [2.0 * (p * TAU * 2.0).sin(), 6.0 * (p * TAU).sin(), 0.0],
        0.0,
    )
}

/// A plate held in front on the left palm between bites, eating standing, the right hand by it.
fn hold_plate_pose(p: f64) -> PoseSpec {
    let b = 0.005 * (p * TAU).sin();
    eat_pose(
        p,
        [0.11, 1.03 + b, 0.27],
        [
            8.0 + 2.0 * (p * TAU * 2.0).sin(),
            5.0 * (p * TAU).sin(),
            0.0,
        ],
        0.0,
    )
}

pub fn prop_clips() -> Vec<ClipDef> {
    let s = TOSS_S;
    let low = [0.13, 1.0, 0.24];
    let chest = [0.06, 1.22, 0.17];
    let back = [0.23, 0.86, -0.06];
    let let_go = [0.17, 1.24, 0.5];
    let follow = [0.15, 1.33, 0.52];
    let rest = [0.2, 0.9, 0.08];
    let tk = move |t: f64, hand: Vec3, flex: f64, pron: f64, lean: f64, head: Vec3, tt: f64| {
        key(t, move || toss_pose(hand, flex, pron, lean, head, tt))
    };
    vec![
        clip(
            "toss",
            ClipOptions::new(s, false),
            vec![
                tk(0.0, low, 0.0, -60.0, 3.0, [18.0, 0.0, 0.0], 0.0),
                tk(0.55 / s, chest, -10.0, -20.0, 1.0, [22.0, 0.0, 2.0], 0.2),
                tk(1.3 / s, chest, -10.0, -20.0, 1.0, [24.0, 0.0, 2.0], 0.4),
                tk(1.75 / s, back, 20.0, 20.0, 2.0, [14.0, 0.0, 0.0], 0.55),
                tk(
                    TOSS_LET_GO,
                    let_go,
                    -25.0,
                    -50.0,
                    6.0,
                    [8.0, 0.0, 0.0],
                    0.65,
                )
                .out(),
                tk(2.4 / s, follow, -20.0, -60.0, 7.0, [16.0, 0.0, 0.0], 0.75),
                tk(1.0, rest, 8.0, 0.0, 3.0, [14.0, 0.0, 0.0], 1.0),
            ],
        ),
        cycle("holdCup", ClipOptions::new(2.5, true), hold_cup_pose),
        cycle("holdPlate", ClipOptions::new(3.0, true), hold_plate_pose),
        cycle("scatter", ClipOptions::new(SCATTER_S, true), scatter_pose),
        cycle("shake", ClipOptions::new(SHAKE_S, true), shake_pose),
    ]
}
