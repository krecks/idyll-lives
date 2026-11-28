//! Gardening: watering, harvesting, picking herbs from a planter, planting, kneeling to weed, crouching to smell
//! flowers: a port of characters/clips/garden.ts (S-03). Feet stay planted (leg IK); hands are placed by arm IK at
//! the plants and the soil in front.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, clip, cycle, key};
use super::idle::{ArmAt, StandOptions, TAU, bump, hang_arms, hang_arms_default, stand};
use super::ik::{ArmOptions, LegOptions, arm_ik, foot_ik, wrist};
use crate::spread;

/// An arm's place and its IK options.
pub fn hand(at: Vec3, pronate: f64, hand: crate::characters::clips::dsl::Rot) -> ArmAt {
    ArmAt {
        at,
        opts: ArmOptions::new().pronate(pronate).hand(hand),
    }
}

pub fn hands(body: &PoseSpec, l: Option<ArmAt>, r: Option<ArmAt>) -> PoseSpec {
    let mut out = body.clone();
    if let Some(mut l) = l {
        l.opts.pole = l.opts.pole.or(Some([-0.5, -0.8, -0.5]));
        out = out.merge(arm_ik('l', l.at, body, l.opts));
    }
    if let Some(mut r) = r {
        r.opts.pole = r.opts.pole.or(Some([0.5, -0.8, -0.5]));
        out = out.merge(arm_ik('r', r.at, body, r.opts));
    }
    out
}

/// Down on the haunches: the pelvis `depth` m down (and back to stay over the feet), the heels flat as long as the
/// shins allow, the back leaning `lean` degrees.
fn crouch_body(depth: f64, lean: f64, t: f64, head: Vec3, shift: f64) -> PoseSpec {
    let k = 1.0f64.min(depth / 0.45);
    stand(StandOptions {
        breath: t,
        sink: depth,
        fwd: -0.1 * k,
        lean,
        shift,
        head,
        feet: [-0.03 * k, 0.0, 0.02 * k],
        ..Default::default()
    })
}

/// Watering: the can held out in the right hand, tipped to pour and swept slowly along the bed, the left arm loose.
fn water_pose(p: f64) -> PoseSpec {
    let sweep = (p * TAU).sin();
    let pour = 0.5 + 0.5 * (p * TAU * 2.0).cos();
    let body = stand(StandOptions {
        breath: p * 2.0,
        lean: 10.0,
        shift: -0.3 + 0.3 * sweep,
        twist: -8.0 * sweep,
        head: [24.0, -10.0 * sweep, 0.0],
        ..Default::default()
    });
    let r = arm_ik(
        'r',
        [0.2 - 0.07 * sweep, 1.0 + 0.03 * pour, 0.4],
        &body,
        ArmOptions::new()
            .pole([0.6, -1.0, -0.3])
            .pronate(0.0)
            .hand(wrist('r', 10.0 + 25.0 * pour, 0.0)),
    );
    spread!(body, hang_arms(6.0, 9.0, 18.0), r)
}

/// Harvesting: bent over the plant, the right hand picks with a twist, the left holds the gathered crop at the hip.
fn harvest_pose(p: f64) -> PoseSpec {
    let pick = bump(p, 0.08, 0.62, 0.16);
    let twist = bump(p, 0.3, 0.46, 0.06);
    let body = stand(StandOptions {
        breath: p,
        lean: 22.0 + 10.0 * pick,
        sink: 0.04 + 0.04 * pick,
        fwd: -0.02,
        shift: 0.3 - 0.2 * pick,
        twist: 6.0 * pick - 4.0,
        head: [14.0 + 6.0 * pick, -6.0 * pick, 0.0],
        ..Default::default()
    });
    let reach = [
        0.16 - 0.05 * pick,
        0.8 - 0.12 * pick + 0.03 * twist,
        0.3 + 0.16 * pick,
    ];
    hands(
        &body,
        Some(hand([-0.12, 0.96, 0.2], -30.0, wrist('l', 30.0, 0.0))),
        Some(hand(
            reach,
            30.0 + 50.0 * twist,
            wrist('r', 20.0 - 10.0 * pick + 25.0 * twist, 0.0),
        )),
    )
}

/// Picking herbs from a waist-high planter: leaning in over it, the left hand steadying the plant, the right
/// pinching off a sprig and drawing it up, twice a loop.
fn pick_pose(p: f64) -> PoseSpec {
    let n = (p * 2.0) % 1.0;
    let pinch = bump(n, 0.08, 0.5, 0.14);
    let draw = bump(n, 0.42, 0.88, 0.14);
    let body = stand(StandOptions {
        breath: p,
        lean: 24.0 + 4.0 * pinch,
        sink: 0.015,
        fwd: 0.04,
        shift: -0.25,
        twist: 5.0,
        head: [18.0 + 4.0 * pinch, 6.0, 0.0],
        ..Default::default()
    });
    hands(
        &body,
        Some(hand([-0.2, 0.88, 0.46], 70.0, wrist('l', 5.0, 0.0))),
        Some(hand(
            [
                -0.08 + 0.02 * draw,
                0.86 - 0.03 * pinch + 0.09 * draw,
                0.5 - 0.06 * draw,
            ],
            40.0 + 30.0 * pinch,
            wrist('r', 10.0 + 15.0 * draw, 0.0),
        )),
    )
}

/// Kneeling on both knees, sitting back a little; hands pull weeds in turn and toss them aside.
pub fn kneel_body(t: f64, lean: f64, twist: f64, head: Vec3) -> PoseSpec {
    let body = PoseSpec::new()
        .with_move([0.0, -0.455 + 0.004 * (t * TAU * 3.0).sin(), -0.01])
        .with("pelvis", [8.0, 0.0, 0.0])
        .with("spine_01", [lean * 0.4, twist * 0.25, 0.0])
        .with("spine_02", [lean * 0.35, twist * 0.35, 0.0])
        .with("spine_03", [lean * 0.25, twist * 0.4, 0.0])
        .with("neck_01", [head[0] * 0.3 - lean * 0.2, head[1] * 0.35, 0.0])
        .with(
            "Head",
            [
                head[0] * 0.7 - lean * 0.3,
                head[1] * 0.65 - twist * 0.5,
                head[2],
            ],
        );
    // Knees on the ground ahead of the hips, shins flat behind, the feet on their tops.
    let leg = |side: char| {
        foot_ik(
            side,
            [if side == 'l' { -0.02 } else { 0.02 }, -0.03, -0.27],
            &body,
            LegOptions {
                pole: Some([0.0, -1.0, 0.6]),
                foot: Some([168.0, if side == 'l' { -8.0 } else { 8.0 }, 0.0]),
                wide: None,
            },
        )
    };
    spread!(body.clone(), leg('l'), leg('r'))
}

/// Kneeling at the soil (`up` m above the ground, `ahead` m ahead of the feet; leaning `lean` degrees): three pulls
/// per loop, left, right, both; each reaches, grips, pulls back and tosses to the side.
fn kneel_pose(up: f64, ahead: f64, lean: f64) -> impl Fn(f64) -> PoseSpec {
    move |p: f64| {
        let n = (p * 3.0) % 1.0;
        let which = (p * 3.0).floor();
        let reach = bump(n, 0.0, 0.55, 0.2);
        let yank = bump(n, 0.4, 0.75, 0.12);
        let toss = bump(n, 0.62, 1.0, 0.15);
        let side = if which == 0.0 {
            -1.0
        } else if which == 1.0 {
            1.0
        } else {
            0.0
        };
        let body = kneel_body(
            p,
            lean + 12.0 * reach - 10.0 * yank,
            8.0 * side * reach + 14.0 * side * toss,
            [8.0 + 4.0 * reach, 10.0 * side * toss, 0.0],
        );
        let soil = |sx: f64| {
            [
                0.12 * sx + 0.05 * side,
                up + 0.14 * yank,
                ahead + 0.06 * reach - 0.12 * yank,
            ]
        };
        // (Each pull's hands go from their rest and back to it, so one pull runs into the next smoothly.)
        let work = |s: char| {
            (if side == 0.0 || (if s == 'l' { side < 0.0 } else { side > 0.0 }) {
                1.0
            } else {
                0.25
            }) * bump(n, 0.0, 1.0, 0.12)
        };
        let at = |s: char| -> Vec3 {
            let sx = if s == 'l' { -1.0 } else { 1.0 };
            let w = work(s);
            let rest_p = [0.17 * sx, 0.2 + up, 0.32];
            let goal = soil(sx);
            let toss_p = [0.35 * sx, 0.2 + up, 0.2];
            let a = [
                rest_p[0] + (goal[0] - rest_p[0]) * w,
                rest_p[1] + (goal[1] - rest_p[1]) * w,
                rest_p[2] + (goal[2] - rest_p[2]) * w,
            ];
            let tw = toss
                * w
                * if side == 0.0 || (sx < 0.0) == (side < 0.0) {
                    1.0
                } else {
                    0.0
                };
            [
                a[0] + (toss_p[0] - a[0]) * tw,
                a[1] + (toss_p[1] - a[1]) * tw,
                a[2] + (toss_p[2] - a[2]) * tw,
            ]
        };
        hands(
            &body,
            Some(hand(at('l'), 60.0, wrist('l', 10.0 + 20.0 * yank, 0.0))),
            Some(hand(at('r'), 60.0, wrist('r', 10.0 + 20.0 * yank, 0.0))),
        )
    }
}

/// Smelling the flowers in a raised bed: knelt up against its box, the left hand on its rim, leaning in over it with
/// a bloom cupped in the right hand and drawn up to the face for slow, deep sniffs.
fn smell_bed_pose(p: f64) -> PoseSpec {
    let sniff = bump(p, 0.2, 0.62, 0.15);
    let sway = (p * TAU).sin();
    let body = kneel_body(
        p,
        44.0 + 10.0 * sniff,
        4.0 * sway,
        [40.0 + 14.0 * sniff, 5.0 * sway, 4.0 * sniff],
    );
    hands(
        &body,
        Some(hand([-0.2, 0.27, 0.34], 80.0, wrist('l', 10.0, 0.0))),
        Some(hand(
            [0.06, 0.44 + 0.06 * sniff, 0.5 - 0.06 * sniff],
            20.0,
            wrist('r', 25.0, 0.0),
        )),
    )
}

/// Crouching low to smell a flower: on the haunches, forearms on the knees, the head leaning in for slow deep sniffs.
fn crouch_pose(p: f64) -> PoseSpec {
    let sniff = bump(p, 0.2, 0.6, 0.15);
    let body = crouch_body(
        0.42,
        30.0 + 8.0 * sniff,
        p,
        [10.0 + 10.0 * sniff, 4.0 * (p * TAU).sin(), 6.0 * sniff],
        0.0,
    );
    hands(
        &body,
        Some(hand([-0.15, 0.6, 0.36], 40.0, wrist('l', 20.0, 0.0))),
        Some(hand(
            [0.12, 0.62 + 0.04 * sniff, 0.4 + 0.04 * sniff],
            30.0,
            wrist('r', 20.0, 0.0),
        )),
    )
}

/// Planting: crouch, dig two scoops with the right hand, set the seedling in with both hands, press the soil, stand.
fn plant_key(t: f64, depth: f64, l: Vec3, r: Vec3, lean: f64, head: Vec3) -> PoseSpec {
    let body = crouch_body(depth, lean, t, head, 0.0);
    hands(
        &body,
        Some(hand(l, 70.0, wrist('l', 10.0, 0.0))),
        Some(hand(r, 70.0, wrist('r', 20.0, 0.0))),
    )
}

pub fn garden_clips() -> Vec<ClipDef> {
    let rest = || spread!(stand(StandOptions::default()), hang_arms_default());
    let knee = |sx: f64| [0.15 * sx, 0.55, 0.3];
    let pk = |t: f64, depth: f64, l: Vec3, r: Vec3, lean: f64, head: Vec3| {
        key(t, move || plant_key(t, depth, l, r, lean, head))
    };
    vec![
        cycle("water", ClipOptions::new(114.0 / 30.0, true), water_pose),
        cycle("harvest", ClipOptions::new(2.5, true), harvest_pose),
        cycle("pick", ClipOptions::new(3.0, true), pick_pose),
        clip(
            "plant",
            ClipOptions::new(83.0 / 30.0, false),
            vec![
                key(0.0, rest),
                pk(0.14, 0.42, knee(-1.0), knee(1.0), 30.0, [16.0, 0.0, 0.0]),
                pk(
                    0.24,
                    0.44,
                    knee(-1.0),
                    [0.1, 0.1, 0.42],
                    34.0,
                    [16.0, 0.0, 0.0],
                ),
                pk(
                    0.32,
                    0.44,
                    knee(-1.0),
                    [0.12, 0.2, 0.32],
                    32.0,
                    [16.0, 0.0, 0.0],
                ),
                pk(
                    0.4,
                    0.44,
                    knee(-1.0),
                    [0.08, 0.1, 0.43],
                    34.0,
                    [16.0, 0.0, 0.0],
                ),
                pk(
                    0.48,
                    0.44,
                    knee(-1.0),
                    [0.13, 0.22, 0.3],
                    32.0,
                    [16.0, 0.0, 0.0],
                ),
                pk(
                    0.58,
                    0.45,
                    [-0.05, 0.14, 0.42],
                    [0.05, 0.14, 0.42],
                    38.0,
                    [20.0, 0.0, 0.0],
                ),
                pk(
                    0.68,
                    0.46,
                    [-0.07, 0.09, 0.4],
                    [0.07, 0.09, 0.4],
                    40.0,
                    [22.0, 0.0, 0.0],
                ),
                pk(
                    0.76,
                    0.45,
                    [-0.07, 0.12, 0.4],
                    [0.07, 0.12, 0.4],
                    38.0,
                    [18.0, 0.0, 0.0],
                ),
                pk(0.84, 0.42, knee(-1.0), knee(1.0), 28.0, [6.0, 0.0, 0.0]),
                key(1.0, rest),
            ],
        ),
        cycle(
            "kneel",
            ClipOptions::new(156.0 / 30.0, true),
            kneel_pose(0.1, 0.44, 40.0),
        ),
        // (The raised flower bed: its rim 0.245 m up a hand's breadth ahead of the knees, the soil just under it.)
        cycle(
            "kneelBed",
            ClipOptions::new(156.0 / 30.0, true),
            kneel_pose(0.27, 0.46, 28.0),
        ),
        cycle("crouch", ClipOptions::new(88.0 / 30.0, true), crouch_pose),
        cycle("smellBed", ClipOptions::new(3.6, true), smell_bed_pose),
    ]
}
