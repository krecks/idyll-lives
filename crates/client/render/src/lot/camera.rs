//! The page's camera and light: matrices, the look-at and perspective, and the lighting a page is drawn in.

use super::*;

/// a · b (column-major).
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, col) in m.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|x| x / l)
}

pub(super) fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(super) fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The game's left-handed view: x right, y up, z forward.
pub fn look_at(eye: [f32; 3], target: [f32; 3]) -> Mat4 {
    let f = unit([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let up = if f[1].abs() > 0.999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let r = unit(cross(up, f));
    let u = cross(f, r);
    [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [-dot(r, eye), -dot(u, eye), -dot(f, eye), 1.0],
    ]
}

/// Reversed-Z: 1 at `near`, 0 at `far`.
pub fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, -near / (far - near), 1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

pub(super) fn flat(m: &Mat4) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4])
}

/// The camera a frame is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Vertical field of view (radians), near and far (m).
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

/// What a frame is lit and shown with besides the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// The game's minute of the day.
    pub minute: f64,
    pub shading: Shading,
    pub diag: Diag,
    /// The haze's density and where it begins (m from the eye): the camera's (`client_scene::camera::CameraFrame`,
    /// the town view thins it and moves it out). None: the look's, from the eye.
    pub fog: Option<[f32; 2]>,
    /// Walls up, cut away or down.
    pub walls: WallMode,
    /// The dev pages' stage instead of the clock (`page_lighting`: the gallery's light).
    pub page: bool,
}

/// The dev pages' stage (as the gallery has it): a sun of 3.2 shining down `[-0.45, -1, 0.35]`,
/// the sky's fill 0.55 white from straight above and the lawn's green from below, the environment at 0.9, no haze,
/// exposure 1.1 and ACES only (no vignette, contrast or curves), a sun map with no fade at its edge.
pub fn page_lighting() -> Lighting {
    let rgb = |r, g, b| client_scene::environment::RGB { r, g, b };
    let n = (0.45f64 * 0.45 + 1.0 + 0.35 * 0.35).sqrt();
    Lighting {
        sun_direction: client_scene::environment::XYZ {
            x: -0.45 / n,
            y: -1.0 / n,
            z: 0.35 / n,
        },
        sun_intensity: 3.2,
        sun_color: rgb(1.0, 0.96, 0.88),
        sky_intensity: 0.55,
        sky_color: rgb(1.0, 1.0, 1.0),
        ground_color: rgb(0.32, 0.36, 0.25),
        env_intensity: 0.9,
        exposure: 1.1,
        night: 0.0,
        sun_up: 1.0,
        lamps: 0.0,
        ..Lighting::default()
    }
}

/// The pages' clear colour, `(0.62, 0.77, 0.9)` on screen: the linear colour the image processing at `exposure`
/// shows as that.
pub(super) fn page_clear(exposure: f64) -> [f64; 3] {
    const IN: [[f64; 3]; 3] = [
        [0.59719, 0.35458, 0.04823],
        [0.07600, 0.90834, 0.01566],
        [0.02840, 0.13383, 0.83777],
    ];
    const OUT: [[f64; 3]; 3] = [
        [1.60475, -0.53108, -0.07367],
        [-0.10208, 1.10813, -0.00605],
        [-0.00327, -0.07276, 1.07602],
    ];
    let mul = |m: &[[f64; 3]; 3], v: [f64; 3]| m.map(|r| r[0] * v[0] + r[1] * v[1] + r[2] * v[2]);
    let shown = |c: [f64; 3]| {
        let v = mul(&IN, c.map(|x| x * exposure));
        let fit = v.map(|v| {
            (v * (v + 0.0245786) - 0.000090537) / (v * (0.983729 * v + 0.4329510) + 0.238081)
        });
        mul(&OUT, fit).map(|x| x.clamp(0.0, 1.0).powf(1.0 / 2.2))
    };
    let want = [0.62, 0.77, 0.9];
    let mut c = want.map(|x: f64| x.powf(2.2));
    for _ in 0..40 {
        let got = shown(c);
        c = std::array::from_fn(|k| c[k] * (want[k] / got[k].max(1e-6)).powf(2.2));
    }
    c
}
