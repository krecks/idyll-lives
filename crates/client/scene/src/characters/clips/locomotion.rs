//! Walking and jogging, made procedurally from a gait: a port of characters/clips/locomotion.ts (S-03). Each foot
//! strikes with the heel, rolls flat, stays planted (moving back at the ground speed in the clip's frame), peels
//! off over the ball and swings forward on a smooth arc; the pelvis bobs, sways over the standing leg, rolls and
//! turns with the stride, the chest counter-turns, the arms swing against the legs and the head stays steady.

use super::dsl::{ClipDef, ClipOptions, PoseSpec, Vec3, add, cycle, reference};
use super::idle::{HangOver, StandOptions, TAU, hang_arms_lr, stand};
use super::ik::{LegOptions, add_v, apply, elbow, euler, foot_ik, hang, sub, turned, wrist};
use client_base::noise::smooth;

/// Reference walk: 1.1 m/s over a 1.1 s cycle (two steps).
const WALK_SPEED: f64 = 1.1;
const WALK_SECONDS: f64 = 1.1;

#[derive(Clone, Copy)]
pub struct Gait {
    /// Ground travelled per cycle (m); 0 runs on the spot.
    pub stride: f64,
    /// How far behind the hip the stance is centred (m).
    pub back: f64,
    /// Share of the cycle a foot is on the ground.
    pub duty: f64,
    /// Heel strike (toes up, deg), heel off (phase of the cycle) and toe off (toes down, deg).
    pub heel: f64,
    pub heel_off: f64,
    pub toe_off: f64,
    /// Mid-swing ankle lift (m above its planted height), the feet nearer the midline (m), toes out (deg).
    pub lift: f64,
    pub narrow: f64,
    pub toe_out: f64,
    /// Pelvis: drop at the steps (m), constant sink (m), side sway (m), roll / turn / forward tilt (deg).
    pub bob: f64,
    pub sink: f64,
    pub sway: f64,
    pub roll: f64,
    pub turn: f64,
    pub tilt: f64,
    /// Lean of the back (deg), the arms' swing (deg forward and back), the elbows' bend (deg).
    pub lean: f64,
    pub arms: f64,
    pub elbows: f64,
    /// Running: the pelvis is low mid-stance and high in flight; the swing foot kicks back first (m).
    pub run: bool,
    pub kick: f64,
}

pub const WALK: Gait = Gait {
    stride: WALK_SPEED * WALK_SECONDS,
    back: 0.07,
    duty: 0.6,
    heel: 14.0,
    heel_off: 0.3,
    toe_off: 40.0,
    lift: 0.06,
    narrow: 0.025,
    toe_out: 6.0,
    bob: 0.03,
    sink: 0.006,
    sway: 0.018,
    roll: 3.5,
    turn: 5.0,
    tilt: 3.0,
    lean: 3.0,
    arms: 17.0,
    elbows: 16.0,
    run: false,
    kick: 0.0,
};

struct FootState {
    /// Ankle offset from its rest place (before the gait's narrowing).
    ankle: Vec3,
    /// Foot pitch (deg, + toes down) and the toes bent back (deg).
    pitch: f64,
    toes: f64,
}

/// A foot at phase q of its own cycle (0 = heel strike): planted between heel and ball pivots, a Hermite arc through the swing.
fn foot_at(q: f64, g: &Gait) -> FootState {
    let r = reference();
    let ball = sub(r.joint("ball_l"), r.joint("foot_l"));
    // The heel's contact point (ankle frame), on the same sole line as the ball joint.
    let heel = [0.0, ball[1], -0.05];
    let s_len = g.stride;
    let flat = 0.08;
    // Heel point (ankle-offset coordinates) at strike: the stance centred `back` behind the hip.
    let z_heel = s_len * (g.duty / 2.0) + heel[2] - g.back;
    let stance = |t: f64| -> FootState {
        let ground = z_heel - s_len * t;
        if t < flat {
            let th = -g.heel * (1.0 - smooth(t / flat));
            let a = sub([0.0, heel[1], ground], apply(&euler([th, 0.0, 0.0]), heel));
            return FootState {
                ankle: a,
                pitch: th,
                toes: 0.0,
            };
        }
        if t < g.heel_off {
            return FootState {
                ankle: [0.0, 0.0, ground - heel[2]],
                pitch: 0.0,
                toes: 0.0,
            };
        }
        let u = (t - g.heel_off) / (g.duty - g.heel_off);
        let th = g.toe_off * u * u * (1.6 - 0.6 * u);
        let pivot = [0.0, ball[1], ground - heel[2] + ball[2]];
        FootState {
            ankle: sub(pivot, apply(&euler([th, 0.0, 0.0]), ball)),
            pitch: th,
            toes: -th,
        }
    };
    if q < g.duty {
        return stance(q);
    }
    // Swing: from toe-off to the next heel strike, matching the stance's velocities at both ends.
    let s = (q - g.duty) / (1.0 - g.duty);
    let dq = 1e-3;
    let span = 1.0 - g.duty;
    let a0 = stance(g.duty - dq).ankle;
    let a1 = stance(g.duty).ankle;
    let b0 = stance(0.0).ankle;
    let b1 = stance(dq).ankle;
    let herm = |p0: f64, v0: f64, p1: f64, v1: f64| {
        let s2 = s * s;
        let s3 = s2 * s;
        (2.0 * s3 - 3.0 * s2 + 1.0) * p0
            + (s3 - 2.0 * s2 + s) * v0
            + (-2.0 * s3 + 3.0 * s2) * p1
            + (s3 - s2) * v1
    };
    let vel = |x0: f64, x1: f64| ((x1 - x0) / dq) * span;
    let z = herm(a1[2], vel(a0[2], a1[2]), b0[2], vel(b0[2], b1[2]));
    let y_base = herm(a1[1], vel(a0[1], a1[1]) * 0.5, b0[1], 0.0);
    // Lift: the knee pulls the foot up early in the swing, then it reaches forward and down.
    let arc = (std::f64::consts::PI * s.powf(0.75)).sin();
    let y = y_base + (g.lift - y_base).max(0.0) * if g.run { arc.powf(1.6) } else { arc };
    // (Squared, so that it starts and ends at rest.)
    let kick = -g.kick * 1.5 * (std::f64::consts::PI * s).sin().powi(2) * (1.0 - 2.0 * s);
    // Toes down at toe-off, level by mid-swing, up for the heel strike.
    let pitch = if s < 0.45 {
        g.toe_off * (1.0 - smooth(s / 0.45))
    } else {
        -g.heel * smooth((s - 0.45) / 0.55)
    };
    FootState {
        ankle: [0.0, y, z + kick],
        pitch,
        toes: -g.toe_off * (1.0 - smooth(s / 0.3)),
    }
}

/// A gait pose at phase p (0 = left heel strike).
pub fn gait_pose(p: f64, g: &Gait) -> PoseSpec {
    let wrap = |x: f64| ((x % 1.0) + 1.0) % 1.0;
    let l = foot_at(wrap(p), g);
    let r = foot_at(wrap(p + 0.5), g);
    let pi = std::f64::consts::PI;
    // Pelvis: low just after each heel strike, high over the standing leg (the left at ~0.3).
    let bob = if g.run {
        -g.sink - (g.bob / 2.0) * (1.0 + (4.0 * pi * (p - g.duty / 2.0)).cos())
    } else {
        -g.sink - (g.bob / 2.0) * (1.0 + (4.0 * pi * (p + 0.03)).cos())
    };
    let side = (TAU * (p - 0.05)).sin();
    let turn = (TAU * p).cos();
    let nod = (4.0 * pi * (p - 0.12)).cos();
    let body = PoseSpec::new()
        .with_move([-g.sway * side, bob, 0.0])
        .with("pelvis", [g.tilt, g.turn * turn, -g.roll * side])
        .with(
            "spine_01",
            [
                g.lean * 0.5 - g.tilt * 0.6,
                -g.turn * 0.4 * turn,
                g.roll * 0.5 * side,
            ],
        )
        .with(
            "spine_02",
            [g.lean * 0.3, -g.turn * 0.6 * turn, g.roll * 0.35 * side],
        )
        .with(
            "spine_03",
            [
                g.lean * 0.2 + 0.6 * nod,
                -g.turn * 0.6 * turn,
                g.roll * 0.15 * side,
            ],
        )
        .with("neck_01", [-g.lean * 0.4, g.turn * 0.3 * turn, 0.0])
        // The head steadies itself against the bob, a beat late.
        .with(
            "Head",
            [
                -g.tilt * 0.4 - g.lean * 0.4 + 1.2 * nod,
                g.turn * 0.5 * turn,
                -g.roll * 0.2 * side,
            ],
        );
    let leg = |side: char, s: &FootState| {
        let sx = if side == 'l' { -1.0 } else { 1.0 };
        foot_ik(
            side,
            [s.ankle[0] - sx * g.narrow, s.ankle[1], s.ankle[2]],
            &body,
            LegOptions::foot([s.pitch, sx * g.toe_out, 0.0]),
        )
    };
    // Arms: against the legs, lagging the shoulders; the elbow bends more going forward.
    let swing_l = -(TAU * (p - 0.05)).cos();
    let arm = |side: char, s: f64| {
        PoseSpec::new()
            .with(
                format!("upperarm_{side}"),
                hang(side, 3.0 + g.arms * s, 7.0 + 1.5 * s.max(0.0)),
            )
            .with(
                format!("lowerarm_{side}"),
                elbow(side, g.elbows * (1.0 + 0.9 * s.max(0.0)), 10.0),
            )
            .with(
                format!("hand_{side}"),
                wrist(side, 8.0 + 6.0 * s.max(0.0), 0.0),
            )
    };
    add(&[
        body.clone(),
        leg('l', &l),
        leg('r', &r),
        PoseSpec::new()
            .with("ball_l", [l.toes, 0.0, 0.0])
            .with("ball_r", [r.toes, 0.0, 0.0]),
        arm('l', swing_l),
        arm('r', -swing_l),
        PoseSpec::new()
            .with("clavicle_l", [0.0, 1.5 * swing_l, 0.0])
            .with("clavicle_r", [0.0, 1.5 * swing_l, 0.0]),
    ])
}

/// Jogging on the spot: short ground contact with a flight phase, knees up, the arms bent and pumping.
pub const JOG: Gait = Gait {
    stride: 0.0,
    back: 0.0,
    duty: 0.4,
    heel: 0.0,
    heel_off: 0.12,
    toe_off: 22.0,
    lift: 0.24,
    narrow: 0.03,
    toe_out: 4.0,
    bob: 0.03,
    sink: 0.0,
    sway: 0.012,
    roll: 3.0,
    turn: 7.0,
    tilt: 4.0,
    lean: 4.0,
    arms: 30.0,
    elbows: 80.0,
    run: true,
    kick: 0.22,
};

/// Jogging along (`jogAlong`): the jog travelling at 2.5 m/s, a stride per cycle.
const JOG_SECONDS: f64 = 0.7;
const JOG_SPEED: f64 = 2.5;
const JOG_ALONG: Gait = Gait {
    stride: JOG_SPEED * JOG_SECONDS,
    back: 0.02,
    lean: 7.0,
    sink: 0.06,
    ..JOG
};

/// Running along (`runAlong`), for the faster game speeds: 5.8 m/s, a 3.5 m stride in 0.6 s.
const RUN_SECONDS: f64 = 0.6;
const RUN_SPEED: f64 = 5.8;
const RUN: Gait = Gait {
    stride: RUN_SPEED * RUN_SECONDS,
    back: 0.05,
    duty: 0.16,
    heel_off: 0.06,
    toe_off: 34.0,
    lift: 0.34,
    toe_out: 2.0,
    bob: 0.04,
    sink: 0.12,
    sway: 0.008,
    turn: 9.0,
    tilt: 6.0,
    lean: 12.0,
    kick: 0.36,
    ..JOG
};

/// The jog's bent arms (`swing`: degrees forward and back, `bend` the elbow's, more going forward) on a gait.
fn jog_pose(p: f64, g: &Gait, swing: f64, bend: f64) -> PoseSpec {
    let swing_l = -(TAU * (p - 0.04)).cos();
    gait_pose(p, g)
        .with("upperarm_l", hang('l', -2.0 + swing * swing_l, 9.0))
        .with("upperarm_r", hang('r', -2.0 - swing * swing_l, 9.0))
        .with("lowerarm_l", elbow('l', 84.0 + bend * swing_l, 15.0))
        .with("lowerarm_r", elbow('r', 84.0 - bend * swing_l, 15.0))
}

/// Turning on the spot (`turnR90`, `turnL180`, ...): stepping round to face a new way rather than pivoting on
/// planted feet. The sizes are every 5 degrees from 30 to an about-turn, each baked the first time a resident
/// turns that far (`turn_def`).
pub fn turn_angles() -> Vec<i32> {
    (0..31).map(|k| 30 + 5 * k).collect()
}
/// How much wider the hips are taken to be for their legs (m, reference skeleton), grown-ups' and children's.
const TURN_HIPS_GROWN_UP: f64 = 0.0035;
const TURN_HIPS_CHILD: f64 = 0.0245;
/// Seconds per step, the pause before the first and the settle after the last.
const TURN_STEP: f64 = 0.3;
const TURN_LEAD: f64 = 0.06;
const TURN_SETTLE: f64 = 0.14;
/// Ankle lift at mid-step (m, reference skeleton).
const TURN_LIFT: f64 = 0.05;

/// Steps for a turn of `deg`: two up to a right angle, three up to 150 degrees, four for an about-turn.
fn turn_steps(deg: i32) -> usize {
    if deg <= 90 {
        2
    } else if deg <= 150 {
        3
    } else {
        4
    }
}

/// The clip's name for a turn of `deg` (one of `turn_angles`) to the right or the left, a grown-up's or a child's.
pub fn turn_clip(deg: i32, right: bool, child: bool) -> String {
    format!(
        "turn{}{}{}",
        if right { 'R' } else { 'L' },
        deg,
        if child { "Child" } else { "" }
    )
}

struct TurnFeet {
    lead: f64,
    trail: f64,
    lift_lead: f64,
    lift_trail: f64,
}

/// At phase `p` of a turn of `deg`: how far round the leading foot and the trailing one face, and how far through a
/// step each is.
fn turn_feet(deg: i32, p: f64) -> TurnFeet {
    let n = turn_steps(deg);
    let t = p * turn_seconds(deg);
    let mut out = TurnFeet {
        lead: 0.0,
        trail: 0.0,
        lift_lead: 0.0,
        lift_trail: 0.0,
    };
    for k in 0..n {
        let u = ((t - TURN_LEAD - k as f64 * TURN_STEP) / TURN_STEP)
            .max(0.0)
            .min(1.0);
        let to = 1.0f64.min((k + 2) as f64 / n as f64);
        if k % 2 == 0 {
            out.lead += (to - out.lead) * smooth(u);
            out.lift_lead = out.lift_lead.max((std::f64::consts::PI * u).sin());
        } else {
            out.trail += (to - out.trail) * smooth(u);
            out.lift_trail = out.lift_trail.max((std::f64::consts::PI * u).sin());
        }
    }
    out
}

/// A turn's length (s).
pub fn turn_seconds(deg: i32) -> f64 {
    TURN_LEAD + turn_steps(deg) as f64 * TURN_STEP + TURN_SETTLE
}

/// How much of a turn of `deg` (0..1) the body has made at phase `p`: midway between the ways the feet face.
pub fn turn_share(deg: i32, p: f64) -> f64 {
    let f = turn_feet(deg, p);
    (f.lead + f.trail) / 2.0
}

/// The clip for a turn of `deg` (`turn_clip`), to bake when it is first needed.
pub fn turn_def(deg: i32, right: bool, child: bool) -> ClipDef {
    cycle(
        &turn_clip(deg, right, child),
        ClipOptions::new(turn_seconds(deg), false),
        move |p| turn_pose(deg, right, child, p),
    )
}

/// A turn's pose at phase p, in the frame of the turning body.
fn turn_pose(deg: i32, right: bool, child: bool, p: f64) -> PoseSpec {
    let sgn = if right { 1.0 } else { -1.0 };
    let lead = if right { 'r' } else { 'l' };
    let other = if lead == 'r' { 'l' } else { 'r' };
    let f = turn_feet(deg, p);
    let body = (f.lead + f.trail) / 2.0;
    // The weight over the foot that stays, the hips dipping a little as a foot lifts; the head ahead into the
    // turn, the chest a little behind it.
    let toward = |side: char| if side == 'l' { -1.0 } else { 1.0 };
    let shift = 0.8 * (f.lift_lead * toward(other) + f.lift_trail * toward(lead));
    let ahead =
        25.0f64.min(f64::from(deg) * (turn_share(deg, 1.0f64.min(p + 0.15)) - body) * 0.8) * sgn;
    let pose = stand(StandOptions {
        shift,
        breath: p * 0.4,
        sink: 0.012 + 0.01 * f.lift_lead.max(f.lift_trail),
        head: [2.0, ahead, 0.0],
        twist: -0.5 * ahead,
        ..Default::default()
    });
    let r = reference();
    let leg = |side: char, share: f64, lift: f64| {
        // The foot's way relative to the body's (deg, + to the right): its rest place turned that far about the
        // body's upright, raised on the arc, the toes pointing a little down off the floor, out as standing.
        let rel = (share - body) * f64::from(deg) * sgn;
        let rest = r.joint(&format!("foot_{side}"));
        let hips = if child {
            TURN_HIPS_CHILD
        } else {
            TURN_HIPS_GROWN_UP
        };
        let inward = [(if side == 'l' { 1.0 } else { -1.0 }) * hips, 0.0, 0.0];
        let at = add_v(
            add_v(
                sub(turned(rest, rel), rest),
                sub(inward, turned(inward, rel)),
                1.0,
            ),
            [0.0, TURN_LIFT * lift, 0.0],
            1.0,
        );
        foot_ik(
            side,
            at,
            &pose,
            LegOptions::foot([12.0 * lift, rel + if side == 'l' { -4.0 } else { 4.0 }, 0.0]),
        )
    };
    let swing = 3.0 * (f.lift_lead - f.lift_trail) * sgn;
    let a = leg(lead, f.lead, f.lift_lead);
    let b = leg(other, f.trail, f.lift_trail);
    let arms = hang_arms_lr(
        4.0,
        7.0,
        14.0,
        HangOver::fwd(4.0 + swing),
        HangOver::fwd(4.0 - swing),
    );
    crate::spread!(pose.clone(), a, b, arms)
}

pub fn locomotion_clips() -> Vec<ClipDef> {
    vec![
        cycle(
            "walk",
            ClipOptions::new(WALK_SECONDS, true).speed(WALK_SPEED),
            |p| gait_pose(p, &WALK),
        ),
        cycle("jog", ClipOptions::new(JOG_SECONDS, true), |p| {
            jog_pose(p, &JOG, 24.0, 12.0)
        }),
        // Residents on their way faster than the walk can step (the game sped up; children's short legs).
        cycle(
            "jogAlong",
            ClipOptions::new(JOG_SECONDS, true).speed(JOG_SPEED),
            |p| jog_pose(p, &JOG_ALONG, 24.0, 12.0),
        ),
        // Faster than the jog can step (game speeds 3 and up).
        cycle(
            "runAlong",
            ClipOptions::new(RUN_SECONDS, true).speed(RUN_SPEED),
            |p| jog_pose(p, &RUN, 40.0, 18.0),
        ),
        // (Turning on the spot: `turn_def`, baked as needed.)
    ]
}
