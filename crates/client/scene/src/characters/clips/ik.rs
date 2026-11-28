//! Helpers for the clips: rotation matrices and the DSL's Euler angles, forward kinematics of a pose on the
//! reference skeleton, and two-bone IK for the arms and legs: a port of characters/clips/ik.ts (S-03). Everything
//! works in model space of the reference skeleton (metres, +z forward, the resident's left at -x) and only while
//! the clips bake.

use super::dsl::{PoseSpec, Rot, Vec3, WRITTEN, reached, reference};
use client_base::noise::smooth;

/// A 3x3 rotation, row-major.
pub type M3 = [f64; 9];

const R2D: f64 = 180.0 / std::f64::consts::PI;
const D2R: f64 = std::f64::consts::PI / 180.0;

pub const I3: M3 = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];

pub fn mul(a: &M3, b: &M3) -> M3 {
    let mut o = [0.0; 9];
    for r in 0..3 {
        for c in 0..3 {
            o[r * 3 + c] = a[r * 3] * b[c] + a[r * 3 + 1] * b[3 + c] + a[r * 3 + 2] * b[6 + c];
        }
    }
    o
}

pub fn tr(a: &M3) -> M3 {
    [a[0], a[3], a[6], a[1], a[4], a[7], a[2], a[5], a[8]]
}

pub fn apply(m: &M3, v: Vec3) -> Vec3 {
    [
        m[0] * v[0] + m[1] * v[1] + m[2] * v[2],
        m[3] * v[0] + m[4] * v[1] + m[5] * v[2],
        m[6] * v[0] + m[7] * v[1] + m[8] * v[2],
    ]
}

/// Rotation by `deg` about `axis` (right-handed about the axis, as the clips' quaternions).
pub fn axis_angle(axis: Vec3, deg: f64) -> M3 {
    let [x, y, z] = norm(axis);
    let c = (deg * D2R).cos();
    let s = (deg * D2R).sin();
    let t = 1.0 - c;
    [
        t * x * x + c,
        t * x * y - s * z,
        t * x * z + s * y,
        t * x * y + s * z,
        t * y * y + c,
        t * y * z - s * x,
        t * x * z - s * y,
        t * y * z + s * x,
        t * z * z + c,
    ]
}

/// The matrix of DSL Euler angles (x applied first, then y, then z).
pub fn euler(e: Rot) -> M3 {
    mul(
        &axis_angle([0.0, 0.0, 1.0], e[2]),
        &mul(
            &axis_angle([0.0, 1.0, 0.0], e[1]),
            &axis_angle([1.0, 0.0, 0.0], e[0]),
        ),
    )
}

/// DSL Euler angles of a rotation.
pub fn to_euler(m: &M3) -> Rot {
    let sb = (-m[6]).min(1.0).max(-1.0);
    let b = sb.asin();
    if sb.abs() > 0.9999 {
        return [(-m[5]).atan2(m[4]) * R2D, b * R2D, 0.0];
    }
    [m[7].atan2(m[8]) * R2D, b * R2D, m[3].atan2(m[0]) * R2D]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add_v(a: Vec3, b: Vec3, k: f64) -> Vec3 {
    [a[0] + b[0] * k, a[1] + b[1] * k, a[2] + b[2] * k]
}
pub fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
pub fn len(a: Vec3) -> f64 {
    (a[0] * a[0] + a[1] * a[1] + a[2] * a[2]).sqrt()
}
pub fn norm(a: Vec3) -> Vec3 {
    let l = len(a);
    let l = if l == 0.0 || l.is_nan() { 1.0 } else { l };
    [a[0] / l, a[1] / l, a[2] / l]
}

/// A pose's Euler angles for one bone (a side-less key mirrored onto the right: x, -y, -z).
pub fn angles_of(spec: &PoseSpec, bone: &str) -> Rot {
    if let Some(own) = spec.get(bone) {
        return own;
    }
    let Some(base_name) = bone.strip_suffix("_l").or_else(|| bone.strip_suffix("_r")) else {
        return [0.0; 3];
    };
    let Some(base) = spec.get(base_name) else {
        return [0.0; 3];
    };
    if bone.ends_with("_l") {
        base
    } else {
        [base[0], -base[1], -base[2]]
    }
}

/// World rotation and joint position of a bone in a pose (reference skeleton, model space).
pub fn world(spec: &PoseSpec, bone: &str) -> (M3, Vec3) {
    let r = reference();
    let mut chain: Vec<String> = Vec::new();
    let mut b = bone.to_string();
    while !b.is_empty() {
        chain.insert(0, b.clone());
        b = r.parent(&b).to_string();
    }
    let mut rot = I3;
    let mut p = [0.0; 3];
    let mut rest_parent = [0.0; 3];
    for b in &chain {
        let rest = r.joint(b);
        p = add_v(p, apply(&rot, sub(rest, rest_parent)), 1.0);
        if b == "pelvis"
            && let Some(m) = spec.mv
        {
            p = add_v(p, m, 1.0);
        }
        rot = mul(&rot, &euler(angles_of(spec, b)));
        rest_parent = rest;
    }
    (rot, p)
}

/// A point given in a bone's rest frame (an offset from its joint), in the pose (model space). One on the head is
/// given on the head the clips were written on and scaled to the reference's.
pub fn point_on(spec: &PoseSpec, bone: &str, offset: Vec3) -> Vec3 {
    let (r, p) = world(spec, bone);
    let k = if bone == "Head" {
        reference().head
    } else {
        1.0
    };
    add_v(
        p,
        apply(&r, [offset[0] * k, offset[1] * k, offset[2] * k]),
        1.0,
    )
}

/// A place on or before the upper body (model space, standing upright), given on the body the clips' numbers were
/// written on, on the reference's.
pub fn on_body(v: Vec3) -> Vec3 {
    let r = reference();
    let up = v[1] - WRITTEN.pelvis;
    if up <= 0.0 {
        return v;
    }
    let y = if up <= WRITTEN.torso {
        up * r.torso
    } else {
        WRITTEN.torso * r.torso + (up - WRITTEN.torso) * r.head
    };
    [v[0], WRITTEN.pelvis + y, v[2]]
}

/// Two-bone IK: the world rotation of the first bone and the local rotation of the second that put the end at
/// `target`, bending about the hinge `h0`, the middle joint towards `pole`.
fn two_bone(
    limb: &str,
    root: Vec3,
    target: Vec3,
    l1: f64,
    l2: f64,
    u0: Vec3,
    v0: Vec3,
    h0: Vec3,
    pole: Vec3,
) -> (M3, f64) {
    let d = sub(target, root);
    let want = len(d);
    reached(limb, want, l1, l2);
    let dist = ((l1 - l2).abs() + 1e-4).max(want.min((l1 + l2) * 0.9995));
    let dir = norm(d);
    let a = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist))
        .min(1.0)
        .max(-1.0)
        .acos();
    let dp = dot(dir, pole);
    let mut perp = sub(pole, [dir[0] * dp, dir[1] * dp, dir[2] * dp]);
    if len(perp) < 1e-6 {
        perp = norm(cross(dir, [1.0, 0.0, 0.0]));
    }
    perp = norm(perp);
    let u = norm(add_v(
        [dir[0] * a.cos(), dir[1] * a.cos(), dir[2] * a.cos()],
        perp,
        a.sin(),
    ));
    let elbow = add_v(root, u, l1);
    let w = norm(sub(add_v(root, dir, dist), elbow));
    let mut h = cross(u, w);
    h = if len(h) > 1e-5 {
        norm(h)
    } else {
        norm(cross(perp, u))
    };
    let dh = dot(u0, h0);
    let h0n = norm(sub(h0, [u0[0] * dh, u0[1] * dh, u0[2] * dh]));
    let f0 = [u0, h0n, cross(u0, h0n)];
    let f1 = [u, h, cross(u, h)];
    // r1 = F1 * F0^T (columns are the frame vectors).
    let mut r1 = [0.0; 9];
    for r in 0..3 {
        for c in 0..3 {
            r1[r * 3 + c] = f1[0][r] * f0[0][c] + f1[1][r] * f0[1][c] + f1[2][r] * f0[2][c];
        }
    }
    let v = apply(&r1, v0);
    let bend = dot(cross(v, w), h).atan2(dot(v, w)) * R2D;
    (r1, bend)
}

#[derive(Clone, Copy, Default)]
pub struct ArmOptions {
    /// Where the elbow points (model space direction); default down, back and out.
    pub pole: Option<Vec3>,
    /// Forearm roll (degrees): + turns the palm down when the forearm points forward.
    pub pronate: Option<f64>,
    /// The hand's own rotation (DSL Euler, before the forearm roll); default: the pose's.
    pub hand: Option<Rot>,
    /// `target` is the palm centre (`grip`) rather than the wrist joint.
    pub palm: bool,
}

impl ArmOptions {
    pub fn new() -> ArmOptions {
        ArmOptions::default()
    }
    pub fn pole(mut self, p: Vec3) -> ArmOptions {
        self.pole = Some(p);
        self
    }
    pub fn pronate(mut self, p: f64) -> ArmOptions {
        self.pronate = Some(p);
        self
    }
    pub fn hand(mut self, h: Rot) -> ArmOptions {
        self.hand = Some(h);
        self
    }
    pub fn palm(mut self) -> ArmOptions {
        self.palm = true;
        self
    }
}

/// Upper arm, forearm and hand rotations that put the wrist (or palm) of arm `side` at `target` (model space,
/// reference skeleton) in `spec`'s pose (its spine and clavicle).
pub fn arm_ik(side: char, target: Vec3, spec: &PoseSpec, o: ArmOptions) -> PoseSpec {
    let r = reference();
    let sx = if side == 'l' { -1.0 } else { 1.0 };
    let s = r.joint(&format!("upperarm_{side}"));
    let e = r.joint(&format!("lowerarm_{side}"));
    let w = r.joint(&format!("hand_{side}"));
    let u0 = norm(sub(e, s));
    let v0 = norm(sub(w, e));
    let h0 = norm(cross(u0, [0.0, 0.0, 1.0]));
    let (clav_r, _) = world(spec, &format!("clavicle_{side}"));
    let (_, root) = world(spec, &format!("upperarm_{side}"));
    let pole = o.pole.unwrap_or([0.35 * sx, -0.6, -0.7]);
    let twist = o.pronate.unwrap_or(0.0) * sx;
    let hand_rot = euler(
        o.hand
            .unwrap_or_else(|| angles_of(spec, &format!("hand_{side}"))),
    );
    let hand_local = mul(&axis_angle(v0, twist * 0.4), &hand_rot);
    let mut goal = target;
    let mut out = PoseSpec::new();
    for _pass in 0..(if o.palm { 3 } else { 1 }) {
        let (r1, bend) = two_bone(
            &format!("arm_{side}"),
            root,
            goal,
            len(sub(e, s)),
            len(sub(w, e)),
            u0,
            v0,
            h0,
            pole,
        );
        let upper = mul(&tr(&clav_r), &r1);
        let lower = mul(&axis_angle(h0, bend), &axis_angle(v0, twist * 0.6));
        out = PoseSpec::new()
            .with(format!("upperarm_{side}"), to_euler(&upper))
            .with(format!("lowerarm_{side}"), to_euler(&lower))
            .with(format!("hand_{side}"), to_euler(&hand_local));
        if o.palm {
            // Move the wrist target so the palm centre lands on `target`.
            let hand_world = mul(&mul(&r1, &lower), &hand_local);
            let g = [r.grip[0] * -sx, r.grip[1], r.grip[2]];
            goal = sub(target, apply(&hand_world, g));
        }
    }
    out
}

#[derive(Clone, Copy, Default)]
pub struct LegOptions {
    /// Where the knee points (model space direction); default forward and a touch out.
    pub pole: Option<Vec3>,
    /// The foot's world rotation (DSL Euler; default level).
    pub foot: Option<Rot>,
    /// Solved as if the hip joint were this much further out to its side of the pelvis (m, its frame).
    pub wide: Option<f64>,
}

impl LegOptions {
    pub fn foot(f: Rot) -> LegOptions {
        LegOptions {
            foot: Some(f),
            ..LegOptions::default()
        }
    }
}

/// Thigh, calf and foot rotations that put the ankle of leg `side` at its rest position + `ankle` (model space,
/// reference skeleton) in `spec`'s pose (its pelvis rotation and `move`).
pub fn foot_ik(side: char, ankle: Vec3, spec: &PoseSpec, o: LegOptions) -> PoseSpec {
    let r = reference();
    let sx = if side == 'l' { -1.0 } else { 1.0 };
    let h = r.joint(&format!("thigh_{side}"));
    let k = r.joint(&format!("calf_{side}"));
    let a = r.joint(&format!("foot_{side}"));
    let (pelvis_r, _) = world(spec, "pelvis");
    let root = add_v(
        world(spec, &format!("thigh_{side}")).1,
        apply(&pelvis_r, [sx * o.wide.unwrap_or(0.0), 0.0, 0.0]),
        1.0,
    );
    let (r1, bend) = two_bone(
        &format!("leg_{side}"),
        root,
        add_v(a, ankle, 1.0),
        r.thigh,
        r.shin,
        norm(sub(k, h)),
        norm(sub(a, k)),
        [1.0, 0.0, 0.0],
        o.pole.unwrap_or([0.12 * sx, 0.0, 1.0]),
    );
    let calf = axis_angle([1.0, 0.0, 0.0], bend);
    let foot = mul(
        &tr(&mul(&r1, &calf)),
        &euler(o.foot.unwrap_or([0.0, 0.0, 0.0])),
    );
    PoseSpec::new()
        .with(format!("thigh_{side}"), to_euler(&mul(&tr(&pelvis_r), &r1)))
        .with(format!("calf_{side}"), to_euler(&calf))
        .with(format!("foot_{side}"), to_euler(&foot))
}

/// Both legs with the feet at their rest places + offsets (mirrored x for the right by default).
pub fn legs(
    spec: &PoseSpec,
    left: Vec3,
    right: Option<Vec3>,
    l: LegOptions,
    r: LegOptions,
) -> PoseSpec {
    let right = right.unwrap_or([-left[0], left[1], left[2]]);
    foot_ik('l', left, spec, l).merge(foot_ik('r', right, spec, r))
}

/// Upper arm rotation hanging the arm: out from the side by `out` degrees, then raised forward by `fwd` and turned
/// about its length by `roll`.
pub fn hang(side: char, fwd: f64, out: f64) -> Rot {
    hang_roll(side, fwd, out, 0.0)
}

/// `hang` turned about the arm's length by `roll`.
pub fn hang_roll(side: char, fwd: f64, out: f64, roll: f64) -> Rot {
    let sx = if side == 'l' { -1.0 } else { 1.0 };
    let r = reference();
    // From the A-pose (45 degrees out) down to `out`, roll about the arm, then raise forward.
    let down = axis_angle([0.0, 0.0, 1.0], (45.0 - out) * -sx);
    let arm = norm(apply(
        &down,
        norm(sub(
            r.joint(&format!("lowerarm_{side}")),
            r.joint(&format!("upperarm_{side}")),
        )),
    ));
    to_euler(&mul(
        &axis_angle([1.0, 0.0, 0.0], -fwd),
        &mul(&axis_angle(arm, roll * -sx), &down),
    ))
}

/// Forearm rotation bending the elbow by `deg` (about its true hinge, forward from the hanging arm), rolled by
/// `pronate` (+ turns the palm down).
pub fn elbow(side: char, deg: f64, pronate: f64) -> Rot {
    let r = reference();
    let sx = if side == 'l' { -1.0 } else { 1.0 };
    let u0 = norm(sub(
        r.joint(&format!("lowerarm_{side}")),
        r.joint(&format!("upperarm_{side}")),
    ));
    let v0 = norm(sub(
        r.joint(&format!("hand_{side}")),
        r.joint(&format!("lowerarm_{side}")),
    ));
    to_euler(&mul(
        &axis_angle(norm(cross(u0, [0.0, 0.0, 1.0])), deg),
        &axis_angle(v0, pronate * sx),
    ))
}

/// Hand rotation at the wrist: `flex` towards the palm, `dev` towards the thumb, `roll` about the hand.
pub fn wrist(side: char, flex: f64, dev: f64) -> Rot {
    wrist_roll(side, flex, dev, 0.0)
}

/// `wrist` with a roll about the hand.
pub fn wrist_roll(side: char, flex: f64, dev: f64, roll: f64) -> Rot {
    let r = reference();
    let sx = if side == 'l' { -1.0 } else { 1.0 };
    let v0 = norm(sub(
        r.joint(&format!("fingers_01_{side}")),
        r.joint(&format!("hand_{side}")),
    ));
    let h0 = norm(cross(v0, [0.0, 0.0, 1.0]));
    to_euler(&mul(
        &axis_angle(v0, roll * sx),
        &mul(
            &axis_angle(h0, dev),
            &axis_angle([0.0, 0.0, 1.0], flex * -sx),
        ),
    ))
}

/// A clamped smoothstep ramp from a to b.
pub fn ramp(t: f64, a: f64, b: f64) -> f64 {
    smooth((t - a) / (b - a))
}
/// Linear interpolation of vectors.
pub fn lerp_v(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}
/// A direction in the clip's frame turned by `yaw` degrees.
pub fn turned(v: Vec3, yaw: f64) -> Vec3 {
    let a = (yaw * std::f64::consts::PI) / 180.0;
    [
        v[0] * a.cos() + v[2] * a.sin(),
        v[1],
        -v[0] * a.sin() + v[2] * a.cos(),
    ]
}
