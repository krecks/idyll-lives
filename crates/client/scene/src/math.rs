//! Matrices and quaternions in the game's conventions: a port of web/src/render/shared/math.ts (W0-050).
//!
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
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

pub fn translation(x: f64, y: f64, z: f64, out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

pub fn scaling(x: f64, y: f64, z: f64, out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// A turn of `angle` about x.
pub fn rotation_x(angle: f64, out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// A turn of `angle` about y: clockwise seen from above (game space).
pub fn rotation_y(angle: f64, out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// A turn of `angle` about z.
pub fn rotation_z(angle: f64, out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// A yaw, pitch and roll as a quaternion (yaw about y, pitch about x, roll about z).
pub fn quat_yaw_pitch_roll(yaw: f64, pitch: f64, roll: f64) -> Quat {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// Euler angles as a quaternion: `quat_yaw_pitch_roll(y, x, z)`.
pub fn quat_from_euler(x: f64, y: f64, z: f64) -> Quat {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// A turn about an axis as a quaternion (the axis needn't be of unit length).
pub fn quat_axis_angle(ax: f64, ay: f64, az: f64, angle: f64) -> Quat {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// A placement's matrix: scaled, then turned, then moved.
#[allow(clippy::too_many_arguments)]
pub fn compose(sx: f64, sy: f64, sz: f64, q: &Quat, tx: f64, ty: f64, tz: f64, out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// The product `a` times `b`: `a` applied first, then `b`. In Rust `out` cannot alias `a` or `b`
/// (the TS allowed it): copy the input first for an in-place product.
pub fn multiply(a: &[f64], b: &[f64], out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// The inverse of `m` (identity when it has none). In Rust `out` cannot be `m`: copy first.
pub fn invert(m: &[f64], out: &mut [f64]) {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// The point (x, y, z) through `m`, with the perspective divide.
pub fn transform_point(m: &[f64], x: f64, y: f64, z: f64) -> [f64; 3] {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// The direction (x, y, z) through `m`'s rotation and scale.
pub fn transform_normal(m: &[f64], x: f64, y: f64, z: f64) -> [f64; 3] {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
}

/// An sRGB colour channel (0..1) in linear light: a 2.2 power, the game's decoding.
pub fn to_linear(c: f64) -> f64 {
    todo!("X-03 clean-room: see clean-room/spec/math.md")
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
        serde_json::from_str(include_str!("../tests/golden/babylon/math.json")).unwrap()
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
