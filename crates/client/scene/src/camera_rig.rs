//! The director's camera rig: a port of web/src/render/shared/cameraRig.ts (W0-063).
//!
//! The camera is not held by the rig (Rust has no shared reference to it): `set_shot` and `frame` take it as an argument.

use client_base::lens::{angle_delta, ease};
use client_base::render_types::GameShot;

/// A point in 3D (the camera's target).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RigPoint {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// The camera the rig drives: an orbit pose (any camera with these fields).
#[derive(Clone, Debug, PartialEq)]
pub struct RigCamera {
    pub alpha: f64,
    pub beta: f64,
    pub radius: f64,
    pub target: RigPoint,
}

#[derive(Clone, Copy)]
struct Pose {
    alpha: f64,
    beta: f64,
    radius: f64,
    tx: f64,
    tz: f64,
}

fn pose() -> Pose {
    Pose {
        alpha: 0.0,
        beta: 0.9,
        radius: 24.0,
        tx: 0.0,
        tz: 0.0,
    }
}

/// Default glide time (seconds).
const GLIDE: f64 = 2.6;
/// How quickly a settled shot follows moving residents (seconds to close most of the gap).
const FOLLOW_LAG: f64 = 0.9;
/// How far (m) a camera that has caught up with whoever it follows may fall behind them again. Its easing alone trails a
/// walker by their speed times its lag: under a metre at game speed 1, 22 m at speed 4 (45 m/s), off the screen.
pub const FOLLOW_GAP: f64 = 1.2;

/// Keeps `target` (x, z) within `FOLLOW_GAP` of (x, z) once it has caught up (`caught`: within it already, the last
/// frame); returns whether it is within it now. Before that it eases in as it will (a glide to someone far off).
pub fn keep_up(target: &mut (f64, f64), x: f64, z: f64, caught: bool) -> bool {
    let dx = target.0 - x;
    let dz = target.1 - z;
    let gap = dx.hypot(dz);
    if gap <= FOLLOW_GAP {
        return true;
    }
    if !caught {
        return false;
    }
    target.0 = x + (dx / gap) * FOLLOW_GAP;
    target.1 = z + (dz / gap) * FOLLOW_GAP;
    true
}

/// Interpolated head position of resident `index`; false if not drawn.
pub type SimHead = Box<dyn FnMut(f64, &mut RigPoint) -> bool>;

pub struct GameCameraRig {
    cur: Pose,
    from: Pose,
    goal: Pose,
    shot: Option<GameShot>,
    t: f64,
    duration: f64,
    head: RigPoint,
    /// Whether the settled shot has caught up with the residents it follows (`keep_up`).
    caught: bool,
    at: (f64, f64),
    limits_radius: (f64, f64),
    limits_beta: (f64, f64),
    sim_head: SimHead,
    /// Stops what is left of the player's last drag (`OrbitControls.stopInertia`).
    stop_input: Box<dyn FnMut()>,
    /// Where the target stands (m, the renderer's heights: on a land with relief, the ground under it); none: at 0.
    pub ground: Option<Box<dyn Fn(f64, f64) -> f64>>,
}

impl GameCameraRig {
    pub fn new(
        limits_radius: (f64, f64),
        limits_beta: (f64, f64),
        sim_head: SimHead,
        stop_input: Box<dyn FnMut()>,
    ) -> Self {
        GameCameraRig {
            cur: pose(),
            from: pose(),
            goal: pose(),
            shot: None,
            t: 0.0,
            duration: 0.0,
            head: RigPoint::default(),
            caught: false,
            at: (0.0, 0.0),
            limits_radius,
            limits_beta,
            sim_head,
            stop_input,
            ground: None,
        }
    }

    pub fn active(&self) -> bool {
        self.shot.is_some()
    }

    /// Starts a shot from wherever the camera is now; `cut` jumps there.
    pub fn set_shot(&mut self, camera: &RigCamera, shot: GameShot, cut: bool) {
        if self.shot.is_none() {
            self.cur = Pose {
                alpha: camera.alpha,
                beta: camera.beta,
                radius: camera.radius,
                tx: camera.target.x,
                tz: camera.target.z,
            };
        }
        let mut g = self.goal;
        g.alpha = shot.alpha.unwrap_or(self.cur.alpha);
        g.beta = clamp(shot.beta.unwrap_or(self.cur.beta), self.limits_beta);
        g.radius = clamp(shot.radius.unwrap_or(self.cur.radius), self.limits_radius);
        self.duration = if cut {
            0.0
        } else {
            shot.duration.unwrap_or(GLIDE).max(0.0)
        };
        self.shot = Some(shot);
        self.aim(&mut g);
        self.goal = g;
        self.from = self.cur;
        self.t = 0.0;
        self.caught = false;
        if self.duration == 0.0 {
            self.cur = g;
        }
    }

    /// Hands the camera back to the player where it is, without a jolt.
    pub fn release(&mut self) {
        self.shot = None;
        (self.stop_input)();
    }

    /// Advances and applies the pose.
    pub fn frame(&mut self, camera: &mut RigCamera, dt: f64) {
        let Some(shot) = self.shot.as_ref() else {
            return;
        };
        let drift = shot.drift.unwrap_or(0.0);
        let following = shot.follow.as_ref().is_some_and(|f| !f.is_empty());
        let mut g = self.goal;
        g.alpha += drift * dt;
        self.aim(&mut g);
        self.goal = g;
        let mut c = self.cur;
        if self.t < self.duration {
            self.t = self.duration.min(self.t + dt);
            let k = ease(self.t / self.duration);
            let f = self.from;
            c.alpha = f.alpha + angle_delta(f.alpha, g.alpha) * k;
            c.beta = f.beta + (g.beta - f.beta) * k;
            c.radius = (f.radius.ln() + (g.radius.ln() - f.radius.ln()) * k).exp();
            c.tx = f.tx + (g.tx - f.tx) * k;
            c.tz = f.tz + (g.tz - f.tz) * k;
        } else {
            let k = 1.0 - (-dt / FOLLOW_LAG).exp();
            c.alpha += angle_delta(c.alpha, g.alpha) * k;
            c.beta += (g.beta - c.beta) * k;
            c.radius += (g.radius - c.radius) * k;
            c.tx += (g.tx - c.tx) * k;
            c.tz += (g.tz - c.tz) * k;
            // (Following residents, never far behind them, however fast the game runs.)
            if following {
                self.at = (c.tx, c.tz);
                self.caught = keep_up(&mut self.at, g.tx, g.tz, self.caught);
                c.tx = self.at.0;
                c.tz = self.at.1;
            }
        }
        self.cur = c;
        camera.alpha = c.alpha;
        camera.beta = c.beta;
        camera.radius = c.radius;
        camera.target.x = c.tx;
        camera.target.y = self
            .ground
            .as_ref()
            .map_or(0.0, |ground| ground(c.tx, c.tz));
        camera.target.z = c.tz;
        // The director owns the camera: no leftover spin from the player's last drag.
        (self.stop_input)();
    }

    /// The shot's target: its point, or the middle of the residents it follows (when drawn).
    fn aim(&mut self, g: &mut Pose) {
        let Some(shot) = self.shot.as_ref() else {
            return;
        };
        if let Some(follow) = shot.follow.as_ref().filter(|f| !f.is_empty()) {
            let (mut x, mut z, mut n) = (0.0, 0.0, 0.0);
            for &i in follow {
                if !(self.sim_head)(i, &mut self.head) {
                    continue;
                }
                x += self.head.x;
                z += self.head.z;
                n += 1.0;
            }
            if n != 0.0 {
                g.tx = x / n;
                g.tz = z / n;
                return;
            }
        }
        if let Some(target) = &shot.target {
            g.tx = target.x;
            g.tz = target.z;
        }
    }
}

fn clamp(v: f64, (lo, hi): (f64, f64)) -> f64 {
    hi.min(lo.max(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// A resident's walking speed (m/s) at each game speed (1.5 m/s times `PLAYBACK_RATE`).
    const SPEEDS: [f64; 4] = [1.5, 4.5, 15.0, 90.0];
    const DT: f64 = 1.0 / 60.0;

    #[test]
    fn the_players_follow_never_more_than_the_gap_behind_once_caught_up_at_any_speed() {
        for v in SPEEDS {
            let mut t = (0.0, 0.0);
            let mut caught = false;
            let mut worst: f64 = 0.0;
            for f in 0..120 {
                let x = v * f as f64 * DT;
                // (The renderer's easing, then `keep_up`.)
                let k = 1.0 - (-DT / 0.5).exp();
                t.0 += (x - t.0) * k;
                caught = keep_up(&mut t, x, 0.0, caught);
                worst = worst.max((t.0 - x).hypot(t.1));
            }
            assert!(worst <= FOLLOW_GAP + 1e-9);
        }
    }

    #[test]
    fn a_follow_started_far_off_glides_in_rather_than_jumping() {
        let mut t = (0.0, 0.0);
        let mut caught = false;
        let mut biggest = f64::NEG_INFINITY;
        for _ in 0..240 {
            let was = t.0;
            t.0 += (30.0 - t.0) * (1.0 - (-DT / 0.5).exp());
            caught = keep_up(&mut t, 30.0, 0.0, caught);
            biggest = biggest.max(t.0 - was);
        }
        assert!(caught);
        // (Eased: under a metre a frame, not 28 m at once.)
        assert!(biggest < 1.0);
    }

    #[test]
    fn the_directors_shot_following_a_resident_walking_at_speed_4() {
        let head = Rc::new(RefCell::new((0.0_f64, 0.0_f64)));
        let mut camera = RigCamera {
            alpha: 0.0,
            beta: 0.9,
            radius: 12.0,
            target: RigPoint::default(),
        };
        let h = head.clone();
        let mut rig = GameCameraRig::new(
            (4.0, 60.0),
            (0.3, 1.4),
            Box::new(move |_, out| {
                let h = h.borrow();
                out.x = h.0;
                out.y = 1.6;
                out.z = h.1;
                true
            }),
            Box::new(|| {}),
        );
        let shot = GameShot {
            target: None,
            follow: Some(vec![0.0]),
            alpha: None,
            beta: None,
            radius: None,
            drift: None,
            duration: Some(0.5),
        };
        rig.set_shot(&camera, shot, false);
        let mut worst: f64 = 0.0;
        for f in 0..240 {
            if f > 60 {
                head.borrow_mut().0 += 45.0 * DT;
            }
            rig.frame(&mut camera, DT);
            if f > 30 {
                let h = head.borrow();
                worst = worst.max((camera.target.x - h.0).hypot(camera.target.z - h.1));
            }
        }
        assert!(worst <= FOLLOW_GAP + 1e-6);
    }
}
