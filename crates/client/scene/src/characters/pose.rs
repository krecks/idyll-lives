//! Allocation-free pose maths for the character rig: clip sampling, blending, retargeting onto a body, procedural
//! additive rotations and skinning matrices: a port of characters/pose.ts (S-03).
//!
//! Quaternions are (x, y, z, w) in flat `f32` slices; skinning matrices are written column-major, one 4x4 per bone, or
//! into the pose texture as three rows a bone (`char_layout::BONE_TEXELS`). The TS computes in doubles and stores into
//! `Float32Array`s: so does this (every read is widened, every store rounded), so the values are the same.

use super::data::{BodyData, CharacterSet, Clip};
use crate::char_layout::BONE_FLOATS;
use std::collections::HashMap;

const INV: f64 = 1.0 / 32767.0;

fn f(v: f32) -> f64 {
    f64::from(v)
}

/// Samples `clip` at `time` (seconds) into `out_q` (bones * 4) and `out_pelvis` (3).
pub fn sample_clip(
    set: &CharacterSet,
    clip: &Clip,
    time: f64,
    out_q: &mut [f32],
    out_pelvis: &mut [f32],
) {
    let nb = set.clip_bones;
    // Bones the clips don't store (the face) stay at rest (identity local rotation).
    let mut k = nb * 4;
    while k < out_q.len() {
        out_q[k] = 0.0;
        out_q[k + 1] = 0.0;
        out_q[k + 2] = 0.0;
        out_q[k + 3] = 1.0;
        k += 4;
    }
    let n = clip.frames as f64;
    let mut fr = time * set.fps;
    if clip.looped {
        fr %= n;
        if fr < 0.0 {
            fr += n;
        }
    } else {
        fr = fr.max(0.0).min(n - 1.0);
    }
    let i0 = fr.floor() as usize;
    let i1 = if clip.looped {
        (i0 + 1) % clip.frames
    } else {
        (i0 + 1).min(clip.frames - 1)
    };
    let t = fr - i0 as f64;
    let q = &clip.q;
    let a = i0 * nb * 4;
    let b = i1 * nb * 4;
    for k in 0..nb {
        let o = k * 4;
        let mut x = f64::from(q[a + o]) * INV;
        let mut y = f64::from(q[a + o + 1]) * INV;
        let mut z = f64::from(q[a + o + 2]) * INV;
        let mut w = f64::from(q[a + o + 3]) * INV;
        if t > 0.0 {
            let mut x1 = f64::from(q[b + o]) * INV;
            let mut y1 = f64::from(q[b + o + 1]) * INV;
            let mut z1 = f64::from(q[b + o + 2]) * INV;
            let mut w1 = f64::from(q[b + o + 3]) * INV;
            if x * x1 + y * y1 + z * z1 + w * w1 < 0.0 {
                x1 = -x1;
                y1 = -y1;
                z1 = -z1;
                w1 = -w1;
            }
            x += (x1 - x) * t;
            y += (y1 - y) * t;
            z += (z1 - z) * t;
            w += (w1 - w) * t;
        }
        let l = 1.0 / (x * x + y * y + z * z + w * w).sqrt();
        out_q[o] = (x * l) as f32;
        out_q[o + 1] = (y * l) as f32;
        out_q[o + 2] = (z * l) as f32;
        out_q[o + 3] = (w * l) as f32;
    }
    let p = &clip.pelvis;
    let pv = |i: usize, k: usize| f64::from(p[i * 3 + k]);
    for k in 0..3 {
        out_pelvis[k] = (pv(i0, k) + (pv(i1, k) - pv(i0, k)) * t) as f32;
    }
}

/// Blends `b` into `a` in place: a = nlerp(a, b, w * mask[bone]) (mask optional), pelvis by `w`.
pub fn blend_into(
    a: &mut [f32],
    a_pelvis: &mut [f32],
    b: &[f32],
    b_pelvis: &[f32],
    w: f64,
    mask: Option<&[f32]>,
) {
    if w <= 0.0 {
        return;
    }
    let nb = a.len() / 4;
    for k in 0..nb {
        let t = match mask {
            Some(m) => w * f(m[k]),
            None => w,
        };
        if t <= 0.0 {
            continue;
        }
        let o = k * 4;
        let (mut x1, mut y1, mut z1, mut w1) = (f(b[o]), f(b[o + 1]), f(b[o + 2]), f(b[o + 3]));
        if f(a[o]) * x1 + f(a[o + 1]) * y1 + f(a[o + 2]) * z1 + f(a[o + 3]) * w1 < 0.0 {
            x1 = -x1;
            y1 = -y1;
            z1 = -z1;
            w1 = -w1;
        }
        let x = f(a[o]) + (x1 - f(a[o])) * t;
        let y = f(a[o + 1]) + (y1 - f(a[o + 1])) * t;
        let z = f(a[o + 2]) + (z1 - f(a[o + 2])) * t;
        let ww = f(a[o + 3]) + (w1 - f(a[o + 3])) * t;
        let l = 1.0 / (x * x + y * y + z * z + ww * ww).sqrt();
        a[o] = (x * l) as f32;
        a[o + 1] = (y * l) as f32;
        a[o + 2] = (z * l) as f32;
        a[o + 3] = (ww * l) as f32;
    }
    if mask.is_none() {
        for k in 0..3 {
            a_pelvis[k] = (f(a_pelvis[k]) + (f(b_pelvis[k]) - f(a_pelvis[k])) * w) as f32;
        }
    }
}

/// Hamilton product a * b written into out[o..o+3].
#[allow(clippy::too_many_arguments)]
pub fn qmul(
    ax: f64,
    ay: f64,
    az: f64,
    aw: f64,
    bx: f64,
    by: f64,
    bz: f64,
    bw: f64,
    out: &mut [f32],
    o: usize,
) {
    out[o] = (aw * bx + ax * bw + ay * bz - az * by) as f32;
    out[o + 1] = (aw * by - ax * bz + ay * bw + az * bx) as f32;
    out[o + 2] = (aw * bz + ax * by - ay * bx + az * bw) as f32;
    out[o + 3] = (aw * bw - ax * bx - ay * by - az * bz) as f32;
}

/// Additive model-space rotations applied while walking the hierarchy: for bone `b`, rotate its world orientation by
/// the quaternion `q[b]` (identity = no change), about the bone's own joint.
#[derive(Clone, Debug)]
pub struct Additive {
    /// bones * 4, identity where unused.
    pub q: Vec<f32>,
    /// Whether any bone has a non-identity entry (fast path).
    pub active: bool,
    /// Local rotations (bones * 4) applied after the clip's local rotation, in the bone's own frame: the face bones
    /// (whose rest frame is the head's), so expressions follow the head.
    pub local: Vec<f32>,
    pub local_active: bool,
}

pub fn make_additive(bones: usize) -> Additive {
    let mut q = vec![0f32; bones * 4];
    for i in 0..bones {
        q[i * 4 + 3] = 1.0;
    }
    Additive {
        local: q.clone(),
        q,
        active: false,
        local_active: false,
    }
}

fn reset_q(q: &mut [f32]) {
    for c in q.as_chunks_mut::<4>().0 {
        c[0] = 0.0;
        c[1] = 0.0;
        c[2] = 0.0;
        c[3] = 1.0;
    }
}

pub fn reset_additive(a: &mut Additive) {
    if a.active {
        reset_q(&mut a.q);
        a.active = false;
    }
    if a.local_active {
        reset_q(&mut a.local);
        a.local_active = false;
    }
}

/// Composes a local rotation (axis-angle in the bone's frame) onto `a.local` for bone `b`.
pub fn add_local(a: &mut Additive, b: usize, ax: f64, ay: f64, az: f64, angle: f64) {
    if angle == 0.0 {
        return;
    }
    let s = (angle / 2.0).sin();
    let c = (angle / 2.0).cos();
    let o = b * 4;
    let q = &mut a.local;
    let (x, y, z, w) = (f(q[o]), f(q[o + 1]), f(q[o + 2]), f(q[o + 3]));
    qmul(x, y, z, w, ax * s, ay * s, az * s, c, q, o);
    a.local_active = true;
}

/// Composes a model-space rotation (axis-angle, unit axis) onto `a` for bone `b`.
pub fn add_rotation(a: &mut Additive, b: usize, ax: f64, ay: f64, az: f64, angle: f64) {
    if angle == 0.0 {
        return;
    }
    let s = (angle / 2.0).sin();
    let c = (angle / 2.0).cos();
    let o = b * 4;
    let q = &mut a.q;
    let (x, y, z, w) = (f(q[o]), f(q[o + 1]), f(q[o + 2]), f(q[o + 3]));
    qmul(ax * s, ay * s, az * s, c, x, y, z, w, q, o);
    a.active = true;
}

/// Scratch buffers for `skin` (one set shared by every Sim; Sims are posed one after another).
pub struct PoseScratch {
    pub world_q: Vec<f32>,
    pub world_t: Vec<f32>,
    pub local_q: [f32; 4],
    girths: HashMap<String, Vec<f32>>,
}

impl PoseScratch {
    pub fn new(bones: usize) -> PoseScratch {
        PoseScratch {
            world_q: vec![0.0; bones * 4],
            world_t: vec![0.0; bones * 3],
            local_q: [0.0; 4],
            girths: HashMap::new(),
        }
    }
}

/// Placement of a Sim: position, orientation and uniform scale.
#[derive(Clone, Copy, Debug)]
pub struct Placement<'a> {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// Orientation quaternion.
    pub qx: f64,
    pub qy: f64,
    pub qz: f64,
    pub qw: f64,
    pub scale: f64,
    /// Head (and face) size relative to the body, scaled about the head joint (children: > 1).
    pub head: Option<f64>,
    /// Build (slim 0.85 .. broad 1.2): girth across the torso's and limbs' bones (see `girth`).
    pub build: Option<f64>,
    /// The eyeballs of the resident's own face (`identity.ts`): the right eye bone's joint moved by x, y, z (m, in the
    /// head's frame; the left's x mirrored) and both eyes larger by the fourth (of 1). None: as the body has them.
    pub eyes: Option<&'a [f32]>,
}

/// Share of the build's girth per bone: the torso takes it all, the neck half, the limbs 60%.
fn girth_share(name: &str) -> f64 {
    match name {
        "pelvis" | "spine_01" | "spine_02" | "spine_03" => 1.0,
        "neck_01" => 0.5,
        _ => {
            const LIMB: [&str; 5] = ["clavicle_", "upperarm_", "lowerarm_", "thigh_", "calf_"];
            if LIMB.iter().any(|p| name.starts_with(p)) {
                0.6
            } else {
                0.0
            }
        }
    }
}

/// Per bone: the unit axis towards its (first) child at rest and its share of the build's girth (4 per bone). Rest
/// frames are the identity, so the axis is the same in the bone's own space.
fn girth(set: &CharacterSet, body: &BodyData) -> Vec<f32> {
    let nb = set.bones.len();
    let mut g = vec![0f32; nb * 4];
    for b in 0..nb {
        let c = set.parents.iter().position(|&p| p == b as i32);
        let src = c.unwrap_or(b);
        let mut x = f(body.rest_t[src * 3]);
        let mut y = f(body.rest_t[src * 3 + 1]);
        let mut z = f(body.rest_t[src * 3 + 2]);
        let l = (x * x + y * y + z * z).sqrt();
        let l = if l == 0.0 { 1.0 } else { l };
        x /= l;
        y /= l;
        z /= l;
        g[b * 4] = x as f32;
        g[b * 4 + 1] = y as f32;
        g[b * 4 + 2] = z as f32;
        g[b * 4 + 3] = girth_share(&set.bones[b]) as f32;
    }
    g
}

/// out[o..o+2] = rotate(q, v).
#[allow(clippy::too_many_arguments)]
pub fn rotate(
    qx: f64,
    qy: f64,
    qz: f64,
    qw: f64,
    vx: f64,
    vy: f64,
    vz: f64,
    out: &mut [f32],
    o: usize,
) {
    // t = 2 * cross(q.xyz, v); v' = v + w * t + cross(q.xyz, t)
    let tx = 2.0 * (qy * vz - qz * vy);
    let ty = 2.0 * (qz * vx - qx * vz);
    let tz = 2.0 * (qx * vy - qy * vx);
    out[o] = (vx + qw * tx + (qy * tz - qz * ty)) as f32;
    out[o + 1] = (vy + qw * ty + (qz * tx - qx * tz)) as f32;
    out[o + 2] = (vz + qw * tz + (qx * ty - qy * tx)) as f32;
}

/// Retargets the source-space local rotations `src_q` / pelvis `src_pelvis` onto `body`, applies the additive
/// rotations and the placement, and writes one skinning matrix per bone into `out` at `offset` (floats): a
/// column-major 4x4 each, or (`rows`: a pose texture's row) its first three rows, `BONE_FLOATS` each (`bone_matrix`
/// reads one back). Also returns the head joint's world position in `head` (x, y, z).
#[allow(clippy::too_many_arguments)]
pub fn skin(
    set: &CharacterSet,
    body: &BodyData,
    src_q: &[f32],
    src_pelvis: &[f32],
    add: &Additive,
    place: &Placement,
    scratch: &mut PoseScratch,
    out: &mut [f32],
    offset: usize,
    head: &mut [f32],
    rows: bool,
) {
    let nb = set.bones.len();
    let parents = &set.parents;
    let (pre, post, rest_t, ibm) = (&body.pre, &body.post, &body.rest_t, &body.inverse_bind);
    let pelvis = set.bone["pelvis"];
    let sp = set.source_pelvis;
    let ps = body.pelvis_scale;
    let s = place.scale;
    // Placement rotation (applied to every bone).
    let (px, py, pz, pw) = (place.qx, place.qy, place.qz, place.qw);
    let eyes = place.eyes;
    let eye_l = if eyes.is_some() {
        set.bone.get("eye_l").map_or(-1, |v| *v as i64)
    } else {
        -1
    };
    let eye_r = if eyes.is_some() {
        set.bone.get("eye_r").map_or(-1, |v| *v as i64)
    } else {
        -1
    };
    let PoseScratch {
        world_q: wq,
        world_t: wt,
        local_q: lq,
        girths,
    } = scratch;

    for b in 0..nb {
        let o = b * 4;
        // local = pre * src * post
        qmul(
            f(pre[o]),
            f(pre[o + 1]),
            f(pre[o + 2]),
            f(pre[o + 3]),
            f(src_q[o]),
            f(src_q[o + 1]),
            f(src_q[o + 2]),
            f(src_q[o + 3]),
            lq,
            0,
        );
        let (ax, ay, az, aw) = (f(lq[0]), f(lq[1]), f(lq[2]), f(lq[3]));
        qmul(
            ax,
            ay,
            az,
            aw,
            f(post[o]),
            f(post[o + 1]),
            f(post[o + 2]),
            f(post[o + 3]),
            lq,
            0,
        );
        if add.local_active && add.local[o + 3] != 1.0 {
            let l = &add.local;
            let (bx, by, bz, bw) = (f(lq[0]), f(lq[1]), f(lq[2]), f(lq[3]));
            qmul(
                bx,
                by,
                bz,
                bw,
                f(l[o]),
                f(l[o + 1]),
                f(l[o + 2]),
                f(l[o + 3]),
                lq,
                0,
            );
        }
        let mut tx = f(rest_t[b * 3]);
        let mut ty = f(rest_t[b * 3 + 1]);
        let mut tz = f(rest_t[b * 3 + 2]);
        if b == pelvis {
            tx += (f(src_pelvis[0]) - sp[0]) * ps;
            ty += (f(src_pelvis[1]) - sp[1]) * ps;
            tz += (f(src_pelvis[2]) - sp[2]) * ps;
        } else if let Some(e) = eyes
            && (b as i64 == eye_l || b as i64 == eye_r)
        {
            // The resident's own eyes: set apart (or however its face moves them), in the head's frame.
            tx += if b as i64 == eye_r { f(e[0]) } else { -f(e[0]) };
            ty += f(e[1]);
            tz += f(e[2]);
        }
        let p = parents[b];
        // Parent world (placement for the root).
        let (qx, qy, qz, qw, ox, oy, oz, sc);
        if p < 0 {
            qx = px;
            qy = py;
            qz = pz;
            qw = pw;
            ox = place.x;
            oy = place.y;
            oz = place.z;
            sc = s;
        } else {
            let p = p as usize;
            qx = f(wq[p * 4]);
            qy = f(wq[p * 4 + 1]);
            qz = f(wq[p * 4 + 2]);
            qw = f(wq[p * 4 + 3]);
            ox = f(wt[p * 3]);
            oy = f(wt[p * 3 + 1]);
            oz = f(wt[p * 3 + 2]);
            sc = s;
        }
        // World translation = parent.t + rotate(parent.q, scale * local.t)
        rotate(qx, qy, qz, qw, tx * sc, ty * sc, tz * sc, wt, b * 3);
        wt[b * 3] = (f(wt[b * 3]) + ox) as f32;
        wt[b * 3 + 1] = (f(wt[b * 3 + 1]) + oy) as f32;
        wt[b * 3 + 2] = (f(wt[b * 3 + 2]) + oz) as f32;
        // World rotation = parent.q * local.q
        qmul(
            qx,
            qy,
            qz,
            qw,
            f(lq[0]),
            f(lq[1]),
            f(lq[2]),
            f(lq[3]),
            wq,
            o,
        );
        if add.active {
            let a = &add.q;
            if a[o + 3] != 1.0 {
                // Model-space additive: q' = P * add * P^-1 * q, with P the placement rotation.
                qmul(
                    px,
                    py,
                    pz,
                    pw,
                    f(a[o]),
                    f(a[o + 1]),
                    f(a[o + 2]),
                    f(a[o + 3]),
                    lq,
                    0,
                );
                let (bx, by, bz, bw) = (f(lq[0]), f(lq[1]), f(lq[2]), f(lq[3]));
                qmul(bx, by, bz, bw, -px, -py, -pz, pw, lq, 0);
                let (cx, cy, cz, cw) = (f(lq[0]), f(lq[1]), f(lq[2]), f(lq[3]));
                qmul(
                    cx,
                    cy,
                    cz,
                    cw,
                    f(wq[o]),
                    f(wq[o + 1]),
                    f(wq[o + 2]),
                    f(wq[o + 3]),
                    wq,
                    o,
                );
            }
        }
    }

    // Skinning matrices: K = [s * R(wq) * G | wt] * inverseBind (column-major). The head and the face under it are
    // scaled by `place.head` about the head joint. G widens a bone across its axis a by its share of the build:
    // G = I + (f - 1)(I - a a^T), in the bone's rest space (about its joint).
    let hs = place.head.unwrap_or(1.0);
    let build = place.build.unwrap_or(1.0);
    if build != 1.0 && !girths.contains_key(&body.name) {
        girths.insert(body.name.clone(), girth(set, body));
    }
    let gt = if build != 1.0 {
        girths.get(&body.name)
    } else {
        None
    };
    let hj = set.head * 3;
    let (hx, hy, hz) = (f(wt[hj]), f(wt[hj + 1]), f(wt[hj + 2]));
    for b in 0..nb {
        let o = b * 4;
        let big = hs != 1.0 && set.in_head[b] == 1;
        // (Its own face's eyes larger or smaller, about their centres.)
        let eye_scale = match eyes {
            Some(e) if b as i64 == eye_l || b as i64 == eye_r => 1.0 + f(e[3]),
            _ => 1.0,
        };
        let sb = (if big { s * hs } else { s }) * eye_scale;
        let (x, y, z, w) = (f(wq[o]), f(wq[o + 1]), f(wq[o + 2]), f(wq[o + 3]));
        let mut r00 = (1.0 - 2.0 * (y * y + z * z)) * sb;
        let mut r01 = 2.0 * (x * y - z * w) * sb;
        let mut r02 = 2.0 * (x * z + y * w) * sb;
        let mut r10 = 2.0 * (x * y + z * w) * sb;
        let mut r11 = (1.0 - 2.0 * (x * x + z * z)) * sb;
        let mut r12 = 2.0 * (y * z - x * w) * sb;
        let mut r20 = 2.0 * (x * z - y * w) * sb;
        let mut r21 = 2.0 * (y * z + x * w) * sb;
        let mut r22 = (1.0 - 2.0 * (x * x + y * y)) * sb;
        if let Some(gt) = gt
            && gt[o + 3] > 0.0
        {
            // R * G = f R - (f - 1)(R a) a^T
            let fk = 1.0 + (build - 1.0) * f(gt[o + 3]);
            let (ax, ay, az) = (f(gt[o]), f(gt[o + 1]), f(gt[o + 2]));
            let k = fk - 1.0;
            let p0 = (r00 * ax + r01 * ay + r02 * az) * k;
            let p1 = (r10 * ax + r11 * ay + r12 * az) * k;
            let p2 = (r20 * ax + r21 * ay + r22 * az) * k;
            r00 = fk * r00 - p0 * ax;
            r01 = fk * r01 - p0 * ay;
            r02 = fk * r02 - p0 * az;
            r10 = fk * r10 - p1 * ax;
            r11 = fk * r11 - p1 * ay;
            r12 = fk * r12 - p1 * az;
            r20 = fk * r20 - p2 * ax;
            r21 = fk * r21 - p2 * ay;
            r22 = fk * r22 - p2 * az;
        }
        let t0 = if big {
            hx + (f(wt[b * 3]) - hx) * hs
        } else {
            f(wt[b * 3])
        };
        let t1 = if big {
            hy + (f(wt[b * 3 + 1]) - hy) * hs
        } else {
            f(wt[b * 3 + 1])
        };
        let t2 = if big {
            hz + (f(wt[b * 3 + 2]) - hz) * hs
        } else {
            f(wt[b * 3 + 2])
        };
        let m = b * 16;
        if rows {
            // Its first three rows, a texel each (the fourth is the inverse bind's: 0 0 0 1).
            let d = offset + b * BONE_FLOATS;
            for c in 0..4 {
                let (i0, i1, i2, i3) = (
                    f(ibm[m + c * 4]),
                    f(ibm[m + c * 4 + 1]),
                    f(ibm[m + c * 4 + 2]),
                    f(ibm[m + c * 4 + 3]),
                );
                out[d + c] = (r00 * i0 + r01 * i1 + r02 * i2 + t0 * i3) as f32;
                out[d + 4 + c] = (r10 * i0 + r11 * i1 + r12 * i2 + t1 * i3) as f32;
                out[d + 8 + c] = (r20 * i0 + r21 * i1 + r22 * i2 + t2 * i3) as f32;
            }
            continue;
        }
        let d = offset + m;
        for c in 0..4 {
            let (i0, i1, i2, i3) = (
                f(ibm[m + c * 4]),
                f(ibm[m + c * 4 + 1]),
                f(ibm[m + c * 4 + 2]),
                f(ibm[m + c * 4 + 3]),
            );
            out[d + c * 4] = (r00 * i0 + r01 * i1 + r02 * i2 + t0 * i3) as f32;
            out[d + c * 4 + 1] = (r10 * i0 + r11 * i1 + r12 * i2 + t1 * i3) as f32;
            out[d + c * 4 + 2] = (r20 * i0 + r21 * i1 + r22 * i2 + t2 * i3) as f32;
            out[d + c * 4 + 3] = i3 as f32;
        }
    }
    let h = set.head * 3;
    head[0] = wt[h];
    head[1] = wt[h + 1];
    head[2] = wt[h + 2];
}

/// Bone `b`'s skinning matrix in a pose texture row from `row` (`skin`'s `rows`: three rows a bone), as a
/// column-major 4x4 in `out`.
pub fn bone_matrix(data: &[f32], row: usize, b: usize, out: &mut [f32; 16]) {
    let d = row + b * BONE_FLOATS;
    for r in 0..3 {
        for c in 0..4 {
            out[c * 4 + r] = data[d + r * 4 + c];
        }
    }
    out[3] = 0.0;
    out[7] = 0.0;
    out[11] = 0.0;
    out[15] = 1.0;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::characters::data::golden::{misc, set_with_child};

    fn floats(v: &serde_json::Value) -> Vec<f64> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect()
    }

    fn close(what: &str, got: &[f32], want: &[f64], step: usize) {
        for (i, w) in want.iter().enumerate() {
            let g = f64::from(got[i * step]);
            assert!(
                (g - w).abs() <= 2e-6 * (1.0 + w.abs()),
                "{what}[{}]: {g} against {w}",
                i * step
            );
        }
    }

    /// `sampleClip`, `skin` (both layouts), `addRotation`, `addLocal` and `blendInto` against the TS's values on
    /// three bodies and three clips (tests/golden/make_misc.ts).
    #[test]
    fn pose_equals_the_ts() {
        let set = set_with_child();
        let gold = misc();
        let nb = set.bones.len();
        let mut checked = 0;
        for name in ["male", "male.child", "female"] {
            for (clip_name, time) in [("walk", 0.37), ("sit", 0.9), ("jogAlong", 0.21)] {
                let g = &gold["pose"][format!("{name}/{clip_name}")];
                let body = set.bodies.get(name).unwrap();
                let clip = set.clips.get(clip_name).unwrap();
                let mut q = vec![0f32; nb * 4];
                let mut p = [0f32; 3];
                sample_clip(&set, clip, time, &mut q, &mut p);
                let at = |what: &str| floats(&g[what]);
                close("q", &q, &at("q"), 1);
                close("p", &p, &at("p"), 1);
                let mut add = make_additive(nb);
                add_rotation(&mut add, set.bone["spine_02"], 0.0, 1.0, 0.0, 0.3);
                add_local(&mut add, set.bone["eye_l"], 1.0, 0.0, 0.0, 0.1);
                add_rotation(&mut add, set.bone["upperarm_l"], 0.0, 0.0, 1.0, -0.2);
                let mut scratch = PoseScratch::new(nb);
                let yaw: f64 = 0.7;
                let eyes = [0.004f32, 0.002, -0.001, 0.08];
                let place = Placement {
                    x: 3.5,
                    y: 0.2,
                    z: -1.25,
                    qx: 0.0,
                    qy: (yaw / 2.0).sin(),
                    qz: 0.0,
                    qw: (yaw / 2.0).cos(),
                    scale: 1.07,
                    head: if name.contains("child") {
                        Some(1.2)
                    } else {
                        None
                    },
                    build: Some(1.1),
                    eyes: Some(&eyes),
                };
                let mut out = vec![0f32; nb * 16];
                let mut head = [0f32; 3];
                skin(
                    &set,
                    body,
                    &q,
                    &p,
                    &add,
                    &place,
                    &mut scratch,
                    &mut out,
                    0,
                    &mut head,
                    false,
                );
                close("skin", &out, &at("skin"), 1);
                close("head", &head, &at("head"), 1);
                let mut rows = vec![0f32; nb * 12];
                skin(
                    &set,
                    body,
                    &q,
                    &p,
                    &add,
                    &place,
                    &mut scratch,
                    &mut rows,
                    0,
                    &mut head,
                    true,
                );
                close("rows", &rows, &at("rows"), 1);
                let mut q2 = vec![0f32; nb * 4];
                let mut p2 = [0f32; 3];
                sample_clip(&set, set.clips.get("idle").unwrap(), 0.5, &mut q2, &mut p2);
                let mut qa = q.clone();
                let mut pa = p;
                blend_into(&mut qa, &mut pa, &q2, &p2, 0.37, None);
                close("blended", &qa, &at("blended"), 1);
                close("blendedP", &pa, &at("blendedP"), 1);
                checked += 1;
            }
        }
        assert_eq!(checked, 9);
    }

    #[test]
    fn bone_matrix_reads_a_row_back() {
        let mut data = vec![0f32; BONE_FLOATS * 2];
        for k in 0..12 {
            data[BONE_FLOATS + k] = k as f32;
        }
        let mut m = [0f32; 16];
        bone_matrix(&data, 0, 1, &mut m);
        assert_eq!(m[0], 0.0);
        assert_eq!(m[4], 1.0);
        assert_eq!(m[1], 4.0);
        assert_eq!(m[15], 1.0);
    }
}
