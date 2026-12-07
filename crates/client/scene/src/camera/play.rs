//! The play camera's glue: the camera half of web/src/render/pc/PlayCanvasRenderer.ts without the engine. The orbit
//! (`orbit.rs`) set up as the renderer sets it, the director's shot (`camera_rig.rs`), following a resident, the
//! flights and glides (`focus.rs` `Flight`), walk mode's eye, the target on the ground and the datum (`space.ts`), and
//! each frame the town view's share of the camera (`town_camera.rs`: planes, the sky's reach, the haze) before the
//! pose goes on the `GameCamera`.
//!
//! What the camera reads of the world (residents' heads, the landscape) comes through `CameraWorld`. Heights are the
//! engine's, as today's contract has them: game heights less the datum (the viewed lot's pad).

use super::game::{GameCamera, V3};
use crate::camera_rig::{GameCameraRig, RigCamera, RigPoint, keep_up};
use crate::focus::{Bounds, Flight, PanWorld, Target, pan_bounds};
use crate::look::LOOK;
use crate::orbit::{OrbitControls, OrbitLimits, PanBounds};
use crate::overview_camera::{OverviewCameraTarget, view_shift};
use crate::town_camera::{
    TOWN_RADIUS_LIMITS, edge_fog, land_edge, menu_fog, menu_fog_from, town_arrival, town_clearance,
    town_far, town_fog, town_fog_from, town_near, town_orbit,
};
use client_base::lens::{
    BETA_LIMITS, DEFAULT_ORBIT, LENS, Lens, RADIUS_LIMITS, WALK_LENS, town_blend,
};
use client_base::render_types::{CameraPose, GameShot};
use std::cell::{Cell, RefCell};
use std::f64::consts::PI;
use std::rc::Rc;

/// The game camera's target eases to the ground under it over this (s): `settle_target`.
const TARGET_EASE: f64 = 0.25;

/// What the camera reads of the world. Every answer is in game heights; the glue takes the datum off.
pub trait CameraWorld {
    /// Resident `index`'s head, interpolated, while drawn (`Characters.head`).
    fn head(&self, _index: usize, _out: &mut V3) -> bool {
        false
    }
    /// Where resident `index` stands while not drawn (off the lot: `Characters.spot`).
    fn spot(&self, _index: usize, _out: &mut V3) -> bool {
        false
    }
    /// The landscape's ground at (`x`, `z`); None without a landscape.
    fn land(&self, _x: f64, _z: f64) -> Option<f64> {
        None
    }
    /// The landscape is drawn from a height field (a land the town follows, or one the brushes shaped).
    fn height_field(&self) -> bool {
        false
    }
    /// The landscape is a mountain one (the town view's haze thinner round it).
    fn mountainous(&self) -> bool {
        false
    }
}

/// A world with nothing in it: no residents, no landscape (flat at 0).
pub struct NoWorld;
impl CameraWorld for NoWorld {}

/// What the frame is drawn with besides the camera's pose: the haze and the sky's dome.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CameraFrame {
    /// The haze's density (`scene.fog.density`) and where it begins (m from the eye, `setFogFrom`).
    pub fog: f64,
    pub fog_from: f64,
    /// The far plane the sky's dome stands inside, and how far into the town view (`lot.skyReach`).
    pub sky_reach: f64,
    pub blend: f64,
}

/// Walk mode: the eye in a resident's head.
#[derive(Clone, Copy, Debug)]
struct Walk {
    index: usize,
    heading: f64,
    pitch: f64,
    eye: V3,
    /// The head bone this frame (the eye eases to it).
    head: V3,
    seen: bool,
}

pub struct PlayCamera {
    pub orbit: OrbitControls,
    pub camera: GameCamera,
    rig: GameCameraRig,
    /// The heads of the shot's residents this frame (the rig asks for them by index).
    heads: Rc<RefCell<Vec<(f64, V3)>>>,
    /// The rig asked for the player's leftover motion to stop.
    stop: Rc<Cell<bool>>,
    shot_follow: Vec<f64>,
    follow: Option<usize>,
    follow_caught: bool,
    flight: Flight,
    /// A glide under way (`glide_to`): the resident it lands on, if any.
    glide: Option<Option<usize>>,
    walk: Option<Walk>,
    datum: f64,
    /// The play camera's far plane (the preset's in a big world) and the land with its landscape (x0, z0, x1, z1).
    play_far: f64,
    reach: [f64; 4],
    blend_drawn: f64,
    /// The camera was placed (`set_pose`, or a world framed it): the next world doesn't turn it to its lot.
    pub placed: bool,
    pub reduced_motion: bool,
}

impl Default for PlayCamera {
    fn default() -> Self {
        Self::new()
    }
}

impl PlayCamera {
    pub fn new() -> PlayCamera {
        let limits = OrbitLimits {
            radius: TOWN_RADIUS_LIMITS,
            beta: BETA_LIMITS,
        };
        let mut o = OrbitControls::new(
            DEFAULT_ORBIT.alpha,
            DEFAULT_ORBIT.beta,
            DEFAULT_ORBIT.radius,
            limits,
        );
        o.wheel_delta_percentage = 0.012;
        o.panning_sensibility = 90.0;
        o.map_panning = true;
        o.pan_radius = Some(24.0);
        o.set_inertia(0.82);
        o.set_panning_inertia(0.82);
        let heads: Rc<RefCell<Vec<(f64, V3)>>> = Rc::default();
        let stop: Rc<Cell<bool>> = Rc::default();
        let (h, s) = (heads.clone(), stop.clone());
        let rig = GameCameraRig::new(
            (RADIUS_LIMITS[0], RADIUS_LIMITS[1]),
            (BETA_LIMITS[0], BETA_LIMITS[1]),
            Box::new(
                move |i, out: &mut RigPoint| match h.borrow().iter().find(|(j, _)| *j == i) {
                    Some((_, p)) => {
                        (out.x, out.y, out.z) = (p[0], p[1], p[2]);
                        true
                    }
                    None => false,
                },
            ),
            Box::new(move || s.set(true)),
        );
        PlayCamera {
            orbit: o,
            camera: GameCamera::new(LENS),
            rig,
            heads,
            stop,
            shot_follow: Vec::new(),
            follow: None,
            follow_caught: false,
            flight: Flight::new(),
            glide: None,
            walk: None,
            datum: 0.0,
            play_far: LENS.far,
            reach: [0.0; 4],
            blend_drawn: 0.0,
            placed: false,
            reduced_motion: false,
        }
    }

    /// The player's camera sensitivity (`configure`): turning, panning and the wheel by it (never under a quarter).
    pub fn set_sensitivity(&mut self, sensitivity: f64) {
        let s = sensitivity.max(0.25);
        self.orbit.angular_sensibility_x = 1000.0 / s;
        self.orbit.angular_sensibility_y = 1000.0 / s;
        self.orbit.panning_sensibility = 90.0 / s;
        self.orbit.wheel_delta_percentage = 0.012 * s;
    }

    /// A left drag turns the camera (`setLeftDragCamera`), else only the middle and right buttons do.
    pub fn set_left_drag(&mut self, on: bool) {
        self.orbit.buttons = if on { vec![0, 1, 2] } else { vec![1, 2] };
    }

    /// A world taken on (`buildWorld`'s camera part): the target roams the land (`pan_bounds`), held further in and
    /// tilted in a bird's-eye range from the town view (`town_orbit`), `ring` m of landscape past its edge, the far
    /// plane `far` (a big world's preset's, else the lens's).
    pub fn set_world(&mut self, world: &PanWorld, ring: f64, far: f64) {
        let Bounds { x0, z0, x1, z1 } = pan_bounds(world);
        self.orbit.pan_bounds = Some(PanBounds { x0, z0, x1, z1 });
        let depth = world.storey_depth.unwrap_or(world.depth);
        self.orbit.shape = Some(town_orbit(world.width, depth, -x0, ring));
        self.reach = [-ring, -ring, world.width + ring, depth + ring];
        self.orbit.check_limits();
        self.play_far = far;
        if self.blend_drawn == 0.0 && self.camera.far() != far {
            self.camera.set_lens(self.lens_now(far));
        }
    }

    /// Turns the camera to look at (`x`, `z`) from where its eye is (`aimAt`: a world's lot framed).
    pub fn aim_at(&mut self, x: f64, z: f64, world: &dyn CameraWorld) {
        let o = &mut self.orbit;
        let sb = libm::sin(o.beta);
        let eye = [
            o.target.x + o.radius * libm::cos(o.alpha) * sb,
            o.target.y + o.radius * libm::cos(o.beta),
            o.target.z + o.radius * libm::sin(o.alpha) * sb,
        ];
        let y = target_ground(world, self.datum, x, z);
        let o = &mut self.orbit;
        let (dx, dy, dz) = (eye[0] - x, eye[1] - y, eye[2] - z);
        let r = libm::hypot(libm::hypot(dx, dy), dz);
        let r = if r != 0.0 { r } else { o.radius };
        (o.target.x, o.target.y, o.target.z) = (x, y, z);
        o.radius = r;
        o.alpha = libm::atan2(dz, dx);
        o.beta = libm::acos((dy / r).clamp(-1.0, 1.0));
        o.check_limits();
    }

    /// The datum taken on (`d`, game space): the target shifted by the old datum less the new one, so nothing jumps
    /// (it then eases to the ground under it: `settle_target`).
    pub fn apply_datum(&mut self, d: f64) {
        if d == self.datum {
            return;
        }
        self.orbit.target.y += self.datum - d;
        self.datum = d;
    }

    pub fn datum(&self) -> f64 {
        self.datum
    }

    pub fn pose(&self) -> CameraPose {
        let o = &self.orbit;
        CameraPose {
            alpha: o.alpha,
            beta: o.beta,
            radius: o.radius,
            target: [o.target.x, o.target.y, o.target.z],
        }
    }

    pub fn set_pose(&mut self, pose: &CameraPose) {
        let o = &mut self.orbit;
        [o.target.x, o.target.y, o.target.z] = pose.target;
        o.alpha = pose.alpha;
        o.beta = pose.beta;
        o.radius = pose.radius;
        o.check_limits();
        self.placed = true;
    }

    /// Keeps the viewing angle and moves the camera with its target to (`x`, `z`), no further out than 32 m.
    pub fn focus(&mut self, x: f64, z: f64, world: &dyn CameraWorld) {
        self.flight.stop();
        self.glide = None;
        let y = target_ground(world, self.datum, x, z);
        let o = &mut self.orbit;
        (o.target.x, o.target.y, o.target.z) = (x, y, z);
        o.radius = o.radius.min(32.0);
    }

    pub fn fly_to(&mut self, x: f64, z: f64) {
        let o = &mut self.orbit;
        o.stop_inertia();
        self.glide = None;
        let to = o.radius.max(24.0).min(40.0);
        self.flight.start(
            o.target.x,
            o.target.z,
            o.radius,
            x,
            z,
            to,
            self.reduced_motion,
        );
    }

    /// A glide to (`x`, `z`) at `radius` (none: `town_arrival`'s), landing on resident `follow` if given; `frame`
    /// says when it is done (the TS's `done`).
    pub fn glide_to(&mut self, x: f64, z: f64, radius: Option<f64>, follow: Option<usize>) {
        let o = &mut self.orbit;
        o.stop_inertia();
        o.take_moved();
        let [lo, hi] = o.limits.radius;
        let to = hi.min(lo.max(radius.unwrap_or_else(|| town_arrival(o.radius, follow.is_some()))));
        self.glide = Some(follow);
        self.flight.start(
            o.target.x,
            o.target.z,
            o.radius,
            x,
            z,
            to,
            self.reduced_motion,
        );
    }

    /// The director's shot (`setGameShot`; None hands the camera back). `town`: the menus' town is up (a cut).
    pub fn set_shot(&mut self, shot: Option<GameShot>, cut: bool, town: bool) {
        let Some(shot) = shot else {
            self.rig.release();
            self.take_stop();
            return;
        };
        self.follow = None;
        self.shot_follow = shot.follow.clone().unwrap_or_default();
        let cam = self.rig_camera();
        self.rig.set_shot(&cam, shot, cut || town);
    }

    pub fn shot_active(&self) -> bool {
        self.rig.active()
    }

    pub fn follow_sim(&mut self, index: Option<usize>) {
        if index != self.follow {
            self.follow_caught = false;
        }
        self.follow = index;
    }

    /// Walk mode: the camera in resident `index`'s head (None: back to the orbit camera, which keeps their place).
    /// Returns the heading the view starts at (the camera's).
    pub fn set_walk_view(&mut self, index: Option<usize>) -> f64 {
        self.orbit.enabled = index.is_none();
        let heading = self.orbit.alpha + PI;
        self.walk = index.map(|index| Walk {
            index,
            heading,
            pitch: 0.0,
            eye: [0.0; 3],
            head: [0.0; 3],
            seen: false,
        });
        self.camera.set_lens(self.lens_now(self.play_far));
        if index.is_none() {
            self.orbit.radius = self.orbit.radius.max(6.0);
        }
        heading
    }

    /// The play camera's lens (walk mode's while walking), its far plane `far`.
    fn lens_now(&self, far: f64) -> Lens {
        let lens = if self.walk.is_some() { WALK_LENS } else { LENS };
        Lens { far, ..lens }
    }

    pub fn set_walk_look(&mut self, heading: f64, pitch: f64) {
        if let Some(w) = self.walk.as_mut() {
            (w.heading, w.pitch) = (heading, pitch);
        }
    }

    pub fn walking(&self) -> bool {
        self.walk.is_some()
    }

    /// The game's update (`frameDt` s): the walker's eye, else the director's shot or the followed resident, the
    /// target settled on the ground and the eye kept over the land.
    pub fn update(&mut self, dt: f64, world: &dyn CameraWorld) {
        if self.walk.is_some() {
            self.steer_walk(dt, world);
            return;
        }
        self.steer(dt, world);
        self.settle_target(dt, world);
        self.keep_clear(world);
    }

    /// Each frame after the input (`dt_ms`): the orbit's motion, then a flight under way (a glide ends where the
    /// player's own pan or zoom took it, and lands on who it follows as they walk on). True when a glide ended.
    pub fn frame(&mut self, dt_ms: f64, world: &dyn CameraWorld) -> bool {
        self.orbit.step(dt_ms, 0.05f64.max(dt_ms * 60.0 / 1000.0));
        if let Some(follow) = self.glide
            && self.flight.active
        {
            if self.orbit.take_moved() {
                self.flight.stop();
                self.glide = None;
            } else if let Some(i) = follow {
                let mut at = [0.0; 3];
                if world.spot(i, &mut at) {
                    self.flight.aim(at[0], at[2]);
                }
            }
        }
        let mut p = Target::default();
        if self.flight.step(dt_ms / 1000.0, &mut p) {
            let o = &mut self.orbit;
            (o.target.x, o.target.z, o.radius) = (p.x, p.z, p.radius);
            o.check_limits();
            if !self.flight.active && self.glide.take().is_some() {
                return true;
            }
        }
        false
    }

    /// Puts the camera where the game has it this frame (`applyCamera` outside the menus' town), for a canvas
    /// `width` × `height` CSS pixels: the walker's eyes, else the orbit.
    pub fn apply(&mut self, width: f64, height: f64, world: &dyn CameraWorld) -> CameraFrame {
        self.camera.datum = self.datum;
        let aspect = width / height.max(1.0);
        if let Some(Walk {
            heading,
            pitch,
            eye,
            seen: true,
            ..
        }) = self.walk
        {
            // Looking out of the walker's eyes: the orbit pose turned round (the target a step ahead of the eye).
            let r = 0.3;
            let (alpha, beta) = (heading + PI, PI / 2.0 + pitch);
            let (ch, sh, cp) = (libm::cos(heading), libm::sin(heading), libm::cos(pitch));
            let t = [
                eye[0] + r * ch * cp,
                eye[1] + r * libm::sin(pitch),
                eye[2] + r * sh * cp,
            ];
            let out = self.town_share(r, alpha, beta, eye, aspect, false, world, None);
            self.camera
                .set_pose(alpha, beta, r, t[0], t[1], t[2], 0.0, 0.0);
            return out;
        }
        let o = &self.orbit;
        let (alpha, beta, radius, t) = (
            o.alpha,
            o.beta,
            o.radius,
            [o.target.x, o.target.y, o.target.z],
        );
        let out = self.town_share(
            radius,
            alpha,
            beta,
            orbit_eye(alpha, beta, radius, t),
            aspect,
            false,
            world,
            None,
        );
        self.camera
            .set_pose(alpha, beta, radius, t[0], t[1], t[2], 0.0, 0.0);
        out
    }

    /// The menus' town (`applyCamera` in town mode): the overview's pose, at datum 0, with the full town view's
    /// planes, sky and haze at any distance; `reach`: its land with the landscape round it (x0, z0, x1, z1), `world`
    /// its landscape.
    pub fn apply_menus(
        &mut self,
        p: &OverviewCameraTarget,
        reach: [f64; 4],
        width: f64,
        height: f64,
        world: &dyn CameraWorld,
    ) -> CameraFrame {
        self.camera.datum = 0.0;
        let t = [p.target.x, p.target.y, p.target.z];
        let eye = orbit_eye(p.alpha, p.beta, p.radius, t);
        // (Drawn from the view offset's place: the near plane's clearance goes by it.)
        let shift = view_shift(
            p.alpha,
            p.beta,
            p.target_screen_offset.x,
            p.target_screen_offset.y,
            &mut [0.0; 3],
        );
        let aspect = width / height.max(1.0);
        let out = self.town_share(
            p.radius,
            p.alpha,
            p.beta,
            eye,
            aspect,
            true,
            world,
            Some((reach, shift)),
        );
        let (ox, oy) = (p.target_screen_offset.x, p.target_screen_offset.y);
        self.camera
            .set_pose(p.alpha, p.beta, p.radius, t[0], t[1], t[2], ox, oy);
        out
    }

    /// The town view's share of the camera before it is posed (`applyTownCamera`): for an orbit `radius` m out along
    /// `alpha`, tilted `beta`, its eye at `e`, the near plane moved out and the far plane past the whole world, the
    /// sky's dome out with it, the haze thinned, begun further out and thick enough where the land ends in the
    /// picture to fade its edge. Up to `TOWN_FROM` all of them are the play camera's own. `menus`: the menus' town,
    /// fully in the town view (with its reach and the view offset's shift).
    #[allow(clippy::too_many_arguments)]
    fn town_share(
        &mut self,
        radius: f64,
        alpha: f64,
        beta: f64,
        e: V3,
        aspect: f64,
        menus: bool,
        world: &dyn CameraWorld,
        town: Option<([f64; 4], [f64; 3])>,
    ) -> CameraFrame {
        let blend = if menus { 1.0 } else { town_blend(radius) };
        let [x0, z0, x1, z1] = town.map_or(self.reach, |(r, _)| r);
        if blend > 0.0 {
            let clearance = match town {
                Some((_, s)) => {
                    town_clearance(e[0] + s[0], e[1] + s[1], e[2] + s[2], radius, &|x, z| {
                        world.land(x, z).unwrap_or(0.0)
                    })
                }
                None => e[1] - ground_y(world, self.datum, e[0], e[2]),
            };
            let far = town_far(
                radius,
                self.play_far,
                e[0],
                e[1],
                e[2],
                x0,
                z0,
                x1,
                z1,
                Some(blend),
            );
            self.camera
                .set_planes(town_near(radius, clearance, Some(blend)), far);
        } else if self.blend_drawn > 0.0 {
            self.camera.set_planes(0.0, self.play_far);
        }
        self.blend_drawn = blend;
        let mountains = if world.mountainous() { 0.35 } else { 1.0 };
        let from = if menus {
            menu_fog_from(radius)
        } else {
            town_fog_from(radius)
        };
        let own = LOOK.fog
            * if menus {
                menu_fog(radius, mountains < 1.0)
            } else {
                town_fog(radius)
            };
        let mut fog = own;
        if blend > 0.0 {
            let spread = libm::atan(libm::tan(self.camera.lens().fov / 2.0) * aspect);
            let edge = land_edge(e[0], e[1], e[2], alpha, spread, x0, z0, x1, z1);
            fog = own.max(edge_fog(radius, from, edge, beta) * blend * mountains);
        }
        CameraFrame {
            fog,
            fog_from: from,
            sky_reach: self.camera.far(),
            blend,
        }
    }

    fn rig_camera(&self) -> RigCamera {
        let o = &self.orbit;
        RigCamera {
            alpha: o.alpha,
            beta: o.beta,
            radius: o.radius,
            target: RigPoint {
                x: o.target.x,
                y: o.target.y,
                z: o.target.z,
            },
        }
    }

    fn take_stop(&mut self) {
        if self.stop.replace(false) {
            self.orbit.stop_inertia();
        }
    }

    /// The director's shot, or keeping a followed resident in the middle (`steerCamera`).
    fn steer(&mut self, dt: f64, world: &dyn CameraWorld) {
        if self.rig.active() {
            {
                let mut heads = self.heads.borrow_mut();
                heads.clear();
                for &i in &self.shot_follow {
                    let mut h = [0.0; 3];
                    if i >= 0.0 && world.head(i as usize, &mut h) {
                        heads.push((i, [h[0], h[1] - self.datum, h[2]]));
                    }
                }
            }
            let mut cam = self.rig_camera();
            self.rig.frame(&mut cam, dt);
            let o = &mut self.orbit;
            (o.alpha, o.beta, o.radius) = (cam.alpha, cam.beta, cam.radius);
            (o.target.x, o.target.z) = (cam.target.x, cam.target.z);
            o.target.y = target_ground(world, self.datum, cam.target.x, cam.target.z);
            self.take_stop();
            return;
        }
        let Some(i) = self.follow else { return };
        // Off the drawn lot (on the street, or where the next lot is still being built): where they stand.
        let mut h = [0.0; 3];
        if !world.head(i, &mut h) && !world.spot(i, &mut h) {
            return;
        }
        let t = &mut self.orbit.target;
        let k = 1.0 - libm::exp(-dt / 0.5);
        t.x += (h[0] - t.x) * k;
        t.z += (h[2] - t.z) * k;
        // (Never far behind them once caught up, however fast the game runs: at speed 4 the easing alone trails by 22 m.)
        let mut at = (t.x, t.z);
        self.follow_caught = keep_up(&mut at, h[0], h[2], self.follow_caught);
        (t.x, t.z) = at;
    }

    /// Walk mode: the eye where the walker's head is (the orbit's target goes with it, for what's built and lit round it).
    fn steer_walk(&mut self, dt: f64, world: &dyn CameraWorld) {
        let Some(w) = self.walk.as_mut() else { return };
        let was = w.seen;
        w.seen = world.head(w.index, &mut w.head);
        if !w.seen {
            return;
        }
        w.head[1] -= self.datum + 0.12;
        // (Eased toward the head bone, so the walk's bob, idle sway and head turns don't shake the view; snapped
        // when first seen.)
        let ky = if was {
            1.0 - libm::exp(-dt / 0.08)
        } else {
            1.0
        };
        let kx = if was {
            1.0 - libm::exp(-dt / 0.05)
        } else {
            1.0
        };
        for (i, k) in [(0, kx), (1, ky), (2, kx)] {
            w.eye[i] += (w.head[i] - w.eye[i]) * k;
        }
        let o = &mut self.orbit;
        (o.target.x, o.target.z) = (w.eye[0], w.eye[2]);
        o.radius = o.limits.radius[0];
    }

    /// The target eased to the ground under it (a quarter of a second): no jump as it crosses a step.
    fn settle_target(&mut self, dt: f64, world: &dyn CameraWorld) {
        if !world.height_field() {
            return;
        }
        let t = &mut self.orbit.target;
        let goal = target_ground(world, self.datum, t.x, t.z);
        if (goal - t.y).abs() < 1e-4 {
            return;
        }
        t.y += (goal - t.y) * (1.0 - libm::exp(-dt / TARGET_EASE));
    }

    /// Keeps the eye at least 4 m over the land under it (mountains rise close to some towns), tilting the camera
    /// up in steps of 0.03 rad.
    fn keep_clear(&mut self, world: &dyn CameraWorld) {
        let o = &mut self.orbit;
        for _ in 0..20 {
            if !(o.beta > 0.3) {
                break;
            }
            let s = libm::sin(o.beta) * o.radius;
            let (x, z) = (
                o.target.x + libm::cos(o.alpha) * s,
                o.target.z + libm::sin(o.alpha) * s,
            );
            let Some(land) = world.land(x, z) else { return };
            if o.target.y + libm::cos(o.beta) * o.radius >= land - self.datum + 4.0 {
                break;
            }
            o.beta = 0.3f64.max(o.beta - 0.03);
            o.set_inertial_beta_offset(0.0);
        }
    }
}

/// The arc camera's eye: target + radius × (cos α sin β, cos β, sin α sin β).
fn orbit_eye(alpha: f64, beta: f64, radius: f64, t: V3) -> V3 {
    let flat = libm::sin(beta) * radius;
    [
        t[0] + libm::cos(alpha) * flat,
        t[1] + libm::cos(beta) * radius,
        t[2] + libm::sin(alpha) * flat,
    ]
}

/// The ground at (`x`, `z`) relative to the datum (`groundY`).
fn ground_y(world: &dyn CameraWorld, datum: f64, x: f64, z: f64) -> f64 {
    world.land(x, z).unwrap_or(0.0) - datum
}

/// Where the target stands (`targetGround`): on a height field the ground under it, elsewhere 0.
fn target_ground(world: &dyn CameraWorld, datum: f64, x: f64, z: f64) -> f64 {
    if world.height_field() {
        ground_y(world, datum, x, z)
    } else {
        0.0
    }
}

/// The orbit's key code for a `KeyboardEvent.code` (the original reads `keyCode`): arrows, + and -, the numpad's, and
/// the backslash. 0 for any other.
pub fn key_code(code: &str) -> i32 {
    match code {
        "ArrowLeft" => 37,
        "ArrowUp" => 38,
        "ArrowRight" => 39,
        "ArrowDown" => 40,
        "Equal" => 187,
        "Minus" => 189,
        "NumpadAdd" => 107,
        "NumpadSubtract" => 109,
        "Backslash" => 220,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A big world 1024 m square with 260 m of landscape round it, as the town camera's tests have it.
    fn camera() -> PlayCamera {
        let mut c = PlayCamera::new();
        let world = PanWorld {
            width: 1024.0,
            depth: 1024.0,
            storey_depth: None,
            world_size: Some("big".into()),
        };
        c.set_world(&world, 260.0, LENS.far);
        c
    }

    fn at(c: &mut PlayCamera, radius: f64, alpha: f64, beta: f64) {
        let o = &mut c.orbit;
        (o.radius, o.alpha, o.beta) = (radius, alpha, beta);
        (o.target.x, o.target.y, o.target.z) = (512.0, 0.0, 512.0);
    }

    #[test]
    fn the_town_views_share_is_the_renderers() {
        // Goldens: `applyTownCamera`'s arithmetic on the TS town camera and lens (render-plan/notes/S-10.md), flat
        // land, 1600 × 900: radius, alpha, beta, near, far, fog, fog from, blend.
        let gold = [
            [24.0, -1.9478, 0.86, 0.48, 1600.0, 0.0032, 0.0, 0.0],
            [
                250.0,
                0.3,
                0.7,
                16.721141581632654,
                1600.0,
                0.001536,
                334.8897594752186,
                0.4465196793002915,
            ],
            [
                600.0,
                2.1,
                0.62,
                75.0,
                1648.3666722593161,
                0.0021512161604686285,
                900.0,
                1.0,
            ],
        ];
        let mut c = camera();
        for g in gold {
            at(&mut c, g[0], g[1], g[2]);
            let f = c.apply(1600.0, 900.0, &NoWorld);
            let got = [c.camera.near(), c.camera.far(), f.fog, f.fog_from, f.blend];
            for (a, b) in got.into_iter().zip(&g[3..]) {
                assert!(
                    (a - b).abs() <= 1e-9 * (1.0 + b.abs()),
                    "radius {}: {got:?} vs {:?}",
                    g[0],
                    &g[3..]
                );
            }
            assert_eq!(f.sky_reach, c.camera.far());
        }
        // Back in the play range the play camera's planes come back.
        at(&mut c, 24.0, 0.0, 0.86);
        c.apply(1600.0, 900.0, &NoWorld);
        assert_eq!((c.camera.near(), c.camera.far()), (0.48, LENS.far));
    }

    #[test]
    fn a_datum_taken_on_moves_nothing_drawn() {
        let mut c = camera();
        at(&mut c, 24.0, 0.4, 0.9);
        c.apply(1600.0, 900.0, &NoWorld);
        let (eye, target) = c.camera.drawn();
        c.apply_datum(3.5);
        c.apply(1600.0, 900.0, &NoWorld);
        let (eye2, target2) = c.camera.drawn();
        for i in 0..3 {
            assert!((eye[i] - eye2[i]).abs() < 1e-12 && (target[i] - target2[i]).abs() < 1e-12);
        }
        // The camera's own heights are the engine's: the datum lower.
        assert!((c.camera.target()[1] + 3.5).abs() < 1e-12);
    }

    struct Walker([f64; 3]);
    impl CameraWorld for Walker {
        fn head(&self, index: usize, out: &mut V3) -> bool {
            *out = self.0;
            index == 2
        }
    }

    #[test]
    fn walk_mode_looks_out_of_the_walkers_eyes() {
        let mut c = camera();
        c.apply_datum(1.0);
        let heading = c.set_walk_view(Some(2));
        assert_eq!(heading, c.orbit.alpha + PI);
        assert!(!c.orbit.enabled);
        let w = Walker([100.0, 2.7, 200.0]);
        c.update(1.0 / 60.0, &w);
        c.set_walk_look(0.5, -0.2);
        c.apply(1600.0, 900.0, &w);
        // The eye 12 cm under the head, in the engine's heights (the datum off); looking along the heading, pitched.
        let e = c.camera.eye();
        assert!(
            (e[0] - 100.0).abs() < 1e-9
                && (e[1] - 1.58).abs() < 1e-9
                && (e[2] - 200.0).abs() < 1e-9
        );
        let f = c.camera.forward();
        let want = [
            libm::cos(0.5) * libm::cos(-0.2),
            libm::sin(-0.2),
            libm::sin(0.5) * libm::cos(-0.2),
        ];
        assert!(
            (0..3).all(|i| (f[i] - want[i]).abs() < 1e-9),
            "{f:?} vs {want:?}"
        );
        assert_eq!(
            (c.orbit.target.x, c.orbit.target.z, c.orbit.radius),
            (100.0, 200.0, RADIUS_LIMITS[0])
        );
        c.set_walk_view(None);
        assert!(c.orbit.enabled && c.orbit.radius >= 6.0);
    }

    #[test]
    fn a_followed_resident_is_kept_within_the_gap() {
        let mut c = camera();
        at(&mut c, 24.0, 0.0, 0.9);
        c.follow_sim(Some(2));
        let mut x = 512.0;
        for _ in 0..600 {
            x += 45.0 / 60.0; // (speed 4)
            c.update(1.0 / 60.0, &Walker([x, 1.6, 512.0]));
        }
        assert!((c.orbit.target.x - x).abs() <= crate::camera_rig::FOLLOW_GAP + 1e-9);
    }

    #[test]
    fn a_glide_ends_and_says_so_and_a_pan_of_the_players_ends_it_early() {
        let mut c = camera();
        at(&mut c, 24.0, 0.0, 0.9);
        c.glide_to(600.0, 560.0, Some(20.0), None);
        let mut done = false;
        for _ in 0..240 {
            done |= c.frame(1000.0 / 60.0, &NoWorld);
        }
        assert!(done);
        assert!((c.orbit.target.x - 600.0).abs() < 1e-6 && (c.orbit.radius - 20.0).abs() < 1e-6);
        // Reduce motion: a cut, there on the next frame.
        c.reduced_motion = true;
        c.fly_to(500.0, 500.0);
        c.frame(1000.0 / 60.0, &NoWorld);
        assert!((c.orbit.target.x - 500.0).abs() < 1e-6);
    }

    #[test]
    fn the_director_takes_the_camera_and_hands_it_back() {
        let mut c = camera();
        at(&mut c, 24.0, 0.0, 0.9);
        let shot = GameShot {
            target: Some(client_base::render_types::GameShotTarget { x: 530.0, z: 500.0 }),
            follow: None,
            alpha: Some(1.0),
            beta: Some(1.0),
            radius: Some(30.0),
            drift: None,
            duration: Some(0.0),
        };
        c.set_shot(Some(shot), false, false);
        c.update(1.0 / 60.0, &NoWorld);
        assert!(c.shot_active());
        assert!((c.orbit.target.x - 530.0).abs() < 1e-9 && (c.orbit.radius - 30.0).abs() < 1e-9);
        c.set_shot(None, false, false);
        assert!(!c.shot_active());
    }

    #[test]
    fn keys_map_to_the_orbits_codes() {
        assert_eq!(
            [
                "ArrowLeft",
                "ArrowUp",
                "ArrowRight",
                "ArrowDown",
                "Equal",
                "Minus",
                "KeyW"
            ]
            .map(key_code),
            [37, 38, 39, 40, 187, 189, 0]
        );
    }
}
