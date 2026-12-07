//! Matrices and quaternions as Babylon gives them: a port of web/src/render/shared/math.ts (W0-050).
//! Holds code ported from Babylon.js 9.30 (Copyright 2023 The Babylon.js team, Apache License 2.0; its licence and
//! notice are in crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt).

//! (Ported from Babylon.js 9.30: the arithmetic of `Matrix`, `Quaternion` and `Vector3`; changed for Idyll Lives: free
//! functions on plain arrays. Babylon.js: Copyright 2023 The Babylon.js team, under the Apache License 2.0.)
//!
//! Matrix and quaternion helpers in the game's conventions, engine-neutral: the same numbers as the original calls give.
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

/// A turn of `angle` about x (`Matrix.RotationX`).
pub fn rotation_x(angle: f64, out: &mut [f64]) {
    let s = libm::sin(angle);
    let c = libm::cos(angle);
    identity(out);
    out[5] = c;
    out[6] = s;
    out[9] = -s;
    out[10] = c;
}

/// A turn of `angle` about y (`Matrix.RotationY`): clockwise seen from above (game space).
pub fn rotation_y(angle: f64, out: &mut [f64]) {
    let s = libm::sin(angle);
    let c = libm::cos(angle);
    identity(out);
    out[0] = c;
    out[2] = -s;
    out[8] = s;
    out[10] = c;
}

/// A turn of `angle` about z (`Matrix.RotationZ`).
pub fn rotation_z(angle: f64, out: &mut [f64]) {
    let s = libm::sin(angle);
    let c = libm::cos(angle);
    identity(out);
    out[0] = c;
    out[1] = s;
    out[4] = -s;
    out[5] = c;
}

/// A yaw, pitch and roll as a quaternion (`Quaternion.RotationYawPitchRollToRef`: yaw about y, pitch about x, roll about z).
pub fn quat_yaw_pitch_roll(yaw: f64, pitch: f64, roll: f64) -> Quat {
    let sr = libm::sin(roll * 0.5);
    let cr = libm::cos(roll * 0.5);
    let sp = libm::sin(pitch * 0.5);
    let cp = libm::cos(pitch * 0.5);
    let sy = libm::sin(yaw * 0.5);
    let cy = libm::cos(yaw * 0.5);
    [
        cy * sp * cr + sy * cp * sr,
        sy * cp * cr - cy * sp * sr,
        cy * cp * sr - sy * sp * cr,
        cy * cp * cr + sy * sp * sr,
    ]
}

/// Euler angles as a quaternion (`Quaternion.FromEulerAngles(x, y, z)`): `quat_yaw_pitch_roll(y, x, z)`.
pub fn quat_from_euler(x: f64, y: f64, z: f64) -> Quat {
    quat_yaw_pitch_roll(y, x, z)
}

/// A turn about an axis as a quaternion (`Quaternion.RotationAxis`; the axis needn't be of unit length).
pub fn quat_axis_angle(ax: f64, ay: f64, az: f64, angle: f64) -> Quat {
    let h = libm::hypot(libm::hypot(ax, ay), az);
    let len = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    let s = libm::sin(angle / 2.0);
    [
        (ax / len) * s,
        (ay / len) * s,
        (az / len) * s,
        libm::cos(angle / 2.0),
    ]
}

/// A placement's matrix (`Matrix.ComposeToRef(scale, rotation, translation)`): scaled, then turned, then moved.
#[allow(clippy::too_many_arguments)]
pub fn compose(sx: f64, sy: f64, sz: f64, q: &Quat, tx: f64, ty: f64, tz: f64, out: &mut [f64]) {
    let (x, y, z, w) = (q[0], q[1], q[2], q[3]);
    let x2 = x + x;
    let y2 = y + y;
    let z2 = z + z;
    let xx = x * x2;
    let xy = x * y2;
    let xz = x * z2;
    let yy = y * y2;
    let yz = y * z2;
    let zz = z * z2;
    let wx = w * x2;
    let wy = w * y2;
    let wz = w * z2;
    out[0] = (1.0 - (yy + zz)) * sx;
    out[1] = (xy + wz) * sx;
    out[2] = (xz - wy) * sx;
    out[3] = 0.0;
    out[4] = (xy - wz) * sy;
    out[5] = (1.0 - (xx + zz)) * sy;
    out[6] = (yz + wx) * sy;
    out[7] = 0.0;
    out[8] = (xz + wy) * sz;
    out[9] = (yz - wx) * sz;
    out[10] = (1.0 - (xx + yy)) * sz;
    out[11] = 0.0;
    out[12] = tx;
    out[13] = ty;
    out[14] = tz;
    out[15] = 1.0;
}

/// The product `a` times `b` (`Matrix.multiply`): `a` applied first, then `b`. In Rust `out` cannot alias `a` or `b`
/// (the TS allowed it): copy the input first for an in-place product.
pub fn multiply(a: &[f64], b: &[f64], out: &mut [f64]) {
    let mut r = [0.0f64; 16];
    for i in 0..4 {
        let a0 = a[i * 4];
        let a1 = a[i * 4 + 1];
        let a2 = a[i * 4 + 2];
        let a3 = a[i * 4 + 3];
        for j in 0..4 {
            r[i * 4 + j] = a0 * b[j] + a1 * b[4 + j] + a2 * b[8 + j] + a3 * b[12 + j];
        }
    }
    out[..16].copy_from_slice(&r);
}

/// The inverse of `m` (identity when it has none). In Rust `out` cannot be `m`: copy first.
pub fn invert(m: &[f64], out: &mut [f64]) {
    let (m00, m01, m02, m03) = (m[0], m[1], m[2], m[3]);
    let (m10, m11, m12, m13) = (m[4], m[5], m[6], m[7]);
    let (m20, m21, m22, m23) = (m[8], m[9], m[10], m[11]);
    let (m30, m31, m32, m33) = (m[12], m[13], m[14], m[15]);
    let b00 = m00 * m11 - m01 * m10;
    let b01 = m00 * m12 - m02 * m10;
    let b02 = m00 * m13 - m03 * m10;
    let b03 = m01 * m12 - m02 * m11;
    let b04 = m01 * m13 - m03 * m11;
    let b05 = m02 * m13 - m03 * m12;
    let b06 = m20 * m31 - m21 * m30;
    let b07 = m20 * m32 - m22 * m30;
    let b08 = m20 * m33 - m23 * m30;
    let b09 = m21 * m32 - m22 * m31;
    let b10 = m21 * m33 - m23 * m31;
    let b11 = m22 * m33 - m23 * m32;
    let det = b00 * b11 - b01 * b10 + b02 * b09 + b03 * b08 - b04 * b07 + b05 * b06;
    if det == 0.0 {
        identity(out);
        return;
    }
    let d = 1.0 / det;
    out[0] = (m11 * b11 - m12 * b10 + m13 * b09) * d;
    out[1] = (m02 * b10 - m01 * b11 - m03 * b09) * d;
    out[2] = (m31 * b05 - m32 * b04 + m33 * b03) * d;
    out[3] = (m22 * b04 - m21 * b05 - m23 * b03) * d;
    out[4] = (m12 * b08 - m10 * b11 - m13 * b07) * d;
    out[5] = (m00 * b11 - m02 * b08 + m03 * b07) * d;
    out[6] = (m32 * b02 - m30 * b05 - m33 * b01) * d;
    out[7] = (m20 * b05 - m22 * b02 + m23 * b01) * d;
    out[8] = (m10 * b10 - m11 * b08 + m13 * b06) * d;
    out[9] = (m01 * b08 - m00 * b10 - m03 * b06) * d;
    out[10] = (m30 * b04 - m31 * b02 + m33 * b00) * d;
    out[11] = (m21 * b02 - m20 * b04 - m23 * b00) * d;
    out[12] = (m11 * b07 - m10 * b09 - m12 * b06) * d;
    out[13] = (m00 * b09 - m01 * b07 + m02 * b06) * d;
    out[14] = (m31 * b01 - m30 * b03 - m32 * b00) * d;
    out[15] = (m20 * b03 - m21 * b01 + m22 * b00) * d;
}

/// The point (x, y, z) through `m`, with the perspective divide (`Vector3.TransformCoordinatesFromFloatsToRef`).
pub fn transform_point(m: &[f64], x: f64, y: f64, z: f64) -> [f64; 3] {
    let w = x * m[3] + y * m[7] + z * m[11] + m[15];
    let k = if w != 0.0 { 1.0 / w } else { 1.0 };
    [
        (x * m[0] + y * m[4] + z * m[8] + m[12]) * k,
        (x * m[1] + y * m[5] + z * m[9] + m[13]) * k,
        (x * m[2] + y * m[6] + z * m[10] + m[14]) * k,
    ]
}

/// The direction (x, y, z) through `m`'s rotation and scale (`Vector3.TransformNormalFromFloatsToRef`).
pub fn transform_normal(m: &[f64], x: f64, y: f64, z: f64) -> [f64; 3] {
    [
        x * m[0] + y * m[4] + z * m[8],
        x * m[1] + y * m[5] + z * m[9],
        x * m[2] + y * m[6] + z * m[10],
    ]
}

/// An sRGB colour channel (0..1) in linear light: a 2.2 power, the game's decoding (`Color3.toLinearSpace`).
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
        serde_json::from_str(include_str!(
            "../tests/golden/babylon/math.json"
        ))
        .unwrap()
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
