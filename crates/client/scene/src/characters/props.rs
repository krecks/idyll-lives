//! Where the things residents hold go (`residents` `write_held`, `write_carried`, `write_tool`, `write_hand`): the
//! palms as just posed, and a prop's matrix in its row of the prop's instances (`ResidentProp.matrices`). The scratch
//! (`A`, `V`, `F`) is `f32`: every read is widened, every store rounded.

use super::actions::{DEFAULT_GRIP, HandProp, PropGrip};
use super::clips::shot::{BALL_R, ball_at};
use super::pose::PoseScratch;
use super::rig::SimRig;

fn f(v: f32) -> f64 {
    f64::from(v)
}

/// The palm centre of hand bone `b` (`side` 1 right, -1 left) as last posed, into `out`.
pub fn palm_at(scratch: &PoseScratch, rig: &SimRig, b: usize, side: f64, out: &mut [f32]) {
    let t = &scratch.world_t;
    let q = &scratch.world_q;
    let g = rig.body.grip.unwrap_or(DEFAULT_GRIP);
    let s = rig.scale;
    // (The grip is the left palm's offset from the wrist in the hand's rest frame; the right mirrors x.)
    let gx = -g[0] * side * s;
    let gy = g[1] * s;
    let gz = g[2] * s;
    let (qx, qy, qz, qw) = (
        f(q[b * 4]),
        f(q[b * 4 + 1]),
        f(q[b * 4 + 2]),
        f(q[b * 4 + 3]),
    );
    // Rotated by the hand: v + 2 w (q x v) + 2 q x (q x v).
    let cx = qy * gz - qz * gy;
    let cy = qz * gx - qx * gz;
    let cz = qx * gy - qy * gx;
    out[0] = (f(t[b * 3]) + gx + 2.0 * (qw * cx + qy * cz - qz * cy)) as f32;
    out[1] = (f(t[b * 3 + 1]) + gy + 2.0 * (qw * cy + qz * cx - qx * cz)) as f32;
    out[2] = (f(t[b * 3 + 2]) + gz + 2.0 * (qw * cz + qx * cy - qy * cx)) as f32;
}

/// Writes a prop placed by the frame `fr` (its x, y and z axes, then its origin; scaled by `scale`) into row `i` of `m`.
pub fn place_frame(m: &mut [f32], i: usize, fr: &[f32], scale: f64) {
    let o = i * 16;
    for r in 0..3 {
        m[o + r * 4] = (f(fr[r * 3]) * scale) as f32;
        m[o + r * 4 + 1] = (f(fr[r * 3 + 1]) * scale) as f32;
        m[o + r * 4 + 2] = (f(fr[r * 3 + 2]) * scale) as f32;
        m[o + r * 4 + 3] = 0.0;
    }
    m[o + 12] = fr[9];
    m[o + 13] = fr[10];
    m[o + 14] = fr[11];
    m[o + 15] = 1.0;
}

/// Writes a level prop (turned to `yaw`) at a point into row `i` of `m`.
pub fn place_prop(m: &mut [f32], i: usize, x: f64, y: f64, z: f64, yaw: f64, scale: f64) {
    let c = yaw.cos() * scale;
    let s = yaw.sin() * scale;
    let o = i * 16;
    m[o..o + 16].fill(0.0);
    m[o] = c as f32;
    m[o + 2] = (-s) as f32;
    m[o + 5] = scale as f32;
    m[o + 8] = s as f32;
    m[o + 10] = c as f32;
    m[o + 12] = x as f32;
    m[o + 13] = y as f32;
    m[o + 14] = z as f32;
    m[o + 15] = 1.0;
}

/// For the basketball (`ball`): the round's clip and how far into it (s), the rim's middle and the shooter's feet (x, z).
pub struct BallRound<'a> {
    pub clip: &'a str,
    pub t: f64,
    pub rim: &'a [f32],
    pub feet: &'a [f32],
}

/// The hands as just posed, for `place_hand`: each palm's centre and its hand's world rotation, the head, the facing and the floor.
pub struct Hands<'a> {
    /// Palm centres (x, y, z): the right's, then the left's.
    pub palms: &'a [f32],
    /// The hands' world rotations (quaternions x, y, z, w): the right's, then the left's.
    pub quats: &'a [f32],
    /// The head joint (x, y, z).
    pub head: &'a [f32],
    pub yaw: f64,
    pub floor_y: f64,
    /// The body's scale (m per m of the reference), and the props' (the hands' size: `min(1, scale)`).
    pub scale: f64,
    pub size: f64,
    pub ball: Option<BallRound<'a>>,
    /// For `aim`: the point the prop reaches to from the palm (a baby's mouth), or none.
    pub aim: Option<&'a [f32]>,
    /// The head joint's world rotation (quaternion x, y, z, w; at rest +x their right, +y up, +z ahead): for `span`.
    pub head_q: Option<&'a [f32]>,
}

const D: f64 = std::f64::consts::PI / 180.0;

/// `(x, y, z)` turned by the quaternion at `qo` of `q`, into `out` at `o`.
fn turn(q: &[f32], qo: usize, x: f64, y: f64, z: f64, out: &mut [f32], o: usize) {
    let (qx, qy, qz, qw) = (f(q[qo]), f(q[qo + 1]), f(q[qo + 2]), f(q[qo + 3]));
    let cx = qy * z - qz * y;
    let cy = qz * x - qx * z;
    let cz = qx * y - qy * x;
    out[o] = (x + 2.0 * (qw * cx + qy * cz - qz * cy)) as f32;
    out[o + 1] = (y + 2.0 * (qw * cy + qz * cx - qx * cz)) as f32;
    out[o + 2] = (z + 2.0 * (qw * cz + qx * cy - qy * cx)) as f32;
}

/// The axes (x, y, z columns, into `a`) of turns `t` degrees about x, then y, then z (`Rz Ry Rx`), mirrored for the left hand.
fn euler_axes(t: Option<[f64; 3]>, left: bool, a: &mut [f32; 9]) {
    let t = t.unwrap_or([0.0; 3]);
    let x = t[0] * D;
    let y = t[1] * D * if left { -1.0 } else { 1.0 };
    let z = t[2] * D * if left { -1.0 } else { 1.0 };
    let (cx, sx, cy, sy, cz, sz) = (x.cos(), x.sin(), y.cos(), y.sin(), z.cos(), z.sin());
    a[0] = (cz * cy) as f32;
    a[1] = (sz * cy) as f32;
    a[2] = (-sy) as f32;
    a[3] = (cz * sy * sx - sz * cx) as f32;
    a[4] = (sz * sy * sx + cz * cx) as f32;
    a[5] = (cy * sx) as f32;
    a[6] = (cz * sy * cx + sz * sx) as f32;
    a[7] = (sz * sy * cx - cz * sx) as f32;
    a[8] = (cy * cx) as f32;
}

/// `unit_into(&mut $fr, ...)` with its arguments worked out first (they read `$fr`).
macro_rules! uni {
    ($fr:ident, $o:expr, $x:expr, $y:expr, $z:expr) => {{
        let (x_, y_, z_) = ($x, $y, $z);
        unit_into(&mut $fr, $o, x_, y_, z_)
    }};
}

fn unit_into(out: &mut [f32], o: usize, x: f64, y: f64, z: f64) {
    let n = (x * x + y * y + z * z).sqrt();
    let n = if n == 0.0 { 1.0 } else { n };
    out[o] = (x / n) as f32;
    out[o + 1] = (y / n) as f32;
    out[o + 2] = (z / n) as f32;
}

/// `fr`'s third axis from its first two (x cross y), so the frame turns and doesn't mirror.
fn third(fr: &mut [f32; 12]) {
    let g = |i: usize| f(fr[i]);
    let (a, b, c) = (
        g(1) * g(5) - g(2) * g(4),
        g(2) * g(3) - g(0) * g(5),
        g(0) * g(4) - g(1) * g(3),
    );
    fr[6] = a as f32;
    fr[7] = b as f32;
    fr[8] = c as f32;
}

fn smoothstep(t: f64) -> f64 {
    let u = t.max(0.0).min(1.0);
    u * u * (3.0 - 2.0 * u)
}

/// `fr`'s origin: `(x, y, z)` moved `a` along its own axes.
fn along(fr: &mut [f32; 12], x: f64, y: f64, z: f64, a: &[f32; 3]) {
    let g = |i: usize| f(fr[i]);
    let (o0, o1, o2) = (
        x + g(0) * f(a[0]) + g(3) * f(a[1]) + g(6) * f(a[2]),
        y + g(1) * f(a[0]) + g(4) * f(a[1]) + g(7) * f(a[2]),
        z + g(2) * f(a[0]) + g(5) * f(a[1]) + g(8) * f(a[2]),
    );
    fr[9] = o0 as f32;
    fr[10] = o1 as f32;
    fr[11] = o2 as f32;
}

/// Writes prop `p` (`HandProp`) held in the hands `h` as just posed into row `i` of `m`, by its grip, from the palm of
/// the hand that holds it (or both).
pub fn place_hand(m: &mut [f32], i: usize, p: &HandProp, h: &Hands) {
    let left = p.hand == Some('l');
    // This hand's palm and rotation, and the other palm.
    let b = if left { 3 } else { 0 };
    let o = if left { 0 } else { 3 };
    let qo = if left { 4 } else { 0 };
    let pm = |k: usize| f(h.palms[k]);
    let k = h.size;
    let at = p.at.unwrap_or([0.0; 3]);
    let mut v = [0f32; 3];
    v[0] = ((if left { -at[0] } else { at[0] }) * k) as f32;
    v[1] = (at[1] * k) as f32;
    v[2] = (at[2] * k) as f32;
    let fx = h.yaw.sin();
    let fz = h.yaw.cos();
    let mut a = [0f32; 9];
    let mut fr = [0f32; 12];
    match p.grip {
        PropGrip::Hand => {
            euler_axes(p.turn, left, &mut a);
            for c in 0..3 {
                turn(
                    h.quats,
                    qo,
                    f(a[c * 3]),
                    f(a[c * 3 + 1]),
                    f(a[c * 3 + 2]),
                    &mut fr,
                    c * 3,
                );
            }
            turn(h.quats, qo, f(v[0]), f(v[1]), f(v[2]), &mut fr, 9);
            fr[9] = (f(fr[9]) + pm(b)) as f32;
            fr[10] = (f(fr[10]) + pm(b + 1)) as f32;
            fr[11] = (f(fr[11]) + pm(b + 2)) as f32;
        }
        PropGrip::Level => {
            // Upright, turned the way they face; a cup tipped to the lips as the hand comes up to the mouth (`at` along
            // their right and ahead of the palm; its base `at[1]` up from there along it).
            let ang = if p.sip {
                55.0 * D
                    * smoothstep((pm(b + 1) - (f(h.head[1]) - 0.3 * h.scale)) / (0.2 * h.scale))
            } else {
                0.0
            };
            let (c, s) = (ang.cos(), ang.sin());
            fr[0] = fz as f32;
            fr[1] = 0.0;
            fr[2] = (-fx) as f32;
            fr[3] = (-fx * s) as f32;
            fr[4] = c as f32;
            fr[5] = (-fz * s) as f32;
            third(&mut fr);
            fr[9] = (pm(b) + fz * f(v[0]) + fx * f(v[2]) + f(fr[3]) * f(v[1])) as f32;
            fr[10] = (pm(b + 1) + f(fr[4]) * f(v[1])) as f32;
            fr[11] = (pm(b + 2) - fx * f(v[0]) + fz * f(v[2]) + f(fr[5]) * f(v[1])) as f32;
        }
        PropGrip::Face => {
            // Across the palms, left to right; its face to the eyes (a little ahead of the head joint).
            let mx = (pm(0) + pm(3)) / 2.0;
            let my = (pm(1) + pm(4)) / 2.0;
            let mz = (pm(2) + pm(5)) / 2.0;
            uni!(fr, 0, pm(0) - pm(3), pm(1) - pm(4), pm(2) - pm(5));
            let mut nx = f(h.head[0]) + fx * 0.07 * h.scale - mx;
            let mut ny = f(h.head[1]) - my;
            let mut nz = f(h.head[2]) + fz * 0.07 * h.scale - mz;
            let d = nx * f(fr[0]) + ny * f(fr[1]) + nz * f(fr[2]);
            nx -= d * f(fr[0]);
            ny -= d * f(fr[1]);
            nz -= d * f(fr[2]);
            uni!(fr, 3, nx, ny, nz);
            third(&mut fr);
            along(&mut fr, mx, my, mz, &v);
        }
        PropGrip::Line => {
            // Up the line from this palm to the other, its front the way they face, its x their right.
            uni!(
                fr,
                3,
                pm(o) - pm(b),
                pm(o + 1) - pm(b + 1),
                pm(o + 2) - pm(b + 2)
            );
            let d = fx * f(fr[3]) + fz * f(fr[5]);
            uni!(fr, 6, fx - d * f(fr[3]), -d * f(fr[4]), fz - d * f(fr[5]));
            let g = |i: usize| f(fr[i]);
            let (x0, x1, x2) = (
                g(4) * g(8) - g(5) * g(7),
                g(5) * g(6) - g(3) * g(8),
                g(3) * g(7) - g(4) * g(6),
            );
            fr[0] = x0 as f32;
            fr[1] = x1 as f32;
            fr[2] = x2 as f32;
            along(&mut fr, pm(b), pm(b + 1), pm(b + 2), &v);
        }
        PropGrip::Bite => {
            // From the palm to the mouth (a little ahead of and under the head joint), its face up, moved `at` along itself.
            let s = h.scale;
            uni!(
                fr,
                6,
                f(h.head[0]) + fx * 0.088 * s - pm(b),
                f(h.head[1]) - 0.026 * s - pm(b + 1),
                f(h.head[2]) + fz * 0.088 * s - pm(b + 2)
            );
            let d = fz * f(fr[6]) - fx * f(fr[8]);
            uni!(fr, 0, fz - d * f(fr[6]), -d * f(fr[7]), -fx - d * f(fr[8]));
            let g = |i: usize| f(fr[i]);
            let (x3, x4, x5) = (
                g(7) * g(2) - g(8) * g(1),
                g(8) * g(0) - g(6) * g(2),
                g(6) * g(1) - g(7) * g(0),
            );
            fr[3] = x3 as f32;
            fr[4] = x4 as f32;
            fr[5] = x5 as f32;
            along(&mut fr, pm(b), pm(b + 1), pm(b + 2), &v);
        }
        PropGrip::Cue => {
            // Out from the right palm through the left; upright in the left hand, its butt to the floor, with the right above it.
            uni!(fr, 0, 0.0, 0.0, 0.0);
            let mut ax = [0f32; 3];
            unit_into(&mut ax, 0, pm(3) - pm(0), pm(4) - pm(1), pm(5) - pm(2));
            let up = smoothstep((-f(ax[1]) - 0.2) / 0.5);
            uni!(
                fr,
                6,
                f(ax[0]) * (1.0 - up),
                f(ax[1]) * (1.0 - up) + up,
                f(ax[2]) * (1.0 - up)
            );
            // Its side: their right, square to it; y = z x x.
            let d = fz * f(fr[6]) - fx * f(fr[8]);
            uni!(fr, 0, fz - d * f(fr[6]), -d * f(fr[7]), -fx - d * f(fr[8]));
            let g = |i: usize| f(fr[i]);
            let (x3, x4, x5) = (
                g(7) * g(2) - g(8) * g(1),
                g(8) * g(0) - g(6) * g(2),
                g(6) * g(1) - g(7) * g(0),
            );
            fr[3] = x3 as f32;
            fr[4] = x4 as f32;
            fr[5] = x5 as f32;
            // The butt `at[2]` back from the right palm along it; or, upright, on the floor under the left hand.
            let reach = (pm(4) - h.floor_y) / 0.3f64.max(f(fr[7]));
            for c in 0..3 {
                fr[9 + c] = ((pm(c) - f(fr[6 + c]) * f(v[2])) * (1.0 - up)
                    + (pm(3 + c) - f(fr[6 + c]) * reach) * up) as f32;
            }
        }
        PropGrip::Aim => {
            // Its up (+y) from this palm to the point it reaches to (a bottle's teat to the baby's mouth), its front the
            // way they face; its foot `at` along its own axes from the palm. With no point, upright in the hand (`level`).
            let Some(t) = h.aim else {
                fr[0] = fz as f32;
                fr[1] = 0.0;
                fr[2] = (-fx) as f32;
                fr[3] = 0.0;
                fr[4] = 1.0;
                fr[5] = 0.0;
                third(&mut fr);
                along(&mut fr, pm(b), pm(b + 1), pm(b + 2), &v);
                place_frame(m, i, &fr, k);
                return;
            };
            uni!(
                fr,
                3,
                f(t[0]) - pm(b),
                f(t[1]) - pm(b + 1),
                f(t[2]) - pm(b + 2)
            );
            let d = fx * f(fr[3]) + fz * f(fr[5]);
            uni!(fr, 6, fx - d * f(fr[3]), -d * f(fr[4]), fz - d * f(fr[5]));
            let g = |i: usize| f(fr[i]);
            let (x0, x1, x2) = (
                g(4) * g(8) - g(5) * g(7),
                g(5) * g(6) - g(3) * g(8),
                g(3) * g(7) - g(4) * g(6),
            );
            fr[0] = x0 as f32;
            fr[1] = x1 as f32;
            fr[2] = x2 as f32;
            // Its tip (`reach` m up from its foot) at the point: the foot that far short of it, kept in the hand (8 cm
            // below the palm to 5 cm above it).
            let far = (f(t[0]) - pm(b))
                .hypot(f(t[1]) - pm(b + 1))
                .hypot(f(t[2]) - pm(b + 2));
            v[1] = (0.05f64.min((-0.08f64).max(far - p.reach.unwrap_or(0.0) * k))) as f32;
            along(&mut fr, pm(b), pm(b + 1), pm(b + 2), &v);
        }
        PropGrip::Span => {
            // From the mouth to the ear on the side of this hand (a receiver: its front, +depth, the earpiece, at the
            // ear; its cups, -y, to the cheek), the ear and the mouth by the head joint as it is turned (`head_q`); `at`
            // along its own axes.
            let Some(q) = h.head_q else { return };
            let s = h.scale;
            let side = if left { -1.0 } else { 1.0 };
            turn(q, 0, side * 0.09 * s, 0.045 * s, 0.0, &mut a, 0);
            turn(q, 0, side * 0.035 * s, 0.0, 0.11 * s, &mut a, 3);
            // a: the ear (0..2) and the mouth (3..5) from the head joint.
            uni!(
                fr,
                6,
                f(a[0]) - f(a[3]),
                f(a[1]) - f(a[4]),
                f(a[2]) - f(a[5])
            );
            // Its up (+y) away from the cheek: out from the head's middle, square to its length.
            turn(q, 0, side, 0.0, 0.0, &mut a, 6);
            let d = f(a[6]) * f(fr[6]) + f(a[7]) * f(fr[7]) + f(a[8]) * f(fr[8]);
            uni!(
                fr,
                3,
                f(a[6]) - d * f(fr[6]),
                f(a[7]) - d * f(fr[7]),
                f(a[8]) - d * f(fr[8])
            );
            let g = |i: usize| f(fr[i]);
            let (x0, x1, x2) = (
                g(4) * g(8) - g(5) * g(7),
                g(5) * g(6) - g(3) * g(8),
                g(3) * g(7) - g(4) * g(6),
            );
            fr[0] = x0 as f32;
            fr[1] = x1 as f32;
            fr[2] = x2 as f32;
            along(
                &mut fr,
                f(h.head[0]) + (f(a[0]) + f(a[3])) / 2.0,
                f(h.head[1]) + (f(a[1]) + f(a[4])) / 2.0,
                f(h.head[2]) + (f(a[2]) + f(a[5])) / 2.0,
                &v,
            );
        }
        PropGrip::Ball => {
            // Upright, its middle where the round has it; its origin is at its foot.
            let Some(bl) = &h.ball else { return };
            let mut out = [0f32; 9];
            if !ball_at(
                bl.clip, bl.t, h.palms, bl.rim, bl.feet, h.yaw, h.floor_y, h.scale, k, &mut out,
            ) {
                return;
            }
            fr[..9].fill(0.0);
            fr[0] = 1.0;
            fr[4] = 1.0;
            fr[8] = 1.0;
            fr[9] = out[0];
            fr[10] = (f(out[1]) - BALL_R * k) as f32;
            fr[11] = out[2];
        }
    }
    place_frame(m, i, &fr, k);
}

#[cfg(test)]
mod tests {
    use super::super::actions::{PROPS, PropGrip};
    use super::*;

    /// Every prop in hand but the ball (it goes with its round), held at the waist and up at the mouth, the wrists
    /// turned a little: its frame is a turn (unit axes square to each other, not mirrored); a cup stays by the palm,
    /// tipped to the lips only up at the mouth.
    #[test]
    fn a_held_props_frame_is_a_turn_and_a_cup_stays_by_the_palm() {
        let n = (0.01f64 + 0.04 + 0.01 + 0.9409).sqrt();
        let q = [0.1, 0.2, -0.1, 0.97].map(|x| (x / n) as f32);
        let quats = [q[0], q[1], q[2], q[3], q[0], -q[1], -q[2], q[3]];
        let (head, aim, head_q) = (
            [0.0f32, 1.6, 0.05],
            [0.1f32, 1.3, 0.5],
            [0.0f32, 0.0, 0.0, 1.0],
        );
        let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        for (key, p) in PROPS.iter().filter(|(_, p)| p.grip != PropGrip::Ball) {
            for up in [false, true] {
                let y = if up { 1.45 } else { 1.0 };
                let palms = [0.2f32, y, 0.25, -0.2, y, 0.25];
                let h = Hands {
                    palms: &palms,
                    quats: &quats,
                    head: &head,
                    yaw: 0.3,
                    floor_y: 0.0,
                    scale: 1.0,
                    size: 1.0,
                    ball: None,
                    aim: Some(&aim),
                    head_q: Some(&head_q),
                };
                let mut m = [0f32; 16];
                place_hand(&mut m, 0, p, &h);
                let axis = |r: usize| [0, 1, 2].map(|c| f64::from(m[r * 4 + c]));
                let (x, y_, z) = (axis(0), axis(1), axis(2));
                let cross = [
                    x[1] * y_[2] - x[2] * y_[1],
                    x[2] * y_[0] - x[0] * y_[2],
                    x[0] * y_[1] - x[1] * y_[0],
                ];
                for (got, want) in [
                    (dot(x, x), 1.0),
                    (dot(y_, y_), 1.0),
                    (dot(z, z), 1.0),
                    (dot(x, y_), 0.0),
                    (dot(y_, z), 0.0),
                    (dot(z, x), 0.0),
                    (dot(cross, z), 1.0),
                ] {
                    assert!((got - want).abs() < 1e-4, "{key} up {up}: {m:?}");
                }
                if p.sip {
                    let b = if p.hand == Some('l') { 3 } else { 0 };
                    let off: f64 = (0..3)
                        .map(|c| f64::from(m[12 + c] - palms[b + c]).powi(2))
                        .sum();
                    assert!(
                        off.sqrt() < 0.15,
                        "{key} up {up}: {} m from the palm",
                        off.sqrt()
                    );
                    assert_eq!(y_[1] < 0.9, up, "{key}: tipped {}", y_[1]);
                }
            }
        }
    }
}
