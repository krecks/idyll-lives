//! Sitting: the seated loop, talking and desk work seated, sitting down and standing up, eating (also the seated
//! upper-body layer), a sip from a cup, and sitting cross-legged on the floor: a port of characters/clips/seated.ts
//! (S-03). The seated pelvis sits where a 0.45 m seat puts it on the reference body (`seatDrop` above the seat),
//! back from the standing place so a resident stands in front of the seat and sits back onto it.

use super::dsl::{
    ClipDef, ClipOptions, PoseSpec, Vec3, clip, cycle, key, key_pose, mix, reference,
};
use super::idle::{StandOptions, TAU, breathe, bump, hang_arms, hang_arms_default, stand};
use super::ik::{
    ArmOptions, LegOptions, add_v, arm_ik, axis_angle, foot_ik, lerp_v, mul, on_body, point_on,
    sub, to_euler, world, wrist,
};
use crate::spread;

/// Pelvis offset when seated (reference skeleton), and the left foot's offset from its rest place.
pub const SEAT_MOVE: Vec3 = [0.0, -0.348, -0.19];
const SEAT_FEET: Vec3 = [-0.02, 0.0, 0.25];

#[derive(Clone, Copy, Default)]
pub struct SeatOptions {
    pub breath: f64,
    pub depth: Option<f64>,
    /// Back bent forward (deg) and turned (deg, + to the left); the head's own nod / turn / tilt.
    pub lean: f64,
    pub twist: f64,
    pub head: Vec3,
    /// Pelvis offset (default seated) and the feet's offset (default seated).
    pub move_: Option<Vec3>,
    pub feet: Option<Vec3>,
    /// Pelvis tilt (deg, + forward; default -6).
    pub tilt: Option<f64>,
}

/// The seated body: pelvis on the seat, back upright, feet on the floor (leg IK).
pub fn seated_body(o: SeatOptions) -> PoseSpec {
    let b = breathe(o.breath, o.depth.unwrap_or(0.8));
    let (lean, twist, head) = (o.lean, o.twist, o.head);
    let m = o.move_.unwrap_or(SEAT_MOVE);
    let tilt = o.tilt.unwrap_or(-6.0);
    let bx = |k: &str| b.get(k).map_or(0.0, |v| v[0]);
    let body = PoseSpec::new()
        .with_move([m[0], m[1] + b.mv.map_or(0.0, |v| v[1]), m[2]])
        .with("pelvis", [tilt, 0.0, 0.0])
        .with("spine_01", [-tilt * 0.7 + lean * 0.4, twist * 0.2, 0.0])
        .with(
            "spine_02",
            [
                -tilt * 0.3 + lean * 0.35 + bx("spine_02"),
                twist * 0.35,
                0.0,
            ],
        )
        .with(
            "spine_03",
            [lean * 0.25 + bx("spine_03"), twist * 0.45, 0.0],
        )
        .with_opt("clavicle_l", b.get("clavicle"))
        .with(
            "clavicle_r",
            [0.0, 0.0, -b.get("clavicle").map_or(0.0, |v| v[2])],
        )
        .with(
            "neck_01",
            [
                -lean * 0.3 + bx("neck_01") + head[0] * 0.3,
                -twist * 0.3 + head[1] * 0.35,
                head[2] * 0.3,
            ],
        )
        .with(
            "Head",
            [
                -lean * 0.3 + bx("Head") + head[0] * 0.7,
                -twist * 0.5 + head[1] * 0.65,
                head[2] * 0.7,
            ],
        );
    let f = o.feet.unwrap_or(SEAT_FEET);
    let l = foot_ik('l', f, &body, LegOptions::foot([0.0, -6.0, 0.0]));
    let r = foot_ik(
        'r',
        [-f[0], f[1], f[2]],
        &body,
        LegOptions::foot([0.0, 6.0, 0.0]),
    );
    spread!(body.clone(), l, r)
}

/// Hands resting on the thighs, palms down.
fn lap(body: &PoseSpec, dl: Vec3, dr: Vec3) -> PoseSpec {
    arm_ik(
        'l',
        [-0.13 + dl[0], 0.665 + dl[1], 0.04 + dl[2]],
        body,
        ArmOptions::new()
            .palm()
            .pole([-0.3, -0.5, -1.0])
            .pronate(80.0)
            .hand(wrist('l', 10.0, 0.0)),
    )
    .merge(arm_ik(
        'r',
        [0.13 + dr[0], 0.665 + dr[1], 0.04 + dr[2]],
        body,
        ArmOptions::new()
            .palm()
            .pole([0.3, -0.5, -1.0])
            .pronate(80.0)
            .hand(wrist('r', 10.0, 0.0)),
    ))
}

fn sit_pose(p: f64) -> PoseSpec {
    let body = seated_body(SeatOptions {
        breath: p,
        depth: Some(1.0),
        head: [2.0 * (p * TAU + 1.0).sin(), 4.0 * (p * TAU).sin(), 0.0],
        ..Default::default()
    });
    let s = 0.004 * (p * TAU).sin();
    spread!(body.clone(), lap(&body, [0.0, s, 0.0], [0.0, s, 0.0]))
}

/// Seated talk: the hands lift off the thighs into gestures in turn, the back and head follow.
fn sit_talk_pose(p: f64) -> PoseSpec {
    let g1 = bump(p, 0.04, 0.36, 0.1);
    let g2 = bump(p, 0.38, 0.66, 0.1);
    let g3 = bump(p, 0.68, 0.98, 0.1);
    let beat = (p * TAU * 6.0).sin();
    let body = seated_body(SeatOptions {
        breath: p,
        lean: 3.0 + 3.0 * g2,
        twist: 5.0 * g1 - 5.0 * g3,
        head: [
            3.0 * g2 + 2.0 * beat.max(0.0) * (g1 + g3),
            5.0 * g3 - 6.0 * g1,
            3.0 * g1 - 3.0 * g3,
        ],
        ..Default::default()
    });
    let mut out = spread!(body.clone(), lap(&body, [0.0; 3], [0.0; 3]));
    let mix_arm = |side: char, at: Vec3, pron: f64, w: f64| -> PoseSpec {
        if w <= 0.001 {
            return PoseSpec::new();
        }
        let rest = if side == 'l' {
            [-0.13, 0.665, 0.04]
        } else {
            [0.13, 0.665, 0.04]
        };
        let t = [
            rest[0] + (at[0] - rest[0]) * w,
            rest[1] + (at[1] - rest[1]) * w,
            rest[2] + (at[2] - rest[2]) * w,
        ];
        arm_ik(
            side,
            t,
            &body,
            ArmOptions::new()
                .palm()
                .pole([if side == 'l' { -0.4 } else { 0.4 }, -0.6, -0.7])
                .pronate(80.0 + (pron - 80.0) * w)
                .hand(wrist(side, 10.0 - 25.0 * w, 0.0)),
        )
    };
    out.assign(mix_arm(
        'r',
        [
            0.24 + 0.02 * (p * TAU * 3.0).sin(),
            0.84 + 0.02 * beat * g1,
            0.2,
        ],
        -60.0,
        g1,
    ));
    out.assign(mix_arm(
        'l',
        [-0.14 - 0.03 * (p * TAU * 3.0).sin(), 0.86, 0.22],
        -40.0,
        g2,
    ));
    out.assign(mix_arm(
        'r',
        [0.14 + 0.03 * (p * TAU * 3.0).sin(), 0.86, 0.22],
        -40.0,
        g2 * (1.0 - g1),
    ));
    out.assign(mix_arm(
        'l',
        [-0.2, 0.86 + 0.03 * beat * g3, 0.22],
        10.0,
        g3,
    ));
    out
}

/// Forearms on a desk at 0.72 m, fingers busy on keys: small alternating hand bobs, an occasional look down. The
/// hands `z` m ahead of the standing place and `y` m high, leaning in `lean` degrees.
fn desk_pose(p: f64, z: f64, y: f64, lean: f64) -> PoseSpec {
    let glance = bump(p, 0.55, 0.9, 0.12);
    let body = seated_body(SeatOptions {
        breath: p,
        depth: Some(0.6),
        lean,
        head: [4.0 + 8.0 * glance, 3.0 * (p * TAU).sin(), 0.0],
        tilt: Some(-2.0),
        ..Default::default()
    });
    let tap = |k: f64| 0.006 * (p * TAU * 5.0 + k).sin().max(0.0);
    let l = arm_ik(
        'l',
        [-0.15 + 0.01 * (p * TAU).sin(), y + tap(0.0), z],
        &body,
        ArmOptions::new()
            .pole([-0.5, -1.0, -0.4])
            .pronate(85.0)
            .hand(wrist('l', -8.0 + 8.0 * (p * TAU * 5.0).sin(), 0.0)),
    );
    let r = arm_ik(
        'r',
        [0.15 + 0.012 * (p * TAU + 2.0).sin(), y + tap(2.4), z],
        &body,
        ArmOptions::new()
            .pole([0.5, -1.0, -0.4])
            .pronate(85.0)
            .hand(wrist('r', -8.0 + 8.0 * (p * TAU * 5.0 + 2.4).sin(), 0.0)),
    );
    spread!(body.clone(), l, r)
}

/// At a shallow desk with its chair built in close: the hands nearer and a little higher.
fn near_desk_pose(p: f64) -> PoseSpec {
    desk_pose(p, 0.11, 0.78, 8.0)
}

/// At a table further off than the chair could be pulled in to: the hands further out, leaning in more.
fn far_desk_pose(p: f64) -> PoseSpec {
    desk_pose(p, 0.43, 0.77, 22.0)
}

/// Standing in front of the seat (the start of sitDown, the end of standUp).
fn standing() -> PoseSpec {
    spread!(stand(StandOptions::default()), hang_arms_default())
}

/// Halfway down or up: hips back and low over the feet, chest well forward, arms forward for balance.
fn crouch_over(move_: Vec3, lean: f64, feet: Vec3, reach: f64) -> PoseSpec {
    let body = seated_body(SeatOptions {
        move_: Some(move_),
        feet: Some(feet),
        lean,
        tilt: Some(lean * 0.45),
        head: [-lean * 0.45, 0.0, 0.0],
        ..Default::default()
    });
    let l = arm_ik(
        'l',
        [-0.16, 0.72 + reach * 0.3, 0.2 + reach],
        &body,
        ArmOptions::new()
            .pole([-0.4, -0.7, -0.6])
            .pronate(70.0)
            .hand(wrist('l', 10.0, 0.0)),
    );
    let r = arm_ik(
        'r',
        [0.16, 0.72 + reach * 0.3, 0.2 + reach],
        &body,
        ArmOptions::new()
            .pole([0.4, -0.7, -0.6])
            .pronate(70.0)
            .hand(wrist('r', 10.0, 0.0)),
    );
    spread!(body.clone(), l, r)
}

fn seated() -> PoseSpec {
    sit_pose(0.0)
}

// --- on the floor -----------------------------------------------------------------------------------------

/// Sitting on the floor, in two ways (`FLOOR_SITS`), each with its sitting down and getting up: `Floor`
/// (cross-legged on a floor cushion) and `Ground` (against a tree's trunk, the legs out long and crossed at the ankles).
#[derive(Clone, Copy)]
pub struct FloorSit {
    pub name: &'static str,
    /// The seat height each is made for (m).
    pub seat: f64,
    /// Where the ankles go (m from the pelvis joint across and ahead, and up from the floor).
    pub leg_l: Vec3,
    pub leg_r: Vec3,
    /// Where the knees point and how the feet turn (`sx`: -1 for the left).
    pub pole: fn(f64) -> Vec3,
    pub foot: fn(f64, f64) -> Vec3,
    pub tilt: f64,
    pub lean: f64,
    /// The left hand: across from the pelvis joint, up from the floor, ahead (m; the right mirrors it).
    pub hands: Vec3,
}

fn floor_pole(sx: f64) -> Vec3 {
    [sx, -0.1, 0.6]
}
fn floor_foot(sx: f64, k: f64) -> Vec3 {
    to_euler(&mul(
        &axis_angle([0.0, 1.0, 0.0], -50.0 * sx * k),
        &axis_angle([0.0, 0.0, 1.0], -95.0 * sx * k),
    ))
}
fn ground_pole(sx: f64) -> Vec3 {
    [0.1 * sx, 1.0, 0.3]
}
fn ground_foot(sx: f64, k: f64) -> Vec3 {
    to_euler(&mul(
        &axis_angle([0.0, 1.0, 0.0], 14.0 * sx * k),
        &axis_angle([1.0, 0.0, 0.0], -72.0 * k),
    ))
}

pub const FLOOR_SITS: [FloorSit; 2] = [
    FloorSit {
        name: "Floor",
        seat: 0.14,
        leg_l: [0.12, 0.09, 0.23],
        leg_r: [-0.12, 0.065, 0.13],
        pole: floor_pole,
        foot: floor_foot,
        tilt: -10.0,
        lean: 9.0,
        hands: [-0.24, 0.25, 0.25],
    },
    FloorSit {
        name: "Ground",
        seat: 0.0,
        leg_l: [0.03, 0.095, 0.74],
        leg_r: [-0.03, 0.07, 0.7],
        pole: ground_pole,
        foot: ground_foot,
        tilt: -14.0,
        lean: -12.0,
        hands: [-0.1, 0.24, 0.3],
    },
];

/// Its pelvis offset (as `SEAT_MOVE`).
fn floor_move(f: &FloorSit) -> Vec3 {
    [0.0, SEAT_MOVE[1] - (0.45 - f.seat), -0.1]
}

/// A point `at` from the pelvis joint across and ahead, `y` m above the floor, as an ankle offset of `foot_ik`.
fn ankle_at(body: &PoseSpec, side: char, at: Vec3) -> Vec3 {
    let p = world(body, "pelvis").1;
    sub(
        [p[0] + at[0], at[1], p[2] + at[2]],
        reference().joint(&format!("foot_{side}")),
    )
}

/// The legs on the floor: as `f` has them (`k` 1), or (0) the feet flat in front, the knees up, `ahead` m in front
/// of the pelvis, or between.
fn floor_legs(f: &FloorSit, body: &PoseSpec, k: f64, ahead: f64) -> PoseSpec {
    let mut legs = PoseSpec::new();
    for side in ['l', 'r'] {
        let sx = if side == 'l' { -1.0 } else { 1.0 };
        let up = [0.11 * sx, 0.08, ahead];
        let pole = lerp_v([0.15 * sx, 0.2, 1.0], (f.pole)(sx), k);
        let target = if side == 'l' { f.leg_l } else { f.leg_r };
        legs.assign(foot_ik(
            side,
            ankle_at(body, side, lerp_v(up, target, k)),
            body,
            LegOptions {
                pole: Some(pole),
                foot: Some((f.foot)(sx, k)),
                wide: None,
            },
        ));
    }
    legs
}

/// The hands where `f` rests them (`wide` 1), or in nearer and lower.
fn floor_hands(f: &FloorSit, body: &PoseSpec, wide: f64) -> PoseSpec {
    let p = world(body, "pelvis").1;
    let [x, y, z] = f.hands;
    let at = |sx: f64| {
        [
            p[0] + sx * (0.12 + (-x - 0.12) * wide),
            y - 0.05 * (1.0 - wide),
            p[2] + z,
        ]
    };
    arm_ik(
        'l',
        at(-1.0),
        body,
        ArmOptions::new()
            .palm()
            .pole([-0.6, -0.4, -0.7])
            .pronate(80.0)
            .hand(wrist('l', 15.0, 0.0)),
    )
    .merge(arm_ik(
        'r',
        at(1.0),
        body,
        ArmOptions::new()
            .palm()
            .pole([0.6, -0.4, -0.7])
            .pronate(80.0)
            .hand(wrist('r', 15.0, 0.0)),
    ))
}

/// Sitting on the floor as `f` does, breathing, the head moving a little.
fn floor_pose(f: &FloorSit, p: f64) -> PoseSpec {
    let body = seated_body(SeatOptions {
        breath: p,
        depth: Some(1.0),
        move_: Some(floor_move(f)),
        tilt: Some(f.tilt),
        lean: f.lean,
        head: [
            6.0 + 2.0 * (p * TAU + 1.0).sin(),
            4.0 * (p * TAU).sin(),
            0.0,
        ],
        ..Default::default()
    });
    spread!(
        body.clone(),
        floor_legs(f, &body, 1.0, 0.32),
        floor_hands(f, &body, 1.0)
    )
}

/// Down on the floor or up from it: the pelvis at `move_`, leaning `lean`, the legs as `f`'s by `k` (or flat,
/// `ahead`), a hand down on the floor.
fn floor_between(f: &FloorSit, move_: Vec3, lean: f64, k: f64, ahead: f64, hand: f64) -> PoseSpec {
    let body = seated_body(SeatOptions {
        move_: Some(move_),
        lean,
        tilt: Some(lean * 0.3 - 6.0),
        head: [-lean * 0.3, 0.0, 0.0],
        ..Default::default()
    });
    let p = world(&body, "pelvis").1;
    let reach = [
        p[0] + 0.24,
        0.04 + (1.0 - hand) * 0.3,
        p[2] - 0.05 + (1.0 - hand) * 0.3,
    ];
    let r = arm_ik(
        'r',
        reach,
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.8, -0.2, -0.5])
            .pronate(80.0)
            .hand(wrist('r', -40.0 * hand, 0.0)),
    );
    spread!(
        body.clone(),
        floor_legs(f, &body, k, ahead),
        floor_hands(f, &body, 0.6),
        r
    )
}

/// Squatting over the feet (getting down to the floor or up from it), leaning `lean`, the arms forward.
fn squat(move_: Vec3, lean: f64) -> PoseSpec {
    crouch_over(move_, lean, [0.0, 0.0, 0.04], 0.3)
}

/// `sit<name>` (the loop), `sitDown<name>` and `standUp<name>` for `f`.
fn floor_clips(f: FloorSit) -> Vec<ClipDef> {
    let m = floor_move(&f);
    let sat = move || floor_pose(&f, 0.0);
    vec![
        cycle(
            &format!("sit{}", f.name),
            ClipOptions::new(50.0 / 30.0, true),
            move |p| floor_pose(&f, p),
        ),
        clip(
            &format!("sitDown{}", f.name),
            ClipOptions::new(48.0 / 30.0, false),
            vec![
                key(0.0, standing),
                key(0.28, || squat([0.0, -0.42, -0.06], 28.0)),
                key(0.55, move || {
                    floor_between(&f, [m[0], m[1] + 0.02, m[2] - 0.03], 6.0, 0.0, 0.32, 1.0)
                }),
                key(0.8, move || {
                    floor_between(&f, m, (6.0 + f.lean) / 2.0, 0.6, 0.3, 0.3)
                }),
                key(1.0, sat),
            ],
        ),
        clip(
            &format!("standUp{}", f.name),
            ClipOptions::new(44.0 / 30.0, false),
            vec![
                key(0.0, sat),
                key(0.24, move || floor_between(&f, m, 10.0, 0.0, 0.26, 0.6)),
                key(0.52, || squat([0.0, -0.46, -0.04], 34.0)),
                key(0.78, || squat([0.0, -0.18, -0.02], 16.0)).out(),
                key(1.0, standing),
            ],
        ),
    ]
}

/// Hand to mouth (eating, a sip from a cup; the seated upper-body layer too): the left hand holds the food low in
/// front. Also the cup held between sips (`holdCup`, clips/props.ts, at `CUP_HELD`).
pub fn eat_pose(t: f64, at: Vec3, head: Vec3, lean: f64) -> PoseSpec {
    let body = stand(StandOptions {
        shift: 0.25,
        breath: t * 0.5,
        lean,
        head,
        ..Default::default()
    });
    let l = arm_ik(
        'l',
        [-0.1, 1.02, 0.26],
        &body,
        ArmOptions::new()
            .palm()
            .pole([-0.4, -1.0, -0.3])
            .pronate(-40.0)
            .hand(wrist('l', 0.0, 0.0)),
    );
    // (Up to the mouth and down to the plate before the chest: places on the body, `on_body`.)
    let r = arm_ik(
        'r',
        on_body(at),
        &body,
        ArmOptions::new()
            .palm()
            .pole([0.5, -1.0, 0.1])
            .pronate(-30.0)
            .hand(wrist('r', 20.0, 10.0)),
    );
    spread!(body.clone(), l, r)
}

/// Where the hand comes up to with cutlery (`eatFork`): a fork's length out in front of and below the mouth.
pub const FORK_BITE: Vec3 = [0.07, 1.4, 0.3];

/// Where the cup is held between sips (the palm, m, reference skeleton standing).
pub const CUP_HELD: Vec3 = [0.12, 1.15, 0.27];

/// Putting shoes on, sat on a bench (the hall stand's): bent down over the knees, the right foot lifted and drawn in on
/// its toes, both hands at its shoe pulling the laces and tying them; up, and the same at the left. (The foot is lifted
/// before it moves, so that it doesn't slide on the floor.)
fn tie_shoes_pose(p: f64) -> PoseSpec {
    let right = p < 0.5;
    let q = (p % 0.5) * 2.0;
    let down = bump(q, 0.06, 0.9, 0.2);
    let body = seated_body(SeatOptions {
        breath: p,
        depth: Some(0.5),
        lean: 62.0 * down,
        tilt: Some(-6.0 + 30.0 * down),
        head: [8.0 * down, if right { -8.0 } else { 8.0 } * down, 0.0],
        ..Default::default()
    });
    let side = if right { 'r' } else { 'l' };
    let sx = if right { 1.0 } else { -1.0 };
    let foot = [
        sx * -SEAT_FEET[0],
        0.07 * (down * 3.0).min(1.0),
        SEAT_FEET[2] - 0.1 * down * down,
    ];
    let pose = body.clone().merge(foot_ik(
        side,
        foot,
        &body,
        LegOptions::foot([28.0 * down, sx * 6.0, 0.0]),
    ));
    let shoe = point_on(&pose, &format!("foot_{side}"), [0.0, 0.04, 0.07]);
    let pull = 0.025 * (q * TAU * 5.0).sin() * down;
    let tie = |s: char| {
        let at = [
            shoe[0] + if s == 'l' { -0.05 } else { 0.05 },
            shoe[1] + 0.05 + if s == side { pull } else { -pull },
            shoe[2] + 0.02,
        ];
        arm_ik(
            s,
            at,
            &pose,
            ArmOptions::new()
                .palm()
                .pole([if s == 'l' { -0.8 } else { 0.8 }, -0.2, -0.4])
                .pronate(70.0)
                .hand(wrist(s, -15.0, 0.0)),
        )
    };
    let hands = tie('l').merge(tie('r'));
    pose.clone()
        .merge(mix(&lap(&body, [0.0; 3], [0.0; 3]), &hands, down))
}

pub fn seated_clips() -> Vec<ClipDef> {
    let low = [0.11, 1.03, 0.27];
    let mouth = [0.035, 1.5, 0.17];
    let ek =
        move |t: f64, at: Vec3, head: Vec3, lean: f64| key(t, move || eat_pose(t, at, head, lean));
    let mut out = vec![
        cycle("sit", ClipOptions::new(50.0 / 30.0, true), sit_pose),
        cycle(
            "sitTalk",
            ClipOptions::new(88.0 / 30.0, true),
            sit_talk_pose,
        ),
        // Sitting down: a dip, the hips go back and down over the planted feet as the chest leans out, the seat
        // takes the weight, the back comes up and the feet slide forward.
        clip(
            "sitDown",
            ClipOptions::new(40.0 / 30.0, false),
            vec![
                key(0.0, standing),
                key(0.14, || {
                    crouch_over([0.0, -0.03, 0.0], 8.0, [0.0, 0.0, 0.0], 0.02)
                }),
                key(0.48, || {
                    crouch_over([0.0, -0.24, -0.12], 34.0, [0.0, 0.0, 0.02], 0.2)
                }),
                key(0.7, || {
                    crouch_over([0.0, -0.345, -0.18], 24.0, [-0.01, 0.0, 0.08], 0.12)
                })
                .out(),
                key(0.86, || {
                    let a = seated_body(SeatOptions {
                        lean: -3.0,
                        head: [2.0, 0.0, 0.0],
                        feet: Some([-0.02, 0.0, 0.21]),
                        ..Default::default()
                    });
                    let b = seated_body(SeatOptions {
                        lean: -3.0,
                        feet: Some([-0.02, 0.0, 0.21]),
                        ..Default::default()
                    });
                    spread!(a, lap(&b, [0.0, 0.01, 0.03], [0.0, 0.01, 0.03]))
                }),
                key(1.0, seated),
            ],
        ),
        // Standing up: the feet draw back, the chest swings forward over them, a push up and a settle.
        clip(
            "standUp",
            ClipOptions::new(32.0 / 30.0, false),
            vec![
                key(0.0, seated),
                key(0.2, || {
                    crouch_over([0.0, -0.345, -0.18], 18.0, [-0.01, 0.0, 0.1], 0.06)
                }),
                key(0.42, || {
                    crouch_over([0.0, -0.3, -0.13], 36.0, [0.0, 0.0, 0.03], 0.22)
                }),
                key(0.72, || {
                    crouch_over([0.0, -0.08, -0.03], 14.0, [0.0, 0.0, 0.0], 0.08)
                })
                .out(),
                key(0.88, || {
                    spread!(
                        stand(StandOptions {
                            lean: -2.0,
                            head: [-2.0, 0.0, 0.0],
                            ..Default::default()
                        }),
                        hang_arms(6.0, 8.0, 18.0)
                    )
                }),
                key(1.0, standing),
            ],
        ),
    ];
    // On the floor (`FLOOR_SITS`): cross-legged on a cushion, on the ground against a trunk.
    for f in FLOOR_SITS {
        out.extend(floor_clips(f));
    }
    out.extend([
        cycle("sitHands", ClipOptions::new(50.0 / 30.0, true), |p| {
            desk_pose(p, 0.29, 0.76, 10.0)
        }),
        cycle(
            "sitHandsNear",
            ClipOptions::new(50.0 / 30.0, true),
            near_desk_pose,
        ),
        cycle(
            "sitHandsFar",
            ClipOptions::new(50.0 / 30.0, true),
            far_desk_pose,
        ),
        cycle("sitTieShoes", ClipOptions::new(8.0, true), tie_shoes_pose),
        clip(
            "eat",
            ClipOptions::new(40.0 / 30.0, false),
            vec![
                ek(0.0, low, [0.0; 3], 0.0),
                ek(0.32, mouth, [-4.0, 0.0, 0.0], 4.0),
                ek(
                    0.4,
                    [mouth[0], mouth[1] + 0.01, mouth[2] - 0.01],
                    [-6.0, 0.0, 0.0],
                    5.0,
                )
                .out(),
                ek(0.6, [0.06, 1.4, 0.2], [6.0, 0.0, 2.0], 3.0),
                ek(0.82, [0.1, 1.08, 0.27], [4.0, 0.0, 0.0], 1.0),
                ek(1.0, low, [0.0; 3], 0.0),
            ],
        ),
        // A bite from a fork: the hand up to a fork's length in front of the mouth, the head leaning in to meet it.
        clip(
            "eatFork",
            ClipOptions::new(40.0 / 30.0, false),
            vec![
                ek(0.0, low, [0.0; 3], 0.0),
                ek(0.32, FORK_BITE, [10.0, 0.0, 0.0], 9.0),
                ek(
                    0.42,
                    [FORK_BITE[0], FORK_BITE[1] + 0.01, FORK_BITE[2] - 0.01],
                    [8.0, 0.0, 0.0],
                    8.0,
                )
                .out(),
                ek(0.62, [0.08, 1.3, 0.3], [5.0, 0.0, 1.0], 4.0),
                ek(0.82, [0.1, 1.08, 0.28], [3.0, 0.0, 0.0], 1.0),
                ek(1.0, low, [0.0; 3], 0.0),
            ],
        ),
        // A sip from a cup: cup up from the chest, the head tips back for the sip, back down.
        clip(
            "drink",
            ClipOptions::new(2.0, false),
            vec![
                ek(0.0, CUP_HELD, [0.0; 3], 0.0),
                ek(0.3, [0.05, 1.49, 0.17], [-4.0, 0.0, 0.0], 2.0),
                ek(0.42, [0.05, 1.53, 0.15], [-14.0, 0.0, 0.0], -3.0),
                ek(0.6, [0.05, 1.53, 0.15], [-16.0, 0.0, 0.0], -4.0),
                ek(0.75, [0.08, 1.3, 0.25], [3.0, 0.0, 0.0], 1.0),
                ek(1.0, CUP_HELD, [0.0; 3], 0.0),
            ],
        ),
    ]);
    let _ = (add_v, key_pose);
    out
}
