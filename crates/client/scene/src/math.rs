//! Matrix and quaternion helpers in the game's conventions, engine-neutral.
//!
//! Layout: 16 floats, translation at 12, 13, 14 (as PlayCanvas's `Mat4.data`). Row vectors: a point times the matrix,
//! so `multiply(a, b)` applies `a` first, then `b`. Game space is left-handed, y up.

use client_base::js;

/// A matrix: 16 floats (a slice of at least 16).
pub type Mat4 = [f64; 16];
/// A quaternion: x, y, z, w.
pub type Quat = [f64; 4];

pub fn identity(out: &mut [f64]) {
    out[..16].fill(0.0);
    out[0] = 1.0;
    out[5] = 1.0;
    out[10] = 1.0;
    out[15] = 1.0;
}

pub fn translation(x: f64, y: f64, z: f64, out: &mut [f64]) {
    identity(out);
    out[12] = x;
    out[13] = y;
    out[14] = z;
}

pub fn scaling(x: f64, y: f64, z: f64, out: &mut [f64]) {
    identity(out);
    out[0] = x;
    out[5] = y;
    out[10] = z;
}

/// A turn of `angle` about x.
pub fn rotation_x(angle: f64, out: &mut [f64]) {
    let (s, c) = (libm::sin(angle), libm::cos(angle));
    identity(out);
    out[5] = c;
    out[6] = s;
    out[9] = -s;
    out[10] = c;
}

/// A turn of `angle` about y: clockwise seen from above (game space).
pub fn rotation_y(angle: f64, out: &mut [f64]) {
    let (s, c) = (libm::sin(angle), libm::cos(angle));
    identity(out);
    out[0] = c;
    out[2] = -s;
    out[8] = s;
    out[10] = c;
}

/// A turn of `angle` about z.
pub fn rotation_z(angle: f64, out: &mut [f64]) {
    let (s, c) = (libm::sin(angle), libm::cos(angle));
    identity(out);
    out[0] = c;
    out[1] = s;
    out[4] = -s;
    out[5] = c;
}

/// The Hamilton product `a * b` (`b` turns first).
fn quat_mul(a: &Quat, b: &Quat) -> Quat {
    [
        a[3] * b[0] + a[0] * b[3] + a[1] * b[2] - a[2] * b[1],
        a[3] * b[1] - a[0] * b[2] + a[1] * b[3] + a[2] * b[0],
        a[3] * b[2] + a[0] * b[1] - a[1] * b[0] + a[2] * b[3],
        a[3] * b[3] - a[0] * b[0] - a[1] * b[1] - a[2] * b[2],
    ]
}

/// A yaw, pitch and roll as a quaternion (yaw about y, pitch about x, roll about z).
pub fn quat_yaw_pitch_roll(yaw: f64, pitch: f64, roll: f64) -> Quat {
    let half = |a: f64| (libm::sin(a * 0.5), libm::cos(a * 0.5));
    let ((sy, cy), (sp, cp), (sr, cr)) = (half(yaw), half(pitch), half(roll));
    quat_mul(
        &quat_mul(&[0.0, sy, 0.0, cy], &[sp, 0.0, 0.0, cp]),
        &[0.0, 0.0, sr, cr],
    )
}

/// Euler angles as a quaternion: `quat_yaw_pitch_roll(y, x, z)`.
pub fn quat_from_euler(x: f64, y: f64, z: f64) -> Quat {
    quat_yaw_pitch_roll(y, x, z)
}

/// A turn about an axis as a quaternion (the axis needn't be of unit length).
pub fn quat_axis_angle(ax: f64, ay: f64, az: f64, angle: f64) -> Quat {
    let mut len = libm::hypot(libm::hypot(ax, ay), az);
    if len == 0.0 || len.is_nan() {
        len = 1.0;
    }
    let s = libm::sin(angle * 0.5) / len;
    [ax * s, ay * s, az * s, libm::cos(angle * 0.5)]
}

/// A placement's matrix: scaled, then turned, then moved.
#[allow(clippy::too_many_arguments)]
pub fn compose(sx: f64, sy: f64, sz: f64, q: &Quat, tx: f64, ty: f64, tz: f64, out: &mut [f64]) {
    let [x, y, z, w] = *q;
    let (xx, yy, zz) = (x * x, y * y, z * z);
    let (xy, xz, yz) = (x * y, x * z, y * z);
    let (wx, wy, wz) = (w * x, w * y, w * z);
    // Row i is where axis i goes: the transpose of the column-vector rotation matrix.
    out[..16].copy_from_slice(&[
        (1.0 - 2.0 * (yy + zz)) * sx,
        2.0 * (xy + wz) * sx,
        2.0 * (xz - wy) * sx,
        0.0,
        2.0 * (xy - wz) * sy,
        (1.0 - 2.0 * (xx + zz)) * sy,
        2.0 * (yz + wx) * sy,
        0.0,
        2.0 * (xz + wy) * sz,
        2.0 * (yz - wx) * sz,
        (1.0 - 2.0 * (xx + yy)) * sz,
        0.0,
        tx,
        ty,
        tz,
        1.0,
    ]);
}

/// The product `a` times `b`: `a` applied first, then `b`. In Rust `out` cannot alias `a` or `b`
/// (the TS allowed it): copy the input first for an in-place product.
pub fn multiply(a: &[f64], b: &[f64], out: &mut [f64]) {
    let mut r = [0.0; 16];
    for i in 0..4 {
        for j in 0..4 {
            r[i * 4 + j] = (0..4).map(|k| a[i * 4 + k] * b[k * 4 + j]).sum();
        }
    }
    out[..16].copy_from_slice(&r);
}

/// The inverse of `m` (identity when it has none). In Rust `out` cannot be `m`: copy first.
pub fn invert(m: &[f64], out: &mut [f64]) {
    // Adjugate over the determinant, from the 2x2 minors of the top and bottom row pairs (Laplace expansion).
    let s0 = m[0] * m[5] - m[1] * m[4];
    let s1 = m[0] * m[6] - m[2] * m[4];
    let s2 = m[0] * m[7] - m[3] * m[4];
    let s3 = m[1] * m[6] - m[2] * m[5];
    let s4 = m[1] * m[7] - m[3] * m[5];
    let s5 = m[2] * m[7] - m[3] * m[6];
    let c5 = m[10] * m[15] - m[11] * m[14];
    let c4 = m[9] * m[15] - m[11] * m[13];
    let c3 = m[9] * m[14] - m[10] * m[13];
    let c2 = m[8] * m[15] - m[11] * m[12];
    let c1 = m[8] * m[14] - m[10] * m[12];
    let c0 = m[8] * m[13] - m[9] * m[12];
    let det = s0 * c5 - s1 * c4 + s2 * c3 + s3 * c2 - s4 * c1 + s5 * c0;
    if det == 0.0 {
        identity(out);
        return;
    }
    let d = 1.0 / det;
    out[..16].copy_from_slice(&[
        (m[5] * c5 - m[6] * c4 + m[7] * c3) * d,
        (-m[1] * c5 + m[2] * c4 - m[3] * c3) * d,
        (m[13] * s5 - m[14] * s4 + m[15] * s3) * d,
        (-m[9] * s5 + m[10] * s4 - m[11] * s3) * d,
        (-m[4] * c5 + m[6] * c2 - m[7] * c1) * d,
        (m[0] * c5 - m[2] * c2 + m[3] * c1) * d,
        (-m[12] * s5 + m[14] * s2 - m[15] * s1) * d,
        (m[8] * s5 - m[10] * s2 + m[11] * s1) * d,
        (m[4] * c4 - m[5] * c2 + m[7] * c0) * d,
        (-m[0] * c4 + m[1] * c2 - m[3] * c0) * d,
        (m[12] * s4 - m[13] * s2 + m[15] * s0) * d,
        (-m[8] * s4 + m[9] * s2 - m[11] * s0) * d,
        (-m[4] * c3 + m[5] * c1 - m[6] * c0) * d,
        (m[0] * c3 - m[1] * c1 + m[2] * c0) * d,
        (-m[12] * s3 + m[13] * s1 - m[14] * s0) * d,
        (m[8] * s3 - m[9] * s1 + m[10] * s0) * d,
    ]);
}

/// The point (x, y, z) through `m`, with the perspective divide.
pub fn transform_point(m: &[f64], x: f64, y: f64, z: f64) -> [f64; 3] {
    let col = |j: usize| x * m[j] + y * m[4 + j] + z * m[8 + j] + m[12 + j];
    let (px, py, pz, w) = (col(0), col(1), col(2), col(3));
    if w == 0.0 {
        [px, py, pz]
    } else {
        [px / w, py / w, pz / w]
    }
}

/// The direction (x, y, z) through `m`'s rotation and scale.
pub fn transform_normal(m: &[f64], x: f64, y: f64, z: f64) -> [f64; 3] {
    let col = |j: usize| x * m[j] + y * m[4 + j] + z * m[8 + j];
    [col(0), col(1), col(2)]
}

/// An sRGB colour channel (0..1) in linear light: a 2.2 power, the game's decoding.
pub fn to_linear(c: f64) -> f64 {
    libm::pow(c, 2.2)
}

/// A colour in linear light (`{ r, g, b }`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LinearColor {
    pub r: f64,
    pub g: f64,
    pub b: f64,
}

/// A hex colour (`#rrggbb`, sRGB) in linear light, each channel through `to_linear`.
pub fn linear_hex(hex: &str) -> LinearColor {
    let mut chars = hex.chars();
    chars.next();
    let v = js::to_int32(js::parse_int(chars.as_str(), 16));
    LinearColor {
        r: to_linear(f64::from((v >> 16) & 255) / 255.0),
        g: to_linear(f64::from((v >> 8) & 255) / 255.0),
        b: to_linear(f64::from(v & 255) / 255.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    fn fixture() -> Value {
        serde_json::from_str(include_str!("../tests/golden/recorded/math.json")).unwrap()
    }
    fn nums(v: &Value) -> Vec<f64> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect()
    }
    fn close(a: &[f64], b: &[f64], eps: f64) {
        assert_eq!(a.len(), b.len());
        for i in 0..a.len() {
            assert!((a[i] - b[i]).abs() < eps, "{} vs {} at {i}", a[i], b[i]);
        }
    }
    fn m16() -> [f64; 16] {
        [0.0; 16]
    }

    #[test]
    fn rotations_about_x_y_and_z() {
        let f = fixture();
        let rs = f["rotations"].as_array().unwrap();
        assert_eq!(rs.len(), 50);
        for r in rs {
            let a = r["a"].as_f64().unwrap();
            let mut o = m16();
            rotation_x(a, &mut o);
            close(&o, &nums(&r["x"]), 1e-5);
            rotation_y(a, &mut o);
            close(&o, &nums(&r["y"]), 1e-5);
            rotation_z(a, &mut o);
            close(&o, &nums(&r["z"]), 1e-5);
        }
    }

    #[test]
    fn translation_and_scaling() {
        let f = fixture();
        let t = &f["translation"];
        let at = nums(&t["at"]);
        let mut o = m16();
        translation(at[0], at[1], at[2], &mut o);
        close(&o, &nums(&t["translation"]), 1e-5);
        scaling(at[0], at[1], at[2], &mut o);
        close(&o, &nums(&t["scaling"]), 1e-5);
    }

    #[test]
    fn quaternions_yaw_pitch_roll_euler_angles_axis_and_angle() {
        let f = fixture();
        for q in f["quaternions"].as_array().unwrap() {
            let (yaw, pitch, roll) = (
                q["yaw"].as_f64().unwrap(),
                q["pitch"].as_f64().unwrap(),
                q["roll"].as_f64().unwrap(),
            );
            close(
                &quat_yaw_pitch_roll(yaw, pitch, roll),
                &nums(&q["yawPitchRoll"]),
                1e-5,
            );
            close(&quat_from_euler(pitch, yaw, roll), &nums(&q["euler"]), 1e-5);
            let ax = nums(&q["axis"]);
            close(
                &quat_axis_angle(ax[0], ax[1], ax[2], q["angle"].as_f64().unwrap()),
                &nums(&q["axisAngle"]),
                1e-5,
            );
        }
    }

    #[test]
    fn compose_scaled_turned_moved() {
        let f = fixture();
        for c in f["compose"].as_array().unwrap() {
            let (s, q, t) = (nums(&c["s"]), nums(&c["q"]), nums(&c["t"]));
            let mut o = m16();
            compose(
                s[0],
                s[1],
                s[2],
                &[q[0], q[1], q[2], q[3]],
                t[0],
                t[1],
                t[2],
                &mut o,
            );
            close(&o, &nums(&c["m"]), 1e-5);
        }
    }

    #[test]
    fn multiply_a_first_then_b() {
        let f = fixture();
        for c in f["multiply"].as_array().unwrap() {
            let (a, b, ab) = (nums(&c["a"]), nums(&c["b"]), nums(&c["ab"]));
            let mut o = m16();
            multiply(&a, &b, &mut o);
            close(&o, &ab, 1e-3);
            // (In place in the TS: a copy of the input here.)
            let mut in_place = a.clone();
            let copy = in_place.clone();
            multiply(&copy, &b, &mut in_place);
            close(&in_place, &ab, 1e-3);
        }
    }

    #[test]
    fn invert_cases() {
        let f = fixture();
        for c in f["invert"].as_array().unwrap() {
            let mut o = m16();
            invert(&nums(&c["a"]), &mut o);
            close(&o, &nums(&c["inverse"]), 1e-4);
        }
    }

    #[test]
    fn points_and_directions_through_a_matrix() {
        let f = fixture();
        for c in f["transform"].as_array().unwrap() {
            let (a, p) = (nums(&c["m"]), nums(&c["p"]));
            close(
                &transform_point(&a, p[0], p[1], p[2]),
                &nums(&c["point"]),
                1e-3,
            );
            close(
                &transform_normal(&a, p[0], p[1], p[2]),
                &nums(&c["normal"]),
                1e-3,
            );
        }
    }

    #[test]
    fn srgb_to_linear() {
        let f = fixture();
        for p in f["toLinear"].as_array().unwrap() {
            let p = nums(p);
            assert!((to_linear(p[0]) - p[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn the_spec_vectors() {
        let q = quat_yaw_pitch_roll(0.3, 0.2, 0.1);
        close(
            &q,
            &[0.106020511, 0.143572175, 0.034270799, 0.983347443],
            1e-9,
        );
        let mut c = m16();
        compose(2.0, 3.0, 0.5, &q, 1.0, -2.0, 4.0, &mut c);
        let mut inv = m16();
        invert(&c, &mut inv);
        close(
            &inv,
            &[
                0.478212543,
                -0.012319005,
                0.579258955,
                0.0,
                0.048921698,
                0.325056776,
                -0.397338662,
                0.0,
                -0.137547924,
                0.072783554,
                1.872586727,
                0.0,
                0.169822547,
                0.371298338,
                -8.864283187,
                1.0,
            ],
            1e-9,
        );
        close(
            &transform_point(&c, 1.0, 1.0, 1.0),
            &[2.946793870, 1.021863106, 4.573006977],
            1e-9,
        );
        let mut p = m16();
        identity(&mut p);
        p[11] = 1.0;
        p[15] = 0.0;
        close(
            &transform_point(&p, 2.0, 4.0, 2.0),
            &[1.0, 2.0, 1.0],
            0.0 + 1e-15,
        );
        close(&transform_point(&p, 2.0, 4.0, 0.0), &[2.0, 4.0, 0.0], 1e-15);
    }

    #[test]
    fn as_the_cars_use_it() {
        for [yaw, spin, r] in [
            [0.3, 1.1, 0.33],
            [-2.7, -0.4, 0.29],
            [std::f64::consts::PI, 2.5, 1.0],
            [5.9, -3.1, 0.31],
        ] {
            let (sy, cy, sp, cp) = (
                libm::sin(yaw),
                libm::cos(yaw),
                libm::sin(spin),
                libm::cos(spin),
            );
            let by_hand = [
                cy,
                0.0,
                -sy,
                0.0,
                sy * sp * r,
                cp * r,
                cy * sp * r,
                0.0,
                sy * cp * r,
                -sp * r,
                cy * cp * r,
                0.0,
                4.0,
                r,
                -7.0,
                1.0,
            ];
            let mut o = m16();
            compose(
                1.0,
                r,
                r,
                &quat_yaw_pitch_roll(yaw, spin, 0.0),
                4.0,
                r,
                -7.0,
                &mut o,
            );
            close(&o, &by_hand, 1e-6);
        }
    }
}
