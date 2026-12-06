//! Standing work: reaching to use something, picking up from the floor, hands busy at a counter (`spell`),
//! pushing a mop or vacuum, leaning on a rail (telescope), chopping, stirring, turning food on the grill, carrying
//! and putting a dish down on a table: a port of characters/clips/work.ts (S-03). Counters are 0.9 m high with
//! their front edge ~0.5 m ahead of where a resident stands: the weight goes forward over planted feet and the back
//! leans in so the hands reach the top.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, clip, cycle, key};
use super::idle::{ArmAt, StandOptions, TAU, bump, hang_arms, hang_arms_default, stand};
use super::ik::{arm_ik, wrist};
use crate::spread;
use client_base::noise::smooth;

/// Hands on a counter top: height and reach (reference skeleton, model space).
const COUNTER_Y: f64 = 1.0;
const COUNTER_Z: f64 = 0.5;

/// A body pose with both hands placed (an arm's options as given, no defaults).
fn hands(body: &PoseSpec, l: Option<ArmAt>, r: Option<ArmAt>) -> PoseSpec {
    let mut out = body.clone();
    if let Some(l) = l {
        out = out.merge(arm_ik('l', l.at, body, l.opts));
    }
    if let Some(r) = r {
        out = out.merge(arm_ik('r', r.at, body, r.opts));
    }
    out
}

/// Leaning in at the counter: weight forward over the feet, the back bent `lean` degrees.
fn at_counter(p: f64, lean: f64, extra: impl FnOnce(&mut StandOptions)) -> PoseSpec {
    let mut o = StandOptions {
        breath: p,
        fwd: 0.07,
        sink: 0.012,
        lean,
        shift: 0.2 * (p * TAU).sin(),
        head: [8.0, 0.0, 0.0],
        ..Default::default()
    };
    extra(&mut o);
    stand(o)
}

#[allow(non_snake_case)]
fn L(at: Vec3) -> ArmAt {
    ArmAt::at(at)
        .pole([-0.5, -1.0, -0.4])
        .pronate(70.0)
        .hand(wrist('l', -5.0, 0.0))
}
#[allow(non_snake_case)]
fn R(at: Vec3) -> ArmAt {
    ArmAt::at(at)
        .pole([0.5, -1.0, -0.4])
        .pronate(70.0)
        .hand(wrist('r', -5.0, 0.0))
}

/// Hands busy at a counter: each hand works small circles in turn, the head follows the work.
fn counter_pose(p: f64) -> PoseSpec {
    let a = p * TAU * 3.0;
    let body = at_counter(p, 22.0, |o| {
        o.twist = 3.0 * (p * TAU).sin();
        o.head = [10.0, 6.0 * (p * TAU).sin(), 0.0];
    });
    hands(
        &body,
        Some(
            L([
                -0.14 + 0.03 * a.cos(),
                COUNTER_Y + 0.015 * a.sin().max(0.0),
                COUNTER_Z + 0.03 * a.sin(),
            ])
            .pronate(70.0 + 15.0 * a.sin()),
        ),
        Some(
            R([
                0.14 + 0.03 * (a + 2.2).cos(),
                COUNTER_Y + 0.015 * (a + 2.2).sin().max(0.0),
                COUNTER_Z + 0.03 * (a + 2.2).sin(),
            ])
            .pronate(70.0 + 15.0 * (a + 2.2).sin()),
        ),
    )
}

/// Chopping: the left hand holds the food, the right brings the knife down in quick strokes.
fn chop_pose(p: f64) -> PoseSpec {
    let s = (p * 4.0) % 1.0;
    // A fast fall and a slower lift (anticipation at the top), the knife creeping left along the food.
    let up = if s < 0.35 {
        1.0 - smooth(s / 0.35)
    } else {
        smooth((s - 0.35) / 0.65)
    };
    let along = 0.03 * (p * TAU).sin();
    let body = at_counter(p, 23.0, |o| {
        o.head = [12.0, -5.0, 0.0];
        o.twist = -3.0;
    });
    hands(
        &body,
        Some(
            L([-0.06, COUNTER_Y + 0.02, COUNTER_Z + 0.02])
                .pronate(85.0)
                .hand(wrist('l', 15.0, 0.0)),
        ),
        Some(
            R([0.1 + along, COUNTER_Y + 0.02 + 0.09 * up, COUNTER_Z - 0.01])
                .pronate(20.0)
                .hand(wrist('r', 10.0 - 25.0 * up, 0.0)),
        ),
    )
}

/// Stirring: the right hand circles over the pot, the left steadies its handle.
fn stir_pose(p: f64) -> PoseSpec {
    let a = p * TAU * 2.0;
    let body = at_counter(p, 20.0, |o| {
        o.head = [10.0, 3.0 * a.sin(), 0.0];
        o.shift = 0.3 * a.sin();
    });
    hands(
        &body,
        Some(
            L([-0.2, COUNTER_Y + 0.05, COUNTER_Z - 0.04])
                .pronate(30.0)
                .hand(wrist('l', 30.0, 0.0)),
        ),
        Some(
            R([
                0.04 + 0.07 * a.cos(),
                COUNTER_Y + 0.13,
                COUNTER_Z + 0.06 * a.sin(),
            ])
            .pronate(30.0)
            .hand(wrist('r', 30.0, 0.0)),
        ),
    )
}

/// Turning food on the grill with a turner: the right hand slides the blade in under a sausage, lifts it, turns it
/// over with a roll of the forearm and lays it down, then settles; the left rests by the grill.
fn flip_pose(p: f64) -> PoseSpec {
    let slide = bump(p, 0.12, 0.7, 0.14);
    let lift = bump(p, 0.32, 0.62, 0.1);
    let roll = bump(p, 0.4, 0.6, 0.08);
    let body = at_counter(p, 26.0, |o| {
        o.head = [16.0, -3.0, 0.0];
        o.sink = 0.02 + 0.01 * slide;
    });
    hands(
        &body,
        Some(L([-0.2, COUNTER_Y - 0.05, COUNTER_Z - 0.06]).pronate(75.0)),
        Some(
            R([
                0.13 - 0.02 * slide,
                COUNTER_Y - 0.08 + 0.07 * lift,
                COUNTER_Z - 0.02 + 0.06 * slide,
            ])
            .pronate(15.0 + 75.0 * roll)
            .hand(wrist('r', 5.0 - 15.0 * lift, 0.0)),
        ),
    )
}

/// Carrying something in both hands in front: a plate or a pot at the waist.
fn carry_pose(p: f64) -> PoseSpec {
    let bob = 0.008 * (p * TAU * 2.0).cos();
    let body = stand(StandOptions {
        breath: p,
        lean: -2.0,
        head: [6.0, 0.0, 0.0],
        ..Default::default()
    });
    hands(
        &body,
        Some(
            L([-0.16, 1.05 + bob, 0.27])
                .pole([-0.5, -1.0, -0.3])
                .pronate(-10.0)
                .hand(wrist('l', 20.0, 0.0)),
        ),
        Some(
            R([0.16, 1.05 + bob, 0.27])
                .pole([0.5, -1.0, -0.3])
                .pronate(-10.0)
                .hand(wrist('r', 20.0, 0.0)),
        ),
    )
}

/// Putting a dish down on a table: bent over it, knees giving a little, the dish held in both hands just over a
/// 0.75 m top in front, until it's let go.
const TABLE_Y: f64 = 0.8;
fn set_down_pose(p: f64) -> PoseSpec {
    let bob = 0.006 * (p * TAU).sin();
    let body = stand(StandOptions {
        breath: p,
        lean: 32.0,
        fwd: 0.06,
        sink: 0.05 + 0.004 * (p * TAU).sin(),
        head: [14.0, 0.0, 0.0],
        ..Default::default()
    });
    hands(
        &body,
        Some(
            L([-0.16, TABLE_Y + bob, 0.42])
                .pole([-0.5, -1.0, -0.3])
                .pronate(-10.0)
                .hand(wrist('l', 20.0, 0.0)),
        ),
        Some(
            R([0.16, TABLE_Y + bob, 0.42])
                .pole([0.5, -1.0, -0.3])
                .pronate(-10.0)
                .hand(wrist('r', 20.0, 0.0)),
        ),
    )
}

/// Scraping a dish into a pedal bin: bent over the open bin, the dish held over it in both hands and tipped, tapped
/// down twice a round to knock the food off.
fn scrape_pose(p: f64) -> PoseSpec {
    let tap = bump(p, 0.2, 0.32, 0.06) + bump(p, 0.62, 0.74, 0.06);
    let body = stand(StandOptions {
        breath: p,
        lean: 26.0 + 5.0 * tap,
        fwd: 0.05,
        sink: 0.03,
        head: [18.0, 0.0, 0.0],
        ..Default::default()
    });
    let y = 0.84 - 0.05 * tap;
    hands(
        &body,
        Some(
            L([-0.11, y, 0.46])
                .pole([-0.5, -1.0, -0.3])
                .pronate(-5.0)
                .hand(wrist('l', 25.0 + 20.0 * tap, 0.0)),
        ),
        Some(
            R([0.11, y - 0.02, 0.46])
                .pole([0.5, -1.0, -0.3])
                .pronate(-5.0)
                .hand(wrist('r', 25.0 + 20.0 * tap, 0.0)),
        ),
    )
}

/// Carrying something in the right hand: forearm forward, the left arm swings at the walk's pace.
fn carry_one_pose(p: f64) -> PoseSpec {
    let swing = -(TAU * (p - 0.05)).cos();
    let body = stand(StandOptions {
        breath: p,
        ..Default::default()
    });
    let at = [0.2, 1.0 + 0.006 * (p * TAU * 2.0).cos(), 0.26];
    let r = arm_ik(
        'r',
        at,
        &body,
        super::ik::ArmOptions::new()
            .pole([0.4, -1.0, -0.5])
            .pronate(20.0)
            .hand(wrist('r', 10.0, 0.0)),
    );
    spread!(
        body.clone(),
        hang_arms(3.0 + 14.0 * swing, 7.0, 16.0 + 12.0 * swing.max(0.0)),
        r
    )
}

/// Mopping or vacuuming: a handle held at the right side, pushed out and drawn back twice, the weight rocking with it.
fn push_pose(p: f64) -> PoseSpec {
    let s = (p * TAU * 2.0 - 0.5).sin();
    let out = 0.5 + 0.5 * s;
    let body = stand(StandOptions {
        breath: p,
        lean: 10.0 + 8.0 * out,
        fwd: 0.02 + 0.05 * out,
        sink: 0.03,
        shift: 0.3 - 0.2 * out,
        twist: -10.0 + 4.0 * s,
        head: [16.0, 8.0, 0.0],
        feet: [0.0, 0.0, 0.12],
        foot_r: Some([0.0, 0.0, -0.1]),
        ..Default::default()
    });
    hands(
        &body,
        Some(
            L([-0.02 + 0.03 * out, 1.18 - 0.05 * out, 0.22 + 0.12 * out])
                .pole([-0.6, -1.0, -0.2])
                .pronate(80.0)
                .hand(wrist('l', 25.0, 0.0)),
        ),
        Some(
            R([0.17, 0.98 - 0.08 * out, 0.26 + 0.2 * out])
                .pole([0.6, -1.0, -0.4])
                .pronate(0.0)
                .hand(wrist('r', 25.0, 0.0)),
        ),
    )
}

/// Leaning on a rail (the telescope): forearms on it, the weight on one leg, looking out.
fn rail_pose(p: f64) -> PoseSpec {
    let body = stand(StandOptions {
        breath: p,
        lean: 22.0,
        fwd: 0.06,
        sink: 0.02,
        shift: -0.7 + 0.1 * (p * TAU).sin(),
        head: [-16.0, 8.0 * (p * TAU + 1.0).sin(), 2.0],
        foot_r: Some([0.02, 0.0, -0.08]),
        ..Default::default()
    });
    hands(
        &body,
        Some(
            L([-0.13, 1.08, 0.42])
                .pole([-0.6, -1.0, 0.0])
                .pronate(80.0)
                .hand(wrist('l', 10.0, 0.0)),
        ),
        Some(
            R([0.1, 1.08, 0.44])
                .pole([0.6, -1.0, 0.0])
                .pronate(80.0)
                .hand(wrist('r', 10.0, 0.0)),
        ),
    )
}

/// Squatting to the floor with the feet planted: hips back and down, chest forward, hands low.
fn squat(depth: f64, reach: f64, t: f64) -> PoseSpec {
    let k = 1.0f64.min(depth / 0.3);
    let body = stand(StandOptions {
        breath: t,
        sink: depth,
        fwd: -0.14 * depth / 0.35,
        lean: 45.0 * k,
        head: [-12.0 * k, 0.0, 0.0],
        ..Default::default()
    });
    let y = 0.9 - (0.9 - 0.16) * reach;
    hands(
        &body,
        Some(
            L([-0.13, y, 0.18 + 0.18 * reach])
                .pole([-0.5, -0.4, -0.9])
                .pronate(20.0)
                .hand(wrist('l', 10.0, 0.0)),
        ),
        Some(
            R([0.13, y, 0.18 + 0.18 * reach])
                .pole([0.5, -0.4, -0.9])
                .pronate(20.0)
                .hand(wrist('r', 10.0, 0.0)),
        ),
    )
}

pub fn work_clips() -> Vec<ClipDef> {
    let rest = || spread!(stand(StandOptions::default()), hang_arms_default());
    let reach = |t: f64, rx: f64, ry: f64, rz: f64, lean: f64, left: Option<Vec3>| {
        let body = at_counter(t, lean, |o| {
            o.head = [12.0, -4.0, 0.0];
            o.twist = -4.0;
        });
        hands(&body, left.map(L), Some(R([rx, ry, rz]).pronate(60.0)))
    };
    vec![
        // Reaching to use something on a counter: a small draw back, the reach, two hands at work, back.
        clip(
            "interact",
            ClipOptions::new(60.0 / 30.0, false),
            vec![
                key(0.0, rest),
                key(0.1, || {
                    spread!(
                        stand(StandOptions {
                            lean: -2.0,
                            head: [4.0, 0.0, 0.0],
                            ..Default::default()
                        }),
                        hang_arms(-2.0, 7.0, 20.0)
                    )
                }),
                key(0.3, move || {
                    reach(0.3, 0.14, COUNTER_Y + 0.04, COUNTER_Z + 0.04, 24.0, None)
                }),
                key(0.42, move || {
                    reach(
                        0.42,
                        0.12,
                        COUNTER_Y + 0.01,
                        COUNTER_Z + 0.02,
                        23.0,
                        Some([-0.12, COUNTER_Y + 0.03, COUNTER_Z]),
                    )
                }),
                key(0.55, move || {
                    reach(
                        0.55,
                        0.06,
                        COUNTER_Y + 0.03,
                        COUNTER_Z + 0.05,
                        24.0,
                        Some([-0.08, COUNTER_Y + 0.01, COUNTER_Z + 0.03]),
                    )
                }),
                key(0.68, move || {
                    reach(
                        0.68,
                        0.1,
                        COUNTER_Y + 0.05,
                        COUNTER_Z,
                        22.0,
                        Some([-0.13, COUNTER_Y + 0.02, COUNTER_Z + 0.01]),
                    )
                }),
                key(0.85, || {
                    spread!(
                        stand(StandOptions {
                            lean: 3.0,
                            head: [6.0, 0.0, 0.0],
                            ..Default::default()
                        }),
                        hang_arms(8.0, 7.0, 30.0)
                    )
                }),
                key(1.0, rest),
            ],
        ),
        // Squat and grab: down over the planted feet, both hands to the floor, up again holding it.
        clip(
            "pickUp",
            ClipOptions::new(26.0 / 30.0, false),
            vec![
                key(0.0, rest),
                key(0.14, || squat(0.04, 0.05, 0.14)),
                key(0.46, || squat(0.36, 1.0, 0.46)),
                key(0.56, || squat(0.37, 1.02, 0.56)),
                key(0.85, || squat(0.04, 0.12, 0.85)).out(),
                key(1.0, || {
                    let body = stand(StandOptions::default());
                    hands(
                        &body,
                        Some(L([-0.15, 1.02, 0.25]).pronate(0.0)),
                        Some(R([0.15, 1.02, 0.25]).pronate(0.0)),
                    )
                }),
            ],
        ),
        cycle("spell", ClipOptions::new(63.0 / 30.0, true), counter_pose),
        cycle("push", ClipOptions::new(80.0 / 30.0, true), push_pose),
        cycle("rail", ClipOptions::new(2.5, true), rail_pose),
        cycle("chop", ClipOptions::new(1.6, true), chop_pose),
        cycle("stir", ClipOptions::new(2.0, true), stir_pose),
        cycle("flip", ClipOptions::new(2.0, true), flip_pose),
        cycle("carry", ClipOptions::new(1.1, true), carry_pose),
        cycle("carryOne", ClipOptions::new(1.1, true), carry_one_pose),
        cycle("setDown", ClipOptions::new(2.4, true), set_down_pose),
        cycle("scrape", ClipOptions::new(1.8, true), scrape_pose),
    ]
}
