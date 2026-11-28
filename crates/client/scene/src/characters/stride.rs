//! Starting and stopping a walk on feet that stay where they are put (`residents` `start`, `update`): a port of
//! characters/stride.ts (S-03).
//!
//! A crossfade between standing and a gait moves every bone at once while the body starts or stops moving over the
//! floor at once, so both feet went along the floor. Starting (`stride_start`): the gait begins where it is nearest
//! to the pose before it (`gait_phase`); the legs take the gait's pose in `STRIDE.legs` s, sooner than the rest of
//! the body fades; the foot the gait has on the floor stays where it stood for as long (`leg_pin`); and while the
//! gait fades in, its cycle goes on by the way the body has gone, not by the clock. Stopping (`stride_stop`): the gait
//! stops with the body, and the feet come to where the new pose has them one at a time, each in a step: first the
//! one in the air, or with both down the one behind, while the other stays where it stands on the floor; then the
//! other. A step takes longer the further the foot goes (`STRIDE.step`) and goes through the air on an arc
//! (`STRIDE.lift`), so what is on the floor does not move.
//!
//! Where a foot is to be, the leg is put there (`leg_pin`): the fade's pose of the leg turned at the hip and bent at
//! the knee until the ankle is on the point, as rotations of the residents' additive layer, which `skin` applies.

use super::data::{BodyData, CharacterSet, Clip};
use super::pose::{Additive, add_rotation, qmul, rotate, sample_clip};
use std::collections::HashMap;

pub struct StrideK {
    /// Starting: the legs are the gait's within this (s).
    pub legs: f64,
    /// Starting: the gait begins this much of a cycle on from where it is nearest the pose before it.
    pub lead: f64,
    /// Starting with the foot on the floor further than this (m) from where the gait has it, the fade is the plain one.
    pub standing: f64,
    /// Stopping for a pose with an ankle further than this (m) from where it is at rest, the fade is the plain one.
    pub stand: f64,
    /// Stopping: a foot's step takes `step[0]` s and `step[1]` s per metre it goes, `step[2]` at most.
    pub step: [f64; 3],
    /// Stopping: a foot going less far than this (m) is put there with no step of its own; the fade is no shorter than `least` s.
    pub near: f64,
    pub least: f64,
    /// A stepping foot lifts `lift[0]` of the way it goes, `lift[1]` (m, on the reference's legs: `lift[2]` m from hip to ankle) at most.
    pub lift: [f64; 3],
}

pub const STRIDE: StrideK = StrideK {
    legs: 0.1,
    lead: 0.0,
    standing: 0.12,
    stand: 0.25,
    step: [0.12, 0.5, 0.3],
    near: 0.015,
    least: 0.2,
    lift: [0.22, 0.045, 0.81],
};

/// A resident's feet over a start or a stop (`SimRig.stride`).
#[derive(Clone, Debug)]
pub struct Stride {
    /// 0: none (every bone fades together); 1: starting; 2: stopping.
    pub kind: u8,
    /// Starting: how many times sooner than the fade the legs are done.
    pub legs: f64,
    /// Stopping: the leg that steps first (0 left, 1 right) and the share of the fade its step takes. Starting: the
    /// leg the gait stands on.
    pub first: usize,
    pub split: f64,
    /// Stopping: how high each foot's step goes (m, at the body's size; left, right), 0 for one with no step of its own.
    pub lift: [f64; 2],
    /// Once `held`. Stopping: where each ankle was on the floor as the fade began (world; x, y, z of the left, then of
    /// the right). Starting: how far each was then from where the gait has it (world, the same six).
    pub from: [f32; 6],
    pub held: bool,
    /// The body's place the last time its feet were put (`leg_pin`'s `place`), for a fade cut short (`leg_bake`).
    pub place: [f32; 10],
}

pub fn new_stride() -> Stride {
    Stride {
        kind: 0,
        legs: 1.0,
        first: 0,
        split: 0.5,
        lift: [0.0; 2],
        from: [0.0; 6],
        held: false,
        place: [0.0; 10],
    }
}

fn smooth(t: f64) -> f64 {
    if t <= 0.0 {
        0.0
    } else if t >= 1.0 {
        1.0
    } else {
        t * t * (3.0 - 2.0 * t)
    }
}

fn f(v: f32) -> f64 {
    f64::from(v)
}

/// What `gait_phase` and `stride_stop` work out once: a gait's ankles at each phase, a body's ankles at rest.
#[derive(Default)]
pub struct StrideCache {
    gaits: HashMap<(String, String), Vec<f32>>,
    rests: HashMap<String, [f32; 6]>,
}

/// Leg `side` (0 left, 1 right) of the pose (`q`, `pelvis`: as `sample_clip` gives it) on `body`, in its own frame at
/// its own size, with the additive layer `add` on it if given (as `skin` applies it): the hip, the knee and the ankle
/// (m; 9 numbers) and the thigh's rotation (4), into `out` (13 numbers). Rest rotations are the identity.
pub fn leg_pose(
    set: &CharacterSet,
    body: &BodyData,
    q: &[f32],
    pelvis: &[f32],
    add: Option<&Additive>,
    side: usize,
    out: &mut [f32; 13],
) {
    let b = &set.bone;
    let rest_t = &body.rest_t;
    let a = add.filter(|a| a.active).map(|a| &a.q);
    let mut wq = [0f32, 0.0, 0.0, 1.0];
    let mut lq = [0f32; 4];
    let mut wt = [0f32; 3];
    let mut v = [0f32; 3];
    let foot = if side == 1 { b["foot_r"] } else { b["foot_l"] };
    let calf = set.parents[foot] as usize;
    let thigh = set.parents[calf] as usize;
    // From the root down: the bones over the thigh (the root, the pelvis), then the leg.
    let mut depth = 0;
    let mut k = foot as i32;
    while k >= 0 {
        depth += 1;
        k = set.parents[k as usize];
    }
    for d in (0..depth).rev() {
        let mut bone = foot;
        for _ in 0..d {
            bone = set.parents[bone] as usize;
        }
        let mut tx = f(rest_t[bone * 3]);
        let mut ty = f(rest_t[bone * 3 + 1]);
        let mut tz = f(rest_t[bone * 3 + 2]);
        if bone == b["pelvis"] {
            tx += (f(pelvis[0]) - set.source_pelvis[0]) * body.pelvis_scale;
            ty += (f(pelvis[1]) - set.source_pelvis[1]) * body.pelvis_scale;
            tz += (f(pelvis[2]) - set.source_pelvis[2]) * body.pelvis_scale;
        }
        rotate(
            f(wq[0]),
            f(wq[1]),
            f(wq[2]),
            f(wq[3]),
            tx,
            ty,
            tz,
            &mut v,
            0,
        );
        for k in 0..3 {
            wt[k] = (f(wt[k]) + f(v[k])) as f32;
        }
        qmul(
            f(wq[0]),
            f(wq[1]),
            f(wq[2]),
            f(wq[3]),
            f(q[bone * 4]),
            f(q[bone * 4 + 1]),
            f(q[bone * 4 + 2]),
            f(q[bone * 4 + 3]),
            &mut lq,
            0,
        );
        match a {
            Some(a) if a[bone * 4 + 3] != 1.0 => qmul(
                f(a[bone * 4]),
                f(a[bone * 4 + 1]),
                f(a[bone * 4 + 2]),
                f(a[bone * 4 + 3]),
                f(lq[0]),
                f(lq[1]),
                f(lq[2]),
                f(lq[3]),
                &mut wq,
                0,
            ),
            _ => wq = lq,
        }
        if bone == thigh {
            out[0..3].copy_from_slice(&wt);
            out[9..13].copy_from_slice(&wq);
        } else if bone == calf {
            out[3..6].copy_from_slice(&wt);
        } else if bone == foot {
            out[6..9].copy_from_slice(&wt);
        }
    }
}

/// The ankles of a pose on `body` (`leg_pose`, no additive layer): x, y, z of the left, then of the right, into `out`.
pub fn ankles(set: &CharacterSet, body: &BodyData, q: &[f32], pelvis: &[f32], out: &mut [f32]) {
    let mut leg = [0f32; 13];
    for side in 0..2 {
        leg_pose(set, body, q, pelvis, None, side, &mut leg);
        out[side * 3] = leg[6];
        out[side * 3 + 1] = leg[7];
        out[side * 3 + 2] = leg[8];
    }
}

/// Phases a gait is looked at (`gait_phase`), and what the foot in the air counts for there beside the one on the floor.
const PHASES: usize = 48;
const SWING: f64 = 0.15;

/// The ankles (`ankles`) of gait `clip` on `body` at each of `PHASES` phases of its cycle, worked out once.
fn gait_ankles<'a>(
    cache: &'a mut StrideCache,
    set: &CharacterSet,
    body: &BodyData,
    clip: &Clip,
) -> &'a [f32] {
    cache
        .gaits
        .entry((clip.name.clone(), body.name.clone()))
        .or_insert_with(|| {
            let mut at = vec![0f32; PHASES * 6];
            let mut q = vec![0f32; set.bones.len() * 4];
            let mut gp = [0f32; 3];
            for k in 0..PHASES {
                sample_clip(
                    set,
                    clip,
                    (k as f64 / PHASES as f64) * clip.duration,
                    &mut q,
                    &mut gp,
                );
                ankles(set, body, &q, &gp, &mut at[k * 6..k * 6 + 6]);
            }
            at
        })
}

/// Where in its cycle (0..1) gait `clip` on `body` is nearest to the pose whose ankles are `from` (`ankles`): the
/// phase a gait begins at, so that it takes the feet up where they are. The foot the gait has on the floor there
/// counts for most (it has to stay where it is; the other is on its way anyway). `on` (out, 2 numbers): the leg the
/// gait stands on there (0 left, 1 right), and how far (m) its foot is from where the gait has it.
pub fn gait_phase(
    cache: &mut StrideCache,
    set: &CharacterSet,
    body: &BodyData,
    clip: &Clip,
    from: &[f32],
    on: &mut [f32; 2],
) -> f64 {
    let at = gait_ankles(cache, set, body, clip);
    let (mut best, mut least, mut foot) = (0usize, f64::INFINITY, 0usize);
    for k in 0..PHASES {
        let o = k * 6;
        let down = if at[o + 1] <= at[o + 4] { 0 } else { 3 };
        let mut cost = 0.0;
        let mut fi = 0;
        while fi < 6 {
            cost += (if fi == down { 1.0 } else { SWING })
                * ((f(from[fi]) - f(at[o + fi])).powi(2)
                    + (f(from[fi + 1]) - f(at[o + fi + 1])).powi(2)
                    + (f(from[fi + 2]) - f(at[o + fi + 2])).powi(2));
            fi += 3;
        }
        if cost < least {
            least = cost;
            best = k;
            foot = down;
        }
    }
    // Between two of the phases looked at: the foot on the floor goes back evenly, so as far on as it is ahead.
    let o = best * 6 + foot;
    let next = ((best + 1) % PHASES) * 6 + foot;
    let back = f(at[o + 2]) - f(at[next + 2]);
    let on2 = if back > 1e-4 {
        0.5f64.min((-0.5f64).max((f(at[o + 2]) - f(from[foot + 2])) / back))
    } else {
        0.0
    };
    on[0] = (foot as f64 / 3.0) as f32;
    on[1] =
        (f(from[foot]) - f(at[o])).hypot(f(from[foot + 2]) - (f(at[o + 2]) - on2 * back)) as f32;
    ((((best as f64 + on2) / PHASES as f64) % 1.0) + 1.0) % 1.0
}

/// A gait begun standing on leg `on`, its foot `gap` m from where the pose before had it (`gait_phase`): from near (a
/// stand, a stride left a moment ago: within `STRIDE.standing`) the legs first, that foot kept where it stood
/// meanwhile (`Stride.kind` 1); from anything else every bone together, as before. `fade`: the fade's length (s).
pub fn stride_start(s: &mut Stride, on: usize, gap: f64, fade: f64) {
    s.kind = if gap <= STRIDE.standing { 1 } else { 0 };
    s.held = false;
    s.first = on;
    s.lift = [0.0; 2];
    s.legs = 1.0f64.max(fade / STRIDE.legs);
}

/// `body`'s ankles at rest (`ankles`).
fn rest_ankles(cache: &mut StrideCache, set: &CharacterSet, body: &BodyData) -> [f32; 6] {
    *cache.rests.entry(body.name.clone()).or_insert_with(|| {
        let mut at = [0f32; 6];
        ankles(
            set,
            body,
            &set.source_rest_q,
            &[
                set.source_pelvis[0] as f32,
                set.source_pelvis[1] as f32,
                set.source_pelvis[2] as f32,
            ],
            &mut at,
        );
        at
    })
}

/// A gait left for a pose whose ankles are `to`, from the pose it stopped in (`from`; `ankles`, on `body`, whose legs
/// are `legs` m long from hip to ankle): the feet step there one at a time (`Stride.kind` 2). Not for a pose that is
/// no stand (an ankle `STRIDE.stand` or more from where it is at rest), which every bone fades to together as before
/// (`Stride.kind` 0). Returns the fade's length (s): its two steps', `fade` at least.
pub fn stride_stop(
    s: &mut Stride,
    cache: &mut StrideCache,
    set: &CharacterSet,
    body: &BodyData,
    from: &[f32],
    to: &[f32],
    legs: f64,
    fade: f64,
) -> f64 {
    let rest = rest_ankles(cache, set, body);
    s.kind = 0;
    for k in [0, 3] {
        if (f(to[k]) - f(rest[k]))
            .hypot(f(to[k + 1]) - f(rest[k + 1]))
            .hypot(f(to[k + 2]) - f(rest[k + 2]))
            > STRIDE.stand
        {
            return fade;
        }
    }
    let way = [
        (f(from[0]) - f(to[0])).hypot(f(from[2]) - f(to[2])),
        (f(from[3]) - f(to[3])).hypot(f(from[5]) - f(to[5])),
    ];
    let up = [f(from[1]) - f(to[1]), f(from[4]) - f(to[4])];
    // First the one in the air (the higher by a centimetre or more), else the one behind.
    s.first = if (up[0] - up[1]).abs() > 0.01 {
        if up[0] > up[1] { 0 } else { 1 }
    } else if f(from[2]) - f(to[2]) < f(from[5]) - f(to[5]) {
        0
    } else {
        1
    };
    let mut time = [0.0; 2];
    for side in 0..2 {
        time[side] = if way[side] < STRIDE.near {
            0.0
        } else {
            STRIDE.step[2].min(STRIDE.step[0] + STRIDE.step[1] * way[side])
        };
        s.lift[side] = if time[side] > 0.0 {
            (STRIDE.lift[0] * way[side]).min((STRIDE.lift[1] * legs) / STRIDE.lift[2])
        } else {
            0.0
        };
    }
    let (a, b) = (time[s.first], time[1 - s.first]);
    s.kind = 2;
    s.held = false;
    // (With one step only, it is the whole fade.)
    s.split = if a > 0.0 && b > 0.0 {
        a / (a + b)
    } else if a > 0.0 {
        1.0
    } else {
        0.0
    };
    fade.max(STRIDE.least).max(a + b)
}

/// How far along its own way leg `side` is (0..1, not eased) at `w` of the fade (0..1, not eased).
fn along(s: &Stride, side: usize, w: f64) -> f64 {
    if s.kind == 1 {
        return 1.0f64.min(w * s.legs);
    }
    if s.kind != 2 {
        return w;
    }
    // (A leg with no step of its own goes with the body.)
    if s.lift[side] == 0.0 {
        return w;
    }
    if side == s.first {
        return if s.split > 0.0 {
            1.0f64.min(w / s.split)
        } else {
            1.0
        };
    }
    if s.split < 1.0 {
        0f64.max((w - s.split) / (1.0 - s.split))
    } else {
        0.0
    }
}

/// The weight of the pose faded to on leg `side` (0 left, 1 right) at `w` of the fade (0..1, not eased); the rest of
/// the body's is the eased `w`.
pub fn leg_weight(s: &Stride, side: usize, w: f64) -> f64 {
    smooth(along(s, side, w))
}

/// Puts leg `side`'s ankle of the fade's pose (`q`, `pelvis`, with `add` on it) at the point (x, y, z) (m, in the
/// body's own frame at its own size): turned at the hip and bent at the knee as far as that takes, by rotations added
/// to `add` for its thigh, its calf and its foot (the foot keeps the way it faces). A point out of the leg's reach is
/// reached for with a straight leg.
#[allow(clippy::too_many_arguments)]
fn leg_to(
    set: &CharacterSet,
    body: &BodyData,
    q: &[f32],
    pelvis: &[f32],
    add: &mut Additive,
    side: usize,
    x: f64,
    y: f64,
    z: f64,
) {
    let b = &set.bone;
    let mut leg = [0f32; 13];
    leg_pose(set, body, q, pelvis, Some(add), side, &mut leg);
    let (hx, hy, hz, kx, ky, kz) = (
        f(leg[0]),
        f(leg[1]),
        f(leg[2]),
        f(leg[3]),
        f(leg[4]),
        f(leg[5]),
    );
    // Knee to hip (u) and knee to ankle (v): the knee's angle between them, and the angle the point's distance asks.
    let (ux, uy, uz, vx, vy, vz) = (
        hx - kx,
        hy - ky,
        hz - kz,
        f(leg[6]) - kx,
        f(leg[7]) - ky,
        f(leg[8]) - kz,
    );
    let l1 = (ux * ux + uy * uy + uz * uz).sqrt();
    let l2 = (vx * vx + vy * vy + vz * vz).sqrt();
    let reach = ((x - hx).hypot(y - hy).hypot(z - hz))
        .max((l1 - l2).abs() + 1e-4)
        .min((l1 + l2) * 0.9995);
    let now = ((ux * vx + uy * vy + uz * vz) / (l1 * l2))
        .max(-1.0)
        .min(1.0)
        .acos();
    let want = ((l1 * l1 + l2 * l2 - reach * reach) / (2.0 * l1 * l2))
        .max(-1.0)
        .min(1.0)
        .acos();
    // The knee's axis: across the leg's own plane, or for a straight leg the thigh's side axis (the knee bends back).
    let (mut nx, mut ny, mut nz) = (uy * vz - uz * vy, uz * vx - ux * vz, ux * vy - uy * vx);
    let mut n = nx.hypot(ny).hypot(nz);
    let mut axis = [0f32; 3];
    if n < 1e-4 * l1 * l2 {
        rotate(
            f(leg[9]),
            f(leg[10]),
            f(leg[11]),
            f(leg[12]),
            -1.0,
            0.0,
            0.0,
            &mut axis,
            0,
        );
        (nx, ny, nz, n) = (f(axis[0]), f(axis[1]), f(axis[2]), 1.0);
    }
    (nx, ny, nz) = (nx / n, ny / n, nz / n);
    let bend = want - now;
    // The ankle after the bend (v turned about the knee's axis), then the whole leg turned at the hip onto the point.
    let (sb, cb) = ((bend / 2.0).sin(), (bend / 2.0).cos());
    let mut at = [0f32; 3];
    rotate(nx * sb, ny * sb, nz * sb, cb, vx, vy, vz, &mut at, 0);
    let (ax, ay, az) = (kx + f(at[0]) - hx, ky + f(at[1]) - hy, kz + f(at[2]) - hz);
    let (tx, ty, tz) = (x - hx, y - hy, z - hz);
    let (mut rx, mut ry, mut rz) = (ay * tz - az * ty, az * tx - ax * tz, ax * ty - ay * tx);
    let r = rx.hypot(ry).hypot(rz);
    let turn = if r > 1e-9 {
        r.atan2(ax * tx + ay * ty + az * tz)
    } else {
        0.0
    };
    if r > 1e-9 {
        (rx, ry, rz) = (rx / r, ry / r, rz / r);
    } else {
        (rx, ry, rz) = (1.0, 0.0, 0.0);
    }
    let (thigh, calf, foot) = if side == 1 {
        (b["thigh_r"], b["calf_r"], b["foot_r"])
    } else {
        (b["thigh_l"], b["calf_l"], b["foot_l"])
    };
    // (The calf's bend is about the knee's axis as the hip's turn leaves it; the foot is turned back by both.)
    let (st, ct) = ((turn / 2.0).sin(), (turn / 2.0).cos());
    rotate(rx * st, ry * st, rz * st, ct, nx, ny, nz, &mut axis, 0);
    add_rotation(add, thigh, rx, ry, rz, turn);
    add_rotation(add, calf, f(axis[0]), f(axis[1]), f(axis[2]), bend);
    add_rotation(add, foot, f(axis[0]), f(axis[1]), f(axis[2]), -bend);
    add_rotation(add, foot, rx, ry, rz, -turn);
}

/// The feet where a start or a stop wants them this frame (`Stride`), at `w` of the fade (0..1, not eased): the
/// fade's pose (`q`, `pelvis`, with the additive layer `add` on it; the legs faded by `leg_weight`) with each leg put
/// (`leg_to`) on its ankle's point. `goal_q`, `goal_pelvis`: the pose faded to, alone. `place`: the body's place (m,
/// world), its rotation (a quaternion), its scale, and how far it went over the floor this frame (x, z), 10 numbers:
/// the points are kept in the world, so a body still creeping to its place leaves the feet where they are.
///
/// Stopping: before its step a foot is where it stood as the fade began; over its step it goes from there to where the
/// pose faded to has it, lifted on an arc; after, it is there (the pelvis still fading over it). Starting: the foot
/// the gait stands on is where the gait has it (still on the floor: the gait goes on by the way gone) and as far from
/// there as it stood when the fade began, less and less over the fade (a few centimetres).
#[allow(clippy::too_many_arguments)]
pub fn leg_pin(
    set: &CharacterSet,
    body: &BodyData,
    s: &mut Stride,
    w: f64,
    q: &[f32],
    pelvis: &[f32],
    goal_q: &[f32],
    goal_pelvis: &[f32],
    add: &mut Additive,
    place: &[f32; 10],
) {
    if s.kind == 0 || w >= 1.0 {
        return;
    }
    let (px, py, pz, qx, qy, qz, qw, scale) = (
        f(place[0]),
        f(place[1]),
        f(place[2]),
        f(place[3]),
        f(place[4]),
        f(place[5]),
        f(place[6]),
        f(place[7]),
    );
    s.place = *place;
    let mut leg = [0f32; 13];
    let mut goal = [0f32; 13];
    let mut to = [0f32; 3];
    if !s.held {
        for side in 0..2 {
            // Where the ankle is as the fade begins (its pose is still the one faded from), in the world.
            leg_pose(set, body, q, pelvis, Some(add), side, &mut leg);
            rotate(
                qx,
                qy,
                qz,
                qw,
                f(leg[6]) * scale,
                f(leg[7]) * scale,
                f(leg[8]) * scale,
                &mut to,
                0,
            );
            s.from[side * 3] = (f(to[0]) + px) as f32;
            s.from[side * 3 + 1] = (f(to[1]) + py) as f32;
            s.from[side * 3 + 2] = (f(to[2]) + pz) as f32;
            if s.kind == 1 {
                // Starting: from where the gait has it now to where it stood before this frame's way (the stand
                // was carried along by it, the gait's foot was not).
                leg_pose(set, body, goal_q, goal_pelvis, Some(add), side, &mut goal);
                rotate(
                    qx,
                    qy,
                    qz,
                    qw,
                    f(goal[6]) * scale,
                    f(goal[7]) * scale,
                    f(goal[8]) * scale,
                    &mut to,
                    0,
                );
                s.from[side * 3] = (f(s.from[side * 3]) - (f(to[0]) + px + f(place[8]))) as f32;
                s.from[side * 3 + 1] = (f(s.from[side * 3 + 1]) - (f(to[1]) + py)) as f32;
                s.from[side * 3 + 2] =
                    (f(s.from[side * 3 + 2]) - (f(to[2]) + pz + f(place[9]))) as f32;
            }
        }
        s.held = true;
    }
    for side in 0..2 {
        let (x, y, z);
        if s.kind == 1 {
            // (The other foot is the one that steps off: the fade's own.)
            if side != s.first {
                continue;
            }
            leg_pose(set, body, goal_q, goal_pelvis, Some(add), side, &mut goal);
            let left = (1.0 - smooth(w)) / scale;
            rotate(
                -qx,
                -qy,
                -qz,
                qw,
                f(s.from[side * 3]) * left,
                f(s.from[side * 3 + 1]) * left,
                f(s.from[side * 3 + 2]) * left,
                &mut to,
                0,
            );
            (x, y, z) = (
                f(goal[6]) + f(to[0]),
                f(goal[7]) + f(to[1]),
                f(goal[8]) + f(to[2]),
            );
        } else {
            // Where it stood, in the body's frame now; over its own step, on to where the pose faded to has it.
            let a = along(s, side, w);
            rotate(
                -qx,
                -qy,
                -qz,
                qw,
                f(s.from[side * 3]) - px,
                f(s.from[side * 3 + 1]) - py,
                f(s.from[side * 3 + 2]) - pz,
                &mut to,
                0,
            );
            let (mut xx, mut yy, mut zz) = (f(to[0]) / scale, f(to[1]) / scale, f(to[2]) / scale);
            if a > 0.0 {
                leg_pose(set, body, goal_q, goal_pelvis, Some(add), side, &mut goal);
                let e = smooth(a);
                xx += (f(goal[6]) - xx) * e;
                yy += (f(goal[7]) - yy) * e + s.lift[side] * (std::f64::consts::PI * a).sin();
                zz += (f(goal[8]) - zz) * e;
            }
            (x, y, z) = (xx, yy, zz);
        }
        leg_to(set, body, q, pelvis, add, side, x, y, z);
    }
}

/// The rotations `leg_pin` added to `add` for the legs, taken into the pose `q` itself (each leg bone's own rotation
/// with its share of them) and out of `add`: the pose as drawn, for a fade cut short to hold and fade on from
/// (`residents` `holdFade`). `add` has nothing else on it.
pub fn leg_bake(set: &CharacterSet, q: &mut [f32], add: &mut Additive) {
    if !add.active {
        return;
    }
    let b = &set.bone;
    let a = &mut add.q;
    let mut lq = [0f32; 4];
    for side in 0..2 {
        let foot = if side == 1 { b["foot_r"] } else { b["foot_l"] };
        let calf = set.parents[foot] as usize;
        let thigh = set.parents[calf] as usize;
        // The rotation over the thigh: the root's and the pelvis'.
        let mut wq = [0.0f32, 0.0, 0.0, 1.0];
        let mut depth = 0;
        let mut k = set.parents[thigh];
        while k >= 0 {
            depth += 1;
            k = set.parents[k as usize];
        }
        for d in (1..=depth).rev() {
            let mut bone = thigh;
            for _ in 0..d {
                bone = set.parents[bone] as usize;
            }
            qmul(
                f(wq[0]),
                f(wq[1]),
                f(wq[2]),
                f(wq[3]),
                f(q[bone * 4]),
                f(q[bone * 4 + 1]),
                f(q[bone * 4 + 2]),
                f(q[bone * 4 + 3]),
                &mut lq,
                0,
            );
            wq = lq;
        }
        for bone in [thigh, calf, foot] {
            let o = bone * 4;
            // As `skin` has it: the bone's rotation is its addition times its parent's times its own. Its own,
            // with the addition in it: the parent's undone from that.
            qmul(
                f(wq[0]),
                f(wq[1]),
                f(wq[2]),
                f(wq[3]),
                f(q[o]),
                f(q[o + 1]),
                f(q[o + 2]),
                f(q[o + 3]),
                &mut lq,
                0,
            );
            let (cx, cy, cz, cw) = (-f(wq[0]), -f(wq[1]), -f(wq[2]), f(wq[3]));
            qmul(
                f(a[o]),
                f(a[o + 1]),
                f(a[o + 2]),
                f(a[o + 3]),
                f(lq[0]),
                f(lq[1]),
                f(lq[2]),
                f(lq[3]),
                &mut wq,
                0,
            );
            qmul(cx, cy, cz, cw, f(wq[0]), f(wq[1]), f(wq[2]), f(wq[3]), q, o);
            a[o] = 0.0;
            a[o + 1] = 0.0;
            a[o + 2] = 0.0;
            a[o + 3] = 1.0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};
    use crate::characters::pose::{make_additive, sample_clip};

    fn close(what: &str, got: &[f32], want: &serde_json::Value, tol: f64) {
        let want = want.as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{what} length");
        for (i, w) in want.iter().enumerate() {
            let w = w.as_f64().unwrap();
            assert!(
                (f64::from(got[i]) - w).abs() <= tol * (1.0 + w.abs()),
                "{what}[{i}]: {} against {w}",
                got[i]
            );
        }
    }

    /// The start and stop of a walk (`gaitPhase`, `strideStop`, `legWeight`, `legPin`, `legBake`, `legPose`) against
    /// the TS's (tests/golden/make_misc.ts `stride`).
    #[test]
    fn strides_equal_the_ts() {
        let set = set_with_child();
        let g = &misc()["stride"];
        let body = set.bodies.get("male").unwrap();
        let nb = set.bones.len();
        let mut cache = StrideCache::default();
        let (mut sq, mut sp0) = (vec![0f32; nb * 4], [0f32; 3]);
        sample_clip(&set, set.clips.get("idle").unwrap(), 0.3, &mut sq, &mut sp0);
        let mut stand = [0f32; 6];
        ankles(&set, body, &sq, &sp0, &mut stand);
        close("standAnkles", &stand, &g["standAnkles"], 1e-6);
        let mut on = [0f32; 2];
        let phase = gait_phase(
            &mut cache,
            &set,
            body,
            set.clips.get("walk").unwrap(),
            &stand,
            &mut on,
        );
        assert!(
            (phase - g["phase"].as_f64().unwrap()).abs() < 1e-5,
            "phase {phase}"
        );
        close("on", &on, &g["on"], 1e-5);
        let (mut wq, mut wp) = (vec![0f32; nb * 4], [0f32; 3]);
        sample_clip(&set, set.clips.get("walk").unwrap(), 0.45, &mut wq, &mut wp);
        let mut walk = [0f32; 6];
        ankles(&set, body, &wq, &wp, &mut walk);
        close("walkAnkles", &walk, &g["walkAnkles"], 1e-6);
        let mut st = new_stride();
        let fade = stride_stop(&mut st, &mut cache, &set, body, &walk, &stand, 0.9, 0.25);
        assert!(
            (fade - g["fadeLen"].as_f64().unwrap()).abs() < 1e-9,
            "fade {fade}"
        );
        let ss = &g["stopState"];
        assert_eq!(
            (st.kind as u64, st.first as u64),
            (ss["kind"].as_u64().unwrap(), ss["first"].as_u64().unwrap())
        );
        assert!((st.split - ss["split"].as_f64().unwrap()).abs() < 1e-12);
        for k in 0..2 {
            assert!((st.lift[k] - ss["lift"][k].as_f64().unwrap()).abs() < 1e-12);
        }
        for (i, w) in [0.0, 0.3, 0.6, 0.9].iter().enumerate() {
            for side in 0..2 {
                assert!(
                    (leg_weight(&st, side, *w) - g["weights"][i][side].as_f64().unwrap()).abs()
                        < 1e-12,
                    "weight {i} {side}"
                );
            }
        }
        let mut add = make_additive(nb);
        let place = [
            1.2f32,
            0.1,
            -0.7,
            0.0,
            0.4f32.sin(),
            0.0,
            0.4f32.cos(),
            1.05,
            0.01,
            -0.02,
        ];
        for (n, w) in [0.2, 0.5].iter().enumerate() {
            leg_pin(
                &set, body, &mut st, *w, &sq, &sp0, &wq, &wp, &mut add, &place,
            );
            close(
                &format!("pinned add {n}"),
                &add.q,
                &g["pinned"][n * 2],
                1e-4,
            );
            close(
                &format!("pinned from {n}"),
                &st.from,
                &g["pinned"][n * 2 + 1],
                1e-4,
            );
        }
        let mut baked = sq.clone();
        leg_bake(&set, &mut baked, &mut add);
        close("qBaked", &baked, &g["qBaked"], 1e-4);
        close("addQ", &add.q, &g["addQ"], 1e-6);
        let mut st2 = new_stride();
        stride_start(&mut st2, 1, 0.05, 0.25);
        assert_eq!(
            (st2.kind as u64, st2.first as u64),
            (
                g["startState"]["kind"].as_u64().unwrap(),
                g["startState"]["first"].as_u64().unwrap()
            )
        );
        assert!((st2.legs - g["startState"]["legs"].as_f64().unwrap()).abs() < 1e-12);
        let mut add_s = make_additive(nb);
        leg_pin(
            &set, body, &mut st2, 0.4, &sq, &sp0, &wq, &wp, &mut add_s, &place,
        );
        close("startAdd", &add_s.q, &g["startAdd"], 1e-4);
        close("startFrom", &st2.from, &g["startFrom"], 1e-4);
        let mut leg = [0f32; 13];
        leg_pose(&set, body, &wq, &wp, Some(&add_s), 1, &mut leg);
        close("legOut", &leg, &g["legOut"], 1e-4);
    }
}
