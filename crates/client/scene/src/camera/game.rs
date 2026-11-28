//! The game camera: a port of web/src/render/pc/camera.ts (`GameCamera`) without the engine. An orbit pose in game
//! space (`orbit.rs`'s conventions: the eye at `target + radius * (cos α sin β, cos β, sin α sin β)`, y up), its
//! planes, the rays through the canvas and points projected back onto it.
//!
//! Game space is used as it is (left-handed, y up; RUST-PLAN.md 2): no mirror, no z turned round. The view is the
//! left-handed look-at with up y (`client_render::lot::look_at`), the depth reversed-Z 0..1 (1 at the near plane).
//! Heights are the engine's (game heights less the datum, `space.ts`): what is drawn adds the datum back (`drawn`).

use crate::overview_camera::view_shift;
use client_base::lens::Lens;

/// A point or a way (m, game space).
pub type V3 = [f64; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    if l > 0.0 { a.map(|x| x / l) } else { a }
}

#[derive(Clone, Debug)]
pub struct GameCamera {
    lens: Lens,
    /// The near plane (m) the next pose is given instead of the lens's own (`set_planes`); 0: the lens's.
    near_held: f64,
    near: f64,
    far: f64,
    eye: V3,
    aim: V3,
    /// The view's right, up and forward (unit, game space).
    right: V3,
    up: V3,
    forward: V3,
    /// The datum (m, game space): added to the heights of what is drawn (`drawn`).
    pub datum: f64,
}

impl GameCamera {
    pub fn new(lens: Lens) -> GameCamera {
        let mut c = GameCamera {
            lens,
            near_held: 0.0,
            near: lens.near,
            far: lens.far,
            eye: [0.0, 0.0, -1.0],
            aim: [0.0; 3],
            right: [1.0, 0.0, 0.0],
            up: [0.0, 1.0, 0.0],
            forward: [0.0, 0.0, 1.0],
            datum: 0.0,
        };
        c.set_lens(lens);
        c
    }

    pub fn set_lens(&mut self, lens: Lens) {
        self.lens = lens;
        self.near = lens.near;
        self.far = lens.far;
    }

    pub fn lens(&self) -> &Lens {
        &self.lens
    }

    /// The planes for the poses from now on, instead of the lens's own: `near` (m; 0: the lens's, by its share of the
    /// camera's distance) and `far`. The town view's (`town_camera.rs`): the further out, the further both.
    pub fn set_planes(&mut self, near: f64, far: f64) {
        self.near_held = near;
        self.far = far;
    }

    /// Places the camera at the orbit pose: looking at (`tx`, `ty`, `tz`) from `alpha`, `beta`, `radius`, the picture
    /// moved by (`ox`, `oy`) view units (the camera and its target both slid along the view's right and up).
    pub fn set_pose(
        &mut self,
        alpha: f64,
        beta: f64,
        radius: f64,
        mut tx: f64,
        mut ty: f64,
        mut tz: f64,
        ox: f64,
        oy: f64,
    ) {
        let (sa, ca) = (libm::sin(alpha), libm::cos(alpha));
        let (sb, cb) = (libm::sin(beta), libm::cos(beta));
        let mut e = [
            tx + radius * ca * sb,
            ty + radius * cb,
            tz + radius * sa * sb,
        ];
        if ox != 0.0 || oy != 0.0 {
            let d = view_shift(alpha, beta, ox, oy, &mut [0.0; 3]);
            e = [e[0] + d[0], e[1] + d[1], e[2] + d[2]];
            tx += d[0];
            ty += d[1];
            tz += d[2];
        }
        self.eye = e;
        self.aim = [tx, ty, tz];
        let f = unit(sub(self.aim, e));
        // (Straight down or up: the up way is z, as `lot.rs`'s look-at has it.)
        let up = if f[1].abs() > 0.999 {
            [0.0, 0.0, 1.0]
        } else {
            [0.0, 1.0, 0.0]
        };
        let r = unit(cross(up, f));
        self.forward = f;
        self.right = r;
        self.up = cross(f, r);
        let Lens {
            near, near_share, ..
        } = self.lens;
        if near_share != 0.0 || self.near_held != 0.0 {
            self.near = if self.near_held != 0.0 {
                self.near_held
            } else {
                near.max(radius * near_share)
            };
        }
    }

    /// The eye (engine heights).
    pub fn eye(&self) -> V3 {
        self.eye
    }

    /// What it looks at (engine heights).
    pub fn target(&self) -> V3 {
        self.aim
    }

    /// The eye and what it looks at as drawn: game heights (the datum added back).
    pub fn drawn(&self) -> (V3, V3) {
        let up = |p: V3| [p[0], p[1] + self.datum, p[2]];
        (up(self.eye), up(self.aim))
    }

    /// The way the camera looks (unit length).
    pub fn forward(&self) -> V3 {
        self.forward
    }

    pub fn near(&self) -> f64 {
        self.near
    }

    pub fn far(&self) -> f64 {
        self.far
    }

    /// The ray through canvas point (`sx`, `sy`) of a canvas `width` × `height` CSS pixels: from where it crosses the
    /// near plane, and its way (unit length).
    pub fn ray(&self, sx: f64, sy: f64, width: f64, height: f64) -> (V3, V3) {
        let t = (self.lens.fov / 2.0).tan();
        let vx = ((2.0 * sx) / width - 1.0) * t * (width / height);
        let vy = (1.0 - (2.0 * sy) / height) * t;
        let (r, u, f) = (self.right, self.up, self.forward);
        let w: V3 = std::array::from_fn(|i| r[i] * vx + u[i] * vy + f[i]);
        let o = std::array::from_fn(|i| self.eye[i] + w[i] * self.near);
        (o, unit(w))
    }

    /// The view-projection as it stands now (column-major, game space, reversed-Z), for a canvas of `aspect`.
    pub fn view_projection(&self, aspect: f64) -> [f64; 16] {
        let f = 1.0 / (self.lens.fov / 2.0).tan();
        let (n, fa) = (self.near, self.far);
        let (zz, zw) = (-n / (fa - n), n * fa / (fa - n));
        let (r, u, w, e) = (self.right, self.up, self.forward, self.eye);
        let t = [-dot(r, e), -dot(u, e), -dot(w, e)];
        let mut m = [0.0; 16];
        for c in 0..4 {
            // (Column c of the view: its rows are right, up, forward.)
            let (vr, vu, vf) = if c < 3 {
                (r[c], u[c], w[c])
            } else {
                (t[0], t[1], t[2])
            };
            m[c * 4] = vr * f / aspect;
            m[c * 4 + 1] = vu * f;
            m[c * 4 + 2] = vf * zz + if c == 3 { zw } else { 0.0 };
            m[c * 4 + 3] = vf;
        }
        m
    }

    /// Where the point (x, y, z) shows on a canvas `width` × `height` CSS pixels by the view-projection `vp`
    /// (`view_projection`): `[x, y, depth]`, the depth in metres along the view; None when it is behind the camera
    /// or off the canvas.
    pub fn project_with(
        vp: &[f64; 16],
        x: f64,
        y: f64,
        z: f64,
        width: f64,
        height: f64,
    ) -> Option<[f64; 3]> {
        let cw = vp[3] * x + vp[7] * y + vp[11] * z + vp[15];
        if !(cw > 0.0) {
            return None;
        }
        let nx = (vp[0] * x + vp[4] * y + vp[8] * z + vp[12]) / cw;
        let ny = (vp[1] * x + vp[5] * y + vp[9] * z + vp[13]) / cw;
        if !((-1.0..=1.0).contains(&nx) && (-1.0..=1.0).contains(&ny)) {
            return None;
        }
        Some([(nx + 1.0) / 2.0 * width, (1.0 - ny) / 2.0 * height, cw])
    }

    /// Where the point (x, y, z) shows on a canvas `width` × `height` CSS pixels: None when it is behind the camera,
    /// past its far plane or not a point. (Off the canvas it is still answered, as today.)
    pub fn project(&self, x: f64, y: f64, z: f64, width: f64, height: f64) -> Option<[f64; 2]> {
        let vp = self.view_projection(width / height);
        let p = [x, y, z, 1.0];
        let clip: [f64; 4] = std::array::from_fn(|r| (0..4).map(|c| vp[c * 4 + r] * p[c]).sum());
        if !(clip[3] > 0.0) {
            return None;
        }
        let nz = clip[2] / clip[3];
        let sx = (clip[0] / clip[3] + 1.0) / 2.0 * width;
        let sy = (1.0 - clip[1] / clip[3]) / 2.0 * height;
        if !((0.0..=1.0).contains(&nz) && sx.is_finite() && sy.is_finite()) {
            return None;
        }
        Some([sx, sy])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::lens::LENS;
    use serde_json::Value;

    // Goldens: the TS `GameCamera` (PlayCanvas, a null device, LENS, 1600 × 900), `bun` on
    // render-plan/notes/S-10.md's script; PlayCanvas works in f32, hence the tolerances.
    const GOLD: &str = include_str!("game_gold.json");

    fn close(a: f64, b: &Value, tol: f64, what: &str) {
        let b = b.as_f64().unwrap();
        assert!((a - b).abs() <= tol * (1.0 + b.abs()), "{what}: {a} vs {b}");
    }

    #[test]
    fn poses_rays_and_projections_are_the_ts_cameras() {
        let gold: Vec<Value> = serde_json::from_str(GOLD).unwrap();
        let (w, h) = (1600.0, 900.0);
        let pts = [
            [10.0, 0.0, 12.0],
            [14.0, 1.0, 9.0],
            [0.0, 0.0, 0.0],
            [-40.0, 3.0, 90.0],
            [520.0, 0.0, 410.0],
            [10.0, 0.0, -30.0],
        ];
        let screens = [[800.0, 450.0], [0.0, 0.0], [1600.0, 900.0], [400.0, 700.0]];
        let mut cam = GameCamera::new(LENS);
        for g in &gold[..3] {
            let p: Vec<f64> = g["pose"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_f64().unwrap())
                .collect();
            cam.set_pose(p[0], p[1], p[2], p[3], p[4], p[5], p[6], p[7]);
            close(cam.near(), &g["near"], 1e-6, "near");
            for i in 0..3 {
                close(cam.eye()[i], &g["eye"][i], 1e-5, "eye");
                close(cam.forward()[i], &g["fwd"][i], 1e-5, "forward");
            }
            let vp = cam.view_projection(w / h);
            for (k, [x, y, z]) in pts.into_iter().enumerate() {
                match cam.project(x, y, z, w, h) {
                    Some(s) => (0..2).for_each(|i| close(s[i], &g["proj"][k][i], 1e-4, "project")),
                    None => assert!(
                        g["proj"][k].is_null(),
                        "project {k}: none, TS {}",
                        g["proj"][k]
                    ),
                }
                match GameCamera::project_with(&vp, x, y, z, w, h) {
                    Some(s) => {
                        (0..3).for_each(|i| close(s[i], &g["pw"][k][i], 1e-4, "project_with"))
                    }
                    None => assert!(
                        g["pw"][k].is_null(),
                        "project_with {k}: none, TS {}",
                        g["pw"][k]
                    ),
                }
            }
            for (k, [sx, sy]) in screens.into_iter().enumerate() {
                let (o, d) = cam.ray(sx, sy, w, h);
                (0..3).for_each(|i| close(o[i], &g["rays"][k][i], 1e-5, "ray origin"));
                (0..3).for_each(|i| close(d[i], &g["rays"][k][3 + i], 1e-5, "ray way"));
            }
        }
        // Planes held (`set_planes`): the near plane the held one at any distance, the far the town view's.
        cam.set_planes(3.5, 2200.0);
        cam.set_pose(
            -std::f64::consts::PI * 0.62,
            0.86,
            24.0,
            10.0,
            0.0,
            12.0,
            0.0,
            0.0,
        );
        close(cam.near(), &gold[3]["held"][0], 1e-6, "held near");
        close(cam.far(), &gold[3]["held"][1], 1e-6, "held far");
    }

    #[test]
    fn a_ray_through_a_projected_point_passes_through_it() {
        let mut cam = GameCamera::new(LENS);
        cam.set_pose(0.7, 1.1, 40.0, 5.0, 1.0, -3.0, 0.02, 0.01);
        let p = [9.0, 0.5, 2.0];
        let [sx, sy] = cam.project(p[0], p[1], p[2], 1280.0, 720.0).unwrap();
        let (o, d) = cam.ray(sx, sy, 1280.0, 720.0);
        let t = dot(sub(p, o), d);
        let miss = sub(p, std::array::from_fn(|i| o[i] + d[i] * t));
        assert!(dot(miss, miss).sqrt() < 1e-9);
        // The near plane is at depth 1, the far at 0 (reversed-Z).
        let vp = cam.view_projection(16.0 / 9.0);
        let depth = |q: V3| {
            let c: [f64; 4] = std::array::from_fn(|r| {
                (0..3).map(|k| vp[k * 4 + r] * q[k]).sum::<f64>() + vp[12 + r]
            });
            c[2] / c[3]
        };
        let e = cam.eye();
        let along = |m: f64| std::array::from_fn(|i| e[i] + cam.forward()[i] * m);
        assert!((depth(along(cam.near())) - 1.0).abs() < 1e-9);
        assert!(depth(along(cam.far())).abs() < 1e-9);
    }
}
