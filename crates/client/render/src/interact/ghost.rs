//! Buy mode's thing in hand (`pc/placementGhost.ts`, `pc/shaders/ghost.ts`; inventory tools.md 3): the model
//! itself where it fits, a red see-through copy where it cannot go (pulsing), and a flat arrow on the tile a
//! resident uses it from, pointing out of it (green or red), riding with it but turned by quarter turns only. It
//! glides to its tile and turns the short way round, floats a hand's breadth above the floor (or the top it goes
//! on), bobbing, and springs in when a new thing is taken in hand (reduced motion: still, no spring, no pulse).
//!
//! `Ghost` is the motion and the tint; the model where it fits is the lot's (`Lot::add`, moved by `Lot::set_matrix`),
//! the red copy and the arrow are the overlays' `over` list (`red_copy`, `arrow`): the copy shaded per vertex on
//! the CPU as `shaders/ghost.ts` shades it per pixel (sun diffuse and the hemispheric sky, times red, plus 0.25).

use super::mesh::{Mesh, rgba, shape};
use crate::gpu::meshes::Vertex;
use crate::lot::{Kind, Part};
use client_base::render_types::PlacementGhost;
use client_base::storeys::object_centre;
use client_scene::environment::Lighting;
use std::f64::consts::PI;

/// The motion's state (`PlacementGhostView.now` and its goal).
#[derive(Clone, Debug, Default)]
pub struct Ghost {
    pub shown: bool,
    pub valid: bool,
    model: String,
    goal: [f64; 2],
    lift: f64,
    yaw_goal: f64,
    /// Seconds in hand and since it sprang in; where it is (lot rows, above its floor); its turn; its alpha.
    age: f64,
    spawn: f64,
    pub at: [f64; 3],
    yaw: f64,
    pub alpha: f64,
    /// The arrow (its place and turn in the ghost's turned frame), or none.
    arrow: Option<[f64; 4]>,
    pub reduced_motion: bool,
    /// The storey it is on: its floor's height and its first lot row (the picture draws its rows over the ground's).
    pub storey: [f64; 2],
    /// Scale, turn about y, place (column-major): the model's and the red copy's matrix this frame.
    pub matrix: [f64; 16],
}

impl Ghost {
    /// The thing in hand, or none (`set`). Whether it is a new model (the caller builds its copy).
    pub fn set(&mut self, ghost: Option<&PlacementGhost>) -> bool {
        let Some(g) = ghost else {
            self.shown = false;
            return false;
        };
        // (Hidden, its copy was taken off the lot: the same model taken in hand again needs a new one, as a moved
        // object is after the thing in hand before it was put down.)
        let new_model = !self.shown || g.model != self.model;
        let fresh = new_model;
        self.model.clone_from(&g.model);
        let (cx, cz) = object_centre(g.x, g.z, g.w, g.d, g.offset);
        self.goal = [cx, cz];
        self.lift = g.lift.unwrap_or(0.0);
        let turn_deg = g.turn.unwrap_or(0.0);
        let yaw = g.rot * PI / 2.0 + turn_deg * PI / 180.0;
        let turn = (yaw - self.yaw_goal)
            .sin()
            .atan2((yaw - self.yaw_goal).cos());
        self.yaw_goal += turn;
        if !self.shown {
            self.at = [cx, 0.0, cz];
            self.yaw = yaw;
            self.yaw_goal = yaw;
        }
        if fresh {
            self.spawn = 0.0;
        }
        self.shown = true;
        // The arrow rides with it but ignores its free turn: the use tile goes by quarter turns.
        self.arrow = g.front.as_ref().map(|f| {
            let (dx, dz) = (f.x + 0.5 - cx, f.z + 0.5 - cz);
            let (c, s) = (yaw.cos(), yaw.sin());
            [
                dx * c - dz * s,
                -0.04,
                dx * s + dz * c,
                (f.out - g.rot) * PI / 2.0 - turn_deg * PI / 180.0,
            ]
        });
        self.valid = g.valid;
        self.frame(0.0);
        new_model
    }

    /// Each frame while it is in hand (`dt_ms`): glides, turns, floats and bobs, springs in, pulses where it cannot go.
    pub fn frame(&mut self, dt_ms: f64) {
        if !self.shown {
            return;
        }
        let dt = dt_ms.min(50.0) / 1000.0;
        self.age += dt;
        self.spawn += dt;
        let glide = 1.0 - (-dt * 22.0).exp();
        self.at[0] += (self.goal[0] - self.at[0]) * glide;
        self.at[2] += (self.goal[1] - self.at[2]) * glide;
        self.yaw += (self.yaw_goal - self.yaw) * (1.0 - (-dt * 16.0).exp());
        let still = self.reduced_motion;
        self.at[1] = self.lift
            + 0.07
            + if still {
                0.0
            } else {
                0.035 * (self.age * 3.4).sin()
            };
        let t = self.spawn;
        let s = if still || t > 0.6 {
            1.0
        } else {
            1.0 - (-8.0 * t).exp() * (14.0 * t).cos()
        };
        self.alpha = if self.valid {
            0.5
        } else if still {
            0.36
        } else {
            0.36 + 0.14 * (self.age * 9.0).sin()
        };
        let (c, sn) = (self.yaw.cos() * s, self.yaw.sin() * s);
        self.matrix = [
            c,
            0.0,
            -sn,
            0.0,
            0.0,
            s,
            0.0,
            0.0,
            sn,
            0.0,
            c,
            0.0,
            self.at[0],
            self.at[1] + self.storey[0],
            self.at[2] - self.storey[1],
            1.0,
        ];
    }

    /// The arrow on the use tile (a stem and a head lying flat, pointing +z out of the thing's front), green or red.
    pub fn arrow(&self, out: &mut Mesh) {
        let Some([ax, ay, az, yaw]) = self.arrow.filter(|_| self.shown) else {
            return;
        };
        const POINTS: [[f64; 3]; 7] = [
            [-0.09, 0.0, -0.36],
            [0.09, 0.0, -0.36],
            [0.09, 0.0, 0.04],
            [-0.09, 0.0, 0.04],
            [-0.26, 0.0, 0.04],
            [0.26, 0.0, 0.04],
            [0.0, 0.0, 0.38],
        ];
        // Its own turn and place inside the ghost's frame, then the ghost's matrix.
        let (c, s) = (yaw.cos(), yaw.sin());
        let local = [
            c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, ax, ay, az, 1.0,
        ];
        let m = mul(&self.matrix, &local);
        let rgb = if self.valid {
            [0.55, 1.0, 0.6]
        } else {
            [1.0, 0.45, 0.42]
        };
        let colour = rgba(rgb, self.alpha + 0.25);
        out.triangles(
            &POINTS,
            &[0, 2, 1, 0, 3, 2, 4, 6, 5],
            &m,
            |_| colour,
            shape::NO_FOG,
        );
    }

    /// The red copy of `parts` (the model's template; its leaf cards left out: no cut-out here) where it cannot go,
    /// lit by `l` per vertex.
    pub fn red_copy(&self, out: &mut Mesh, parts: &[Part], l: &Lighting) {
        if !self.shown || self.valid {
            return;
        }
        let d = &l.sun_direction;
        let len = (d.x * d.x + d.y * d.y + d.z * d.z).sqrt().max(1e-9);
        let sun_dir = [-d.x / len, -d.y / len, -d.z / len];
        let rgb = |c: &client_scene::environment::RGB, k: f64| [c.r * k, c.g * k, c.b * k];
        let sun = rgb(&l.sun_color, l.sun_intensity);
        let sky = rgb(&l.sky_color, l.sky_intensity);
        let ground = rgb(&l.ground_color, l.sky_intensity);
        let h = (0.2f64 * 0.2 + 1.0 + 0.3 * 0.3).sqrt();
        let hemi = [0.2 / h, 1.0 / h, -0.3 / h];
        let m = &self.matrix;
        let alpha = self.alpha;
        for part in parts.iter().filter(|p| p.kind != Kind::Cutout) {
            let positions: Vec<[f64; 3]> = part
                .vertices
                .iter()
                .map(|v| v.position.map(f64::from))
                .collect();
            let shade = |i: usize| {
                let v: &Vertex = &part.vertices[i];
                let n0 = v.normal.map(|x| f64::from(x) / 32767.0);
                let n = [0, 1, 2].map(|r| m[r] * n0[0] + m[4 + r] * n0[1] + m[8 + r] * n0[2]);
                let nl = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9);
                let n = n.map(|x| x / nl);
                let dot = |a: [f64; 3]| n[0] * a[0] + n[1] * a[1] + n[2] * a[2];
                let (diffuse, up) = (dot(sun_dir).max(0.0), dot(hemi) * 0.5 + 0.5);
                let red = [1.0, 0.45, 0.42];
                let c: [f64; 3] = std::array::from_fn(|k| {
                    let light = sun[k] * diffuse + ground[k] + (sky[k] - ground[k]) * up;
                    (light * red[k] + 0.25).clamp(0.0, 1.0) * f64::from(v.colour[k]) / 255.0
                });
                // (`pow(color, 2.2)` out: the vertex's sRGB is `color`.)
                rgba(c, alpha)
            };
            out.triangles(&positions, &part.indices, m, shade, shape::NO_FOG);
        }
    }
}

/// `a` × `b`, column-major.
pub fn mul(a: &[f64; 16], b: &[f64; 16]) -> [f64; 16] {
    std::array::from_fn(|i| {
        let (c, r) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::render_types::GhostFront;

    fn ghost(x: f64, rot: f64, valid: bool) -> PlacementGhost {
        PlacementGhost {
            model: "model.chair".into(),
            def: None,
            colors: None,
            x,
            z: 2.0,
            rot,
            turn: None,
            offset: None,
            lift: None,
            w: 1.0,
            d: 1.0,
            resize: None,
            front: Some(GhostFront {
                x,
                z: 3.0,
                out: 0.0,
            }),
            valid,
            wall: None,
        }
    }

    /// `PlacementGhostView`'s motion in bun (goldens from `golden_ghost.ts` beside this file): taken in hand at
    /// (1, 2), moved to (3, 2) turned a quarter, 40 frames of 16 ms; where it can't go.
    #[test]
    fn it_glides_turns_bobs_and_springs_as_the_ts_ghost() {
        let mut g = Ghost::default();
        assert!(g.set(Some(&ghost(1.0, 0.0, true))));
        let mut at = Vec::new();
        for i in 0..40 {
            if i == 5 {
                assert!(!g.set(Some(&ghost(3.0, 1.0, false))));
            }
            g.frame(16.0);
            at.push(g.matrix);
        }
        let want: [[f64; 16]; 3] = GOLDEN;
        for (k, i) in [4usize, 12, 39].into_iter().enumerate() {
            for j in 0..16 {
                // (The TS matrix is a Float32Array.)
                assert!(
                    (at[i][j] - want[k][j]).abs() < 2e-6,
                    "frame {i} [{j}]: {} vs {}",
                    at[i][j],
                    want[k][j]
                );
            }
        }
        assert!((g.alpha - GOLDEN_ALPHA).abs() < 1e-9);
    }

    /// The same model taken in hand again after it was put down (a move: the thing bought before it was the same
    /// model) is a new copy for the caller to add: hiding it removed the one the lot had.
    #[test]
    fn the_same_model_taken_again_is_a_new_copy() {
        let mut g = Ghost::default();
        assert!(g.set(Some(&ghost(1.0, 0.0, true))));
        assert!(!g.set(Some(&ghost(2.0, 0.0, true))));
        assert!(!g.set(None));
        assert!(!g.shown);
        assert!(g.set(Some(&ghost(1.0, 0.0, true))));
    }

    const GOLDEN: [[f64; 16]; 3] = include!("golden_ghost.txt");
    const GOLDEN_ALPHA: f64 = include!("golden_ghost_alpha.txt");
}
