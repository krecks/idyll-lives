//! The menus' overview camera: a port of web/src/render/shared/overviewCamera.ts (W0-067).

use client_base::lens::{angle_delta, ease};
use client_base::render_types::{TownShot, ViewRect};
use client_base::storeys::{StoreyLayout, ground_depth};

/// How far (m, game space) a view offset (`ox`, `oy`: the picture moved by that much to the right and up, as
/// `targetScreenOffset` has it) moves an orbit camera at `alpha`, `beta` and its target: along the view's right and up
/// (a left-handed look-at, up y), into `out`. The camera is drawn from there (`pc/camera.ts` `setPose`), so what keeps
/// it clear of the land looks from there too.
pub fn view_shift(alpha: f64, beta: f64, ox: f64, oy: f64, out: &mut [f64; 3]) -> [f64; 3] {
    if ox == 0.0 && oy == 0.0 {
        *out = [0.0; 3];
        return *out;
    }
    let (sa, ca, sb, cb) = (
        libm::sin(alpha),
        libm::cos(alpha),
        libm::sin(beta),
        libm::cos(beta),
    );
    let (fx, fy, fz) = (-ca * sb, -cb, -sa * sb);
    let mut rl = libm::hypot(fz, fx);
    if rl == 0.0 {
        rl = 1.0;
    }
    let (rx, rz) = (fz / rl, -fx / rl);
    let (ux, uy, uz) = (fy * rz, fz * rx - fx * rz, -fy * rx);
    out[0] = -(ox * rx + oy * ux);
    out[1] = -(oy * uy);
    out[2] = -(ox * rz + oy * uz);
    *out
}

/// A point (m).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Xyz {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// A view offset.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Xy {
    pub x: f64,
    pub y: f64,
}

/// The camera the overview drives: any with these fields.
#[derive(Clone, Debug, PartialEq)]
pub struct OverviewCameraTarget {
    pub alpha: f64,
    pub beta: f64,
    pub radius: f64,
    pub target: Xyz,
    /// Moves the picture by this much in view units (the camera and its target slid along the view's right and up).
    pub target_screen_offset: Xy,
    /// Vertical field of view (radians).
    pub fov: f64,
}

/// How tall the town stands (m), framed with it.
pub const OVERVIEW_TOWN_HEIGHT: f64 = 7.0;

/// How near (radians, and parts of the radius) a settled camera comes to its goal before it's put there.
const SNAP: f64 = 1e-4;
/// The player's zoom comes in as near as this (m from the target), however far out the shot is: the menus' own.
pub const OVERVIEW_NEAREST: f64 = 50.0;
/// The nearest of the new game's land, streets and build steps (`OverviewCamera::set_nearest`): down among the houses.
pub const OVERVIEW_CLOSE: f64 = 10.0;
/// The player's tilt (`nudge`'s `d_beta`) stays within these (radians from straight down).
pub const TILT_MIN: f64 = 0.15;
pub const TILT_MAX: f64 = 1.35;
/// The camera's target is lifted onto the land under it as the camera comes in: not at all from this far out (m)
/// (a shot is framed about the land's datum), wholly from `LIFT_NEAR` in (a close look on a hill).
const LIFT_FAR: f64 = 260.0;
const LIFT_NEAR: f64 = 80.0;
/// No shot is framed from further out than this (m from the target), and the player's zoom goes out no further: the
/// whole of the largest land (960 m) fits the narrowest stage beside the side panel well within it.
pub const OVERVIEW_FARTHEST: f64 = 2400.0;
/// Where along the way from the camera (0) to its target (1) `hidden` looks for the land in the way.
const HIDDEN_AT: [f64; 6] = [0.0, 0.12, 0.25, 0.4, 0.55, 0.7];
/// The ways round the eye `hidden` looks for land over it (`clear` m off each way).
const AROUND: [[f64; 2]; 4] = [[1.0, 0.0], [-1.0, 0.0], [0.0, 1.0], [0.0, -1.0]];
/// How far (m) the player may pan the camera off the shot's focus when no land is given to keep it over (`bounds`).
const PAN_REACH: f64 = 1500.0;
/// With a landscape round the land (`set_bounds`'s `reach`), the least share of the picture's height the land keeps as the
/// camera tilts low (`reach_tilt`): from far out, low, the camera looked across the haze past the landscape, the ring's
/// hills before the land standing in it, at the land as a strip a fifth of the picture high.
pub const LAND_TALL: f64 = 0.4;
/// Or this share of the picture's height the land has at the shot's own tilt, if that is less (`reach_tilt`).
pub const LAND_KEEP: f64 = 0.8;
/// The land's sides the eye stands past are seen over the landscape's ring (`over_ring`) at this many points each, its
/// ground read this many times along the way to each, from where the way comes into the landscape to the land's edge.
const RING_POINTS: usize = 5;
const RING_STEPS: usize = 20;
/// How far (m) the way to the land's edge passes over the ring's ground at least (`over_ring`; the curtain's top is 0.3 m over it).
const RING_CLEAR: f64 = 2.0;

/// The part of the way from `e` on along `d` (0 at `e`, 1 at its end) at which it comes into `a`..`b` (0 from inside; past
/// 1, or infinite, if it never does). One axis of a box.
fn enter(e: f64, d: f64, a: f64, b: f64) -> f64 {
    if e >= a && e <= b {
        return 0.0;
    }
    if d == 0.0 {
        return f64::INFINITY;
    }
    let s = ((if e < a { a } else { b }) - e) / d;
    if s >= 0.0 { s } else { f64::INFINITY }
}

/// A rectangle of the world (m) the camera's target is kept over.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewBounds {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

#[derive(Clone, Copy, Debug)]
struct Pose {
    alpha: f64,
    beta: f64,
    radius: f64,
    tx: f64,
    tz: f64,
    /// View-space offset (`targetScreenOffset`), frames the focus off-centre.
    ox: f64,
    oy: f64,
}

fn pose() -> Pose {
    Pose {
        alpha: 0.0,
        beta: 0.9,
        radius: 60.0,
        tx: 0.0,
        tz: 0.0,
        ox: 0.0,
        oy: 0.0,
    }
}

/// Where the camera's target is now (m), and its distance from it (`OverviewCamera::pose`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OverviewPose {
    pub tx: f64,
    pub tz: f64,
    pub radius: f64,
}

/// Drives the camera in the overview: shots framed into a screen rectangle (fit by projecting
/// the focus box), glides between them (ease in-out), a slow drift and user nudges. Per frame it
/// only does arithmetic on preallocated poses.
pub struct OverviewCamera {
    /// The camera it writes (TS holds a reference; here the rig owns it).
    pub camera: OverviewCameraTarget,
    cur: Pose,
    from: Pose,
    goal: Pose,
    shot: Option<TownShot>,
    t: f64,
    duration: f64,
    drift: f64,
    sway: f64,
    sway_time: f64,
    sway_base: f64,
    /// User orbit and zoom on top of the shot.
    user_alpha: f64,
    user_zoom: f64,
    /// The player's tilt (radians from straight down) in place of the shot's; None: the shot's own.
    tilt: Option<f64>,
    /// How near (m) the player's zoom comes in (`set_nearest`).
    nearest: f64,
    /// The player's pan (m) on top of the shot's focus.
    pan_x: f64,
    pan_z: f64,
    aspect: f64,
    view_w: f64,
    view_h: f64,
    on_arrive: Option<Box<dyn FnOnce()>>,
    /// Height of the land round the town (None: flat), so the camera stays above it with the town in sight.
    pub ground: Option<Box<dyn Fn(f64, f64) -> f64>>,
    /// The land the player's pan keeps the camera's target over (None: within `PAN_REACH` of the shot's focus).
    bounds: Option<OverviewBounds>,
    /// The landscape round the land (None: none): the camera's tilt is kept to what keeps the land more than a strip, and
    /// its edge in sight over the landscape's ring (`reach_tilt`).
    reach: Option<OverviewBounds>,
    /// `reach_tilt`'s last pose and what it gave (the camera at rest asks the same again every frame).
    tilt_asked: [f64; 9],
    tilt_given: f64,
}

impl OverviewCamera {
    pub fn new(camera: OverviewCameraTarget) -> Self {
        OverviewCamera {
            camera,
            cur: pose(),
            from: pose(),
            goal: pose(),
            shot: None,
            t: 0.0,
            duration: 0.0,
            drift: 0.0,
            sway: 0.0,
            sway_time: 0.0,
            sway_base: 0.0,
            user_alpha: 0.0,
            user_zoom: 1.0,
            tilt: None,
            nearest: OVERVIEW_NEAREST,
            pan_x: 0.0,
            pan_z: 0.0,
            aspect: 16.0 / 9.0,
            view_w: 1920.0,
            view_h: 1080.0,
            on_arrive: None,
            ground: None,
            bounds: None,
            reach: None,
            tilt_asked: [f64::NAN; 9],
            tilt_given: 0.0,
        }
    }

    /// Copies the camera's pose (entering the overview from the game).
    pub fn sync_from_camera(&mut self) {
        let c = &self.camera;
        self.cur = Pose {
            alpha: c.alpha,
            beta: c.beta,
            radius: c.radius,
            tx: c.target.x,
            tz: c.target.z,
            ox: c.target_screen_offset.x,
            oy: c.target_screen_offset.y,
        };
    }

    pub fn set_viewport(&mut self, width: f64, height: f64) {
        if width == self.view_w && height == self.view_h {
            return;
        }
        self.view_w = width;
        self.view_h = height;
        self.refit();
    }

    /// Re-fits the current shot (viewport changed), keeping the drift/sway phase.
    fn refit(&mut self) {
        let Some(shot) = &self.shot else { return };
        let alpha = self.goal.alpha;
        let base = self.sway_base;
        let mut s = shot.clone();
        if s.alpha.is_some() {
            s.alpha = Some(alpha);
        }
        self.fit_goal(&s);
        self.goal.alpha = alpha;
        self.sway_base = base;
    }

    /// The land the camera's target is kept over while the player pans (None: none); the pan already made is pulled in.
    /// `reach`: the landscape drawn round it (its box, the land's within it), and the camera tilts no lower than keeps the
    /// land more than a strip, and its edge in sight over the landscape's ring (`reach_tilt`).
    pub fn set_bounds(&mut self, bounds: Option<OverviewBounds>, reach: Option<OverviewBounds>) {
        self.bounds = bounds;
        self.reach = reach;
        self.tilt_asked[0] = f64::NAN;
        self.clamp_pan();
    }

    /// How near (m from the target) the player's zoom comes in from now on: `OVERVIEW_NEAREST` in the menus,
    /// `OVERVIEW_CLOSE` in the new game's steps that shape the town. A zoom already nearer is pulled back out.
    pub fn set_nearest(&mut self, metres: f64) {
        self.nearest = metres.max(1.0);
        self.nudge(0.0, 1.0, 0.0);
    }

    /// How near (m) the player's zoom comes in now (`set_nearest`).
    pub fn nearest(&self) -> f64 {
        self.nearest
    }

    /// Frames `shot`; with `duration` 0 (or `cut`) it jumps there.
    pub fn set_shot(&mut self, shot: TownShot, cut: bool) {
        let prev_alpha = self.shot.as_ref().and_then(|s| s.alpha);
        let alpha_changed = shot.alpha.is_some() && shot.alpha != prev_alpha;
        if alpha_changed {
            self.user_alpha = 0.0;
        }
        if shot.zoom != self.shot.as_ref().and_then(|s| s.zoom) || alpha_changed {
            self.user_zoom = 1.0;
        }
        let prev_beta = self.shot.as_ref().and_then(|s| s.beta).unwrap_or(0.9);
        if shot.beta.unwrap_or(0.9) != prev_beta || alpha_changed {
            self.tilt = None;
        }
        // (Another part of the world framed: the player's pan is let go.)
        let same = self.shot.as_ref().is_some_and(|s| {
            let f = &s.focus;
            f.x == shot.focus.x && f.z == shot.focus.z && f.w == shot.focus.w && f.d == shot.focus.d
        });
        if !same {
            self.pan_x = 0.0;
            self.pan_z = 0.0;
        }
        self.drift = shot.drift.unwrap_or(0.0);
        self.sway = shot.sway.unwrap_or(0.0);
        self.sway_time = 0.0;
        self.fit_goal(&shot);
        let duration = shot.duration.unwrap_or(1.2);
        self.shot = Some(shot);
        self.sway_base = self.goal.alpha;
        self.clamp_pan();
        self.start_glide(if cut { 0.0 } else { duration });
    }

    /// The player's orbit, zoom and pan let go: the camera glides back to the shot as it frames it (`seconds`; 0 cuts).
    pub fn reframe(&mut self, seconds: f64) {
        let Some(shot) = &self.shot else { return };
        self.drift = shot.drift.unwrap_or(0.0);
        self.sway = shot.sway.unwrap_or(0.0);
        self.user_alpha = 0.0;
        self.user_zoom = 1.0;
        self.tilt = None;
        self.pan_x = 0.0;
        self.pan_z = 0.0;
        // (The shot's drift and sway back, from the way the camera faces now.)
        self.sway_time = 0.0;
        self.start_glide(seconds);
    }

    /// Takes on `from`'s shot, pose, glide and the player's turn, zoom, tilt and pan, as if it had been this rig all along
    /// (the TS's one `menuScene` rig across New game's steps; the RS draws step 1–2's land and step 3's town with two).
    /// Its own camera, land, bounds and arrival stay.
    pub fn take_player(&mut self, from: &OverviewCamera) {
        (self.cur, self.from, self.goal) = (from.cur, from.from, from.goal);
        self.shot.clone_from(&from.shot);
        (self.t, self.duration) = (from.t, from.duration);
        (self.drift, self.sway) = (from.drift, from.sway);
        (self.sway_time, self.sway_base) = (from.sway_time, from.sway_base);
        (self.user_alpha, self.user_zoom, self.tilt) = (from.user_alpha, from.user_zoom, from.tilt);
        (self.nearest, self.pan_x, self.pan_z) = (from.nearest, from.pan_x, from.pan_z);
        self.clamp_pan();
    }

    /// Glides to an exact camera pose (the game's view of a lot) and calls back on arrival.
    pub fn glide_to(
        &mut self,
        alpha: f64,
        beta: f64,
        radius: f64,
        x: f64,
        z: f64,
        seconds: f64,
        done: Box<dyn FnOnce()>,
    ) {
        self.shot = None;
        self.drift = 0.0;
        self.sway = 0.0;
        self.user_alpha = 0.0;
        self.user_zoom = 1.0;
        self.tilt = None;
        self.pan_x = 0.0;
        self.pan_z = 0.0;
        self.goal = Pose {
            alpha,
            beta,
            radius,
            tx: x,
            tz: z,
            ox: 0.0,
            oy: 0.0,
        };
        self.on_arrive = Some(done);
        self.start_glide(seconds);
    }

    /// The player's orbit (radians), zoom (a factor) and tilt (radians, more is lower) on top of the shot. The zoom comes
    /// in to the nearest (`set_nearest`) at most; the tilt stays within `TILT_MIN`..`TILT_MAX`. Says by how much the zoom
    /// changed (a factor: 1 where it was already at its limit).
    pub fn nudge(&mut self, d_alpha: f64, zoom: f64, d_beta: f64) -> f64 {
        if d_alpha != 0.0 || d_beta != 0.0 || zoom != 1.0 {
            self.taken();
        }
        self.user_alpha += d_alpha;
        if d_beta != 0.0 {
            self.tilt =
                Some(TILT_MAX.min(TILT_MIN.max(self.tilt.unwrap_or(self.goal.beta) + d_beta)));
        }
        // (Out to the shot's distance over 0.6, and never past `OVERVIEW_FARTHEST`.)
        let out = 1f64.min(0.6f64.max(self.goal.radius / OVERVIEW_FARTHEST));
        let before = self.user_zoom;
        self.user_zoom =
            (2.6f64.max(self.goal.radius / self.nearest)).min(out.max(self.user_zoom * zoom));
        self.user_zoom / before
    }

    /// The player's zoom by `zoom` towards the ground point (`x`, `z`) (the one under the pointer): the camera's target
    /// moves towards it as the camera comes in, so it stays under the pointer.
    pub fn zoom_at(&mut self, x: f64, z: f64, zoom: f64) {
        let k = self.nudge(0.0, zoom, 0.0);
        if k == 1.0 {
            return;
        }
        let (tx, tz) = (self.goal.tx + self.pan_x, self.goal.tz + self.pan_z);
        self.pan((x - tx) * (1.0 - 1.0 / k), (z - tz) * (1.0 - 1.0 / k));
    }

    /// The player's pan: the camera's target moved (`dx`, `dz`) m over the ground, on top of the shot's focus. It stays
    /// over the land (`set_bounds`), or within `PAN_REACH` of the focus without one.
    pub fn pan(&mut self, dx: f64, dz: f64) {
        if dx != 0.0 || dz != 0.0 {
            self.taken();
        }
        self.pan_x += dx;
        self.pan_z += dz;
        self.clamp_pan();
    }

    /// The player's pan along the view: `right` m to the picture's right and `forward` m into it, over the ground.
    pub fn pan_view(&mut self, right: f64, forward: f64) {
        // (The view's right and its way into the picture, flat on the ground: as `fit_goal`'s basis.)
        let (ca, sa) = (libm::cos(self.cur.alpha), libm::sin(self.cur.alpha));
        self.pan(-sa * right - ca * forward, ca * right - sa * forward);
    }

    /// The player moved the camera: the shot's drift and sway stop where they are (until the shot is framed again).
    fn taken(&mut self) {
        if self.drift == 0.0 && self.sway == 0.0 {
            return;
        }
        self.sway_base = self.goal.alpha;
        self.drift = 0.0;
        self.sway = 0.0;
    }

    /// The player's pan pulled in so the target (the shot's, moved by it) stays over the land.
    fn clamp_pan(&mut self) {
        let Some(b) = self.bounds.filter(|_| self.shot.is_some()) else {
            self.pan_x = PAN_REACH.min((-PAN_REACH).max(self.pan_x));
            self.pan_z = PAN_REACH.min((-PAN_REACH).max(self.pan_z));
            return;
        };
        let (tx, tz) = (self.goal.tx, self.goal.tz);
        self.pan_x = self.pan_x.max(0f64.min(b.x0 - tx)).min(0f64.max(b.x1 - tx));
        self.pan_z = self.pan_z.max(0f64.min(b.z0 - tz)).min(0f64.max(b.z1 - tz));
    }

    /// Where the camera's target is now (m), and its distance from it: for a drag over the land (`PlayCanvasRenderer.dragTown`).
    pub fn pose(&self) -> OverviewPose {
        OverviewPose {
            tx: self.cur.tx,
            tz: self.cur.tz,
            radius: self.cur.radius,
        }
    }

    /// Advances and applies the pose.
    pub fn frame(&mut self, dt: f64, aspect: f64) {
        let ground = self.ground.take();
        self.frame_on(dt, aspect, ground.as_deref());
        self.ground = ground;
    }

    /// `frame` over the land's height `ground` (m at x, z; None: flat) lent for this frame in place of `self.ground`.
    pub fn frame_on(&mut self, dt: f64, aspect: f64, ground: Option<&dyn Fn(f64, f64) -> f64>) {
        if (aspect - self.aspect).abs() > 1e-3 {
            self.aspect = aspect;
            self.refit();
        }
        self.sway_base += self.drift * dt;
        if self.sway != 0.0 {
            self.sway_time += dt;
            self.goal.alpha = self.sway_base
                + self.sway * libm::sin((self.sway_time * std::f64::consts::PI * 2.0) / 70.0);
        } else {
            self.goal.alpha = self.sway_base;
        }
        let g = self.goal;
        let zoom = self.user_zoom;
        let ga = g.alpha + self.user_alpha;
        let gb = self.tilt.unwrap_or(g.beta);
        let (gx, gz) = (g.tx + self.pan_x, g.tz + self.pan_z);
        if self.t < self.duration {
            self.t = self.duration.min(self.t + dt);
            let k = ease(self.t / self.duration);
            let f = self.from;
            let c = &mut self.cur;
            c.alpha = f.alpha + angle_delta(f.alpha, ga) * k;
            c.beta = f.beta + (gb - f.beta) * k;
            // Zooms glide in log space (a long pull-back doesn't rush at the start).
            c.radius = libm::exp(
                libm::log(f.radius) + (libm::log(g.radius / zoom) - libm::log(f.radius)) * k,
            );
            c.tx = f.tx + (gx - f.tx) * k;
            c.tz = f.tz + (gz - f.tz) * k;
            c.ox = f.ox + ((g.ox * c.radius) / g.radius - f.ox) * k;
            c.oy = f.oy + ((g.oy * c.radius) / g.radius - f.oy) * k;
            if self.t >= self.duration
                && let Some(done) = self.on_arrive.take()
            {
                done();
            }
        } else {
            // Settled: follow drift and nudges smoothly.
            let k = 1.0 - libm::exp(-dt / 0.25);
            let c = &mut self.cur;
            c.alpha += angle_delta(c.alpha, ga) * k;
            c.beta += (gb - c.beta) * k;
            c.radius += (g.radius / zoom - c.radius) * k;
            c.tx += (gx - c.tx) * k;
            c.tz += (gz - c.tz) * k;
            c.ox += ((g.ox * c.radius) / g.radius - c.ox) * k;
            c.oy += ((g.oy * c.radius) / g.radius - c.oy) * k;
            // Within a hair of the goal: there (a camera that keeps creeping is never still: held frames).
            if (angle_delta(c.alpha, ga)).abs() + (gb - c.beta).abs() < SNAP
                && (g.radius / zoom - c.radius).abs() + (gx - c.tx).abs() + (gz - c.tz).abs()
                    < SNAP * c.radius
            {
                c.alpha = ga;
                c.beta = gb;
                c.radius = g.radius / zoom;
                c.tx = gx;
                c.tz = gz;
                c.ox = (g.ox * c.radius) / g.radius;
                c.oy = (g.oy * c.radius) / g.radius;
            }
        }
        self.apply_on(ground);
    }

    /// Writes the pose into the camera.
    pub fn apply(&mut self) {
        let ground = self.ground.take();
        self.apply_on(ground.as_deref());
        self.ground = ground;
    }

    fn apply_on(&mut self, ground: Option<&dyn Fn(f64, f64) -> f64>) {
        let c = self.cur;
        self.camera.alpha = c.alpha;
        // (Near, the target on the land under it: on a hill the camera would be in it otherwise.)
        let lift = 1f64.min(0f64.max((LIFT_FAR - c.radius) / (LIFT_FAR - LIFT_NEAR)));
        let ty = match ground {
            Some(ground) if lift > 0.0 => ground(c.tx, c.tz) * lift,
            _ => 0.0,
        };
        // Looking from higher up while the camera would be far out past the landscape, or the ring's hills or the land (a
        // mountain) would stand in the way.
        let pose = [c.alpha, c.beta, c.radius, c.tx, ty, c.tz, c.ox, c.oy];
        let mut beta = self.reach_tilt(ground, pose);
        let mut k = 0;
        while k < 30
            && beta > 0.2
            && self.hidden(ground, c.alpha, beta, c.radius, c.tx, ty, c.tz, c.ox, c.oy)
        {
            beta -= 0.04;
            k += 1;
        }
        let cam = &mut self.camera;
        cam.beta = beta;
        cam.radius = c.radius;
        cam.target.x = c.tx;
        cam.target.y = ty;
        cam.target.z = c.tz;
        cam.target_screen_offset.x = c.ox;
        cam.target_screen_offset.y = c.oy;
    }

    /// The tilt (rad from straight down) at most `beta` from which the land (`bounds`, with a landscape round it: `reach`)
    /// keeps `LAND_TALL` of the picture's height, or `LAND_KEEP` of what it has at the shot's own tilt if that is less (a
    /// narrow window's, fitted by its width), and its edge is seen over the landscape's ring (`over_ring`), for the camera
    /// as drawn (moved by the view offset `ox`, `oy`), its target at (`tx`, `ty`, `tz`) `radius` m off along `alpha`: from
    /// far out, a low camera saw the land as a strip behind the ring's hills, and on a mountain place the ring's near
    /// mountains, wholly in the veil, hid half of it below a hard pale line. Eased as the camera zooms or pans (the most
    /// that keeps it so, not steps). The same pose as last asked is answered as it was.
    fn reach_tilt(
        &mut self,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
        [alpha, beta, radius, tx, ty, tz, ox, oy]: [f64; 8],
    ) -> f64 {
        if self.bounds.is_none() || self.reach.is_none() {
            return beta;
        }
        let goal = self.goal.beta;
        let now = [alpha, beta, radius, tx, ty, tz, ox, oy, goal];
        if self.tilt_asked == now {
            return self.tilt_given;
        }
        let least = LAND_TALL
            .min(LAND_KEEP * self.land_tall(alpha, beta.min(goal), radius, tx, tz, ox, oy));
        let keeps = |b: f64| {
            self.land_tall(alpha, b, radius, tx, tz, ox, oy) >= least
                && self.over_ring(ground, alpha, b, radius, tx, ty, tz, ox, oy)
        };
        let mut given = beta;
        if !keeps(beta) {
            // (Further out the lower it looks: the most that keeps it so, to a ten-thousandth of a radian.)
            let (mut lo, mut hi) = (0.0, beta);
            for _ in 0..14 {
                let mid = (lo + hi) / 2.0;
                if keeps(mid) {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            given = lo;
        }
        self.tilt_asked = now;
        self.tilt_given = given;
        given
    }

    /// Whether, from the camera as drawn out past the landscape (`reach`), the land's edge on each side it stands past is
    /// seen over the landscape's ring (outside the land's `bounds`), by `RING_CLEAR` at least: at `RING_POINTS` along each
    /// such side, at the land's height there, against the ring's ground on the way to it from where the way comes into the
    /// landscape (its cut edge, the curtain closing it as high as the ground there) to the land's edge. From there what
    /// stands in the way is the curtain and the ring by it, wholly in the veil: a hard pale line across the land. From
    /// within the landscape it is (the ring's mountains near the eye are as clear as the veil leaves what is near it, and
    /// stand before the land as they are), and without the land's height (`ground`). Allocation-free.
    #[allow(clippy::too_many_arguments)]
    fn over_ring(
        &self,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
        alpha: f64,
        beta: f64,
        radius: f64,
        tx: f64,
        ty: f64,
        tz: f64,
        ox: f64,
        oy: f64,
    ) -> bool {
        let r = self.bounds.expect("bounds");
        let out = self.reach.expect("reach");
        let Some(ground) = ground else {
            return true;
        };
        let [sx, sy, sz] = view_shift(alpha, beta, ox, oy, &mut [0.0; 3]);
        let flat = libm::sin(beta) * radius;
        let (ex, ey, ez) = (
            tx + libm::cos(alpha) * flat + sx,
            ty + libm::cos(beta) * radius + sy,
            tz + libm::sin(alpha) * flat + sz,
        );
        if ex >= out.x0 && ex <= out.x1 && ez >= out.z0 && ez <= out.z1 {
            return true;
        }
        for side in 0..4 {
            // (The sides the eye is past: x0, x1, z0, z1.)
            let along_x = side >= 2;
            let at = match side {
                0 => r.x0,
                1 => r.x1,
                2 => r.z0,
                _ => r.z1,
            };
            let past = match side {
                0 => ex < r.x0,
                1 => ex > r.x1,
                2 => ez < r.z0,
                _ => ez > r.z1,
            };
            if !past {
                continue;
            }
            for k in 0..RING_POINTS {
                let f = k as f64 / (RING_POINTS - 1) as f64;
                let (px, pz) = if along_x {
                    (r.x0 + (r.x1 - r.x0) * f, at)
                } else {
                    (at, r.z0 + (r.z1 - r.z0) * f)
                };
                let (dx, dz) = (px - ex, pz - ez);
                let far = libm::hypot(dx, dz);
                if far < 1.0 {
                    continue;
                }
                // (Where the way to it comes into the landscape, and where it reaches the land: parts of the way.)
                let s0 = 0f64
                    .max(enter(ex, dx, out.x0, out.x1))
                    .max(enter(ez, dz, out.z0, out.z1));
                let s1 = enter(ex, dx, r.x0, r.x1).max(enter(ez, dz, r.z0, r.z1));
                if s1 <= s0 || s1.is_nan() || s0.is_nan() {
                    continue;
                }
                let down = (ground(px, pz) - ey) / far;
                for n in 0..RING_STEPS {
                    let s = s0 + ((s1 - s0) * n as f64) / RING_STEPS as f64;
                    if s > 0.0
                        && (ground(ex + dx * s, ez + dz * s) + RING_CLEAR - ey) / (far * s) > down
                    {
                        return false;
                    }
                }
            }
        }
        true
    }

    /// The share (0..1) of the picture's height the land (`bounds`, at its datum: its corners, the middles of its sides
    /// and its middle) takes from the camera as drawn (moved by the view offset `ox`, `oy`) at `alpha`, `beta`, `radius`
    /// m from (`tx`, `tz`), through its vertical field of view. Allocation-free.
    #[allow(clippy::too_many_arguments)]
    fn land_tall(
        &self,
        alpha: f64,
        beta: f64,
        radius: f64,
        tx: f64,
        tz: f64,
        ox: f64,
        oy: f64,
    ) -> f64 {
        let r = self.bounds.expect("bounds");
        let [sx, sy, sz] = view_shift(alpha, beta, ox, oy, &mut [0.0; 3]);
        let (sa, ca, sb, cb) = (
            libm::sin(alpha),
            libm::cos(alpha),
            libm::sin(beta),
            libm::cos(beta),
        );
        let (ex, ey, ez) = (
            tx + ca * sb * radius + sx,
            cb * radius + sy,
            tz + sa * sb * radius + sz,
        );
        // (The view's way in and up, as `view_shift`'s.)
        let (fx, fy, fz) = (-ca * sb, -cb, -sa * sb);
        let mut rl = libm::hypot(fz, fx);
        if rl == 0.0 {
            rl = 1.0;
        }
        let (rx, rz) = (fz / rl, -fx / rl);
        let (ux, uy, uz) = (fy * rz, fz * rx - fx * rz, -fy * rx);
        let tan_y = libm::tan(self.camera.fov / 2.0);
        let (mut bottom, mut top) = (1.0f64, -1.0f64);
        for i in 0..=2 {
            for j in 0..=2 {
                let (dx, dy, dz) = (
                    r.x0 + ((r.x1 - r.x0) * i as f64) / 2.0 - ex,
                    -ey,
                    r.z0 + ((r.z1 - r.z0) * j as f64) / 2.0 - ez,
                );
                let depth = dx * fx + dy * fy + dz * fz;
                // (Behind the camera: below the picture, as it looks down.)
                let y = if depth > 0.0 {
                    (dx * ux + dy * uy + dz * uz) / (depth * tan_y)
                } else {
                    -1.0
                };
                bottom = bottom.min((-1.0f64).max(y));
                top = top.max(1f64.min(y));
            }
        }
        0f64.max((top - bottom) / 2.0)
    }

    /// Whether the camera at this pose (its target at height `ty`) is in the ground or has the land between it and the
    /// target. It keeps `min(12, radius × 0.35)` m over the land (and, as drawn, moved by the view offset `ox`, `oy`, over
    /// the land under it and that far round it), and the line to the target clear of the treetops (14 m) or by
    /// `radius × 0.35` for its share of the way, the less (so a camera come in close may still look low along a flat
    /// street).
    #[allow(clippy::too_many_arguments)]
    fn hidden(
        &self,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
        alpha: f64,
        beta: f64,
        radius: f64,
        tx: f64,
        ty: f64,
        tz: f64,
        ox: f64,
        oy: f64,
    ) -> bool {
        let Some(ground) = ground else {
            return false;
        };
        let (dx, dy, dz) = (
            libm::cos(alpha) * libm::sin(beta) * radius,
            libm::cos(beta) * radius,
            libm::sin(alpha) * libm::sin(beta) * radius,
        );
        let clear = 12f64.min(radius * 0.35);
        for t in HIDDEN_AT {
            let (x, y, z) = (
                tx + dx * (1.0 - t),
                ty + dy * (1.0 - t),
                tz + dz * (1.0 - t),
            );
            // Clear of the treetops too.
            if y < ground(x, z)
                + if t == 0.0 {
                    clear
                } else {
                    14f64.min(radius * 0.35 * (1.0 - t))
                }
            {
                return true;
            }
        }
        // The camera as it is drawn, moved by the view offset (tens of metres from far out: `view_shift`), over the land
        // under it and `clear` m round it either way: not in the ground, nor down a cutting or a gorge under its sides (as
        // past the land's edge, where a river runs out between the hills).
        let [sx, sy, sz] = view_shift(alpha, beta, ox, oy, &mut [0.0; 3]);
        let (ex, ey, ez) = (tx + dx + sx, ty + dy + sy, tz + dz + sz);
        if ey < ground(ex, ez) {
            return true;
        }
        for [ax, az] in AROUND {
            if ey < ground(ex + ax * clear, ez + az * clear) {
                return true;
            }
        }
        false
    }

    fn start_glide(&mut self, seconds: f64) {
        self.from = self.cur;
        self.t = 0.0;
        self.duration = 0f64.max(seconds);
        if self.duration == 0.0 {
            self.cur = self.goal;
            self.cur.alpha += self.user_alpha;
            self.cur.radius /= self.user_zoom;
            self.cur.tx += self.pan_x;
            self.cur.tz += self.pan_z;
            if let Some(done) = self.on_arrive.take() {
                done();
            }
        }
    }

    /// Goal pose for a shot: the radius and view offset that fit its focus into its frame.
    fn fit_goal(&mut self, shot: &TownShot) {
        let f = &shot.focus;
        let alpha = shot.alpha.unwrap_or(self.cur.alpha);
        let beta = shot.beta.unwrap_or(0.9);
        let (gtx, gtz) = (f.x + f.w / 2.0, f.z + f.d / 2.0);
        let (w, h) = (self.view_w, self.view_h);
        let (fl, ft, fr_, fb) = match &shot.frame {
            Some(fr) => (fr.left, fr.top, fr.right, fr.bottom),
            None => (0.0, 0.0, w, h),
        };
        // Frame in normalised device coordinates.
        let nl = (fl / w) * 2.0 - 1.0;
        let nr = (fr_ / w) * 2.0 - 1.0;
        let nt = 1.0 - (ft / h) * 2.0;
        let nb = 1.0 - (fb / h) * 2.0;
        let ncx = (nl + nr) / 2.0;
        let ncy = (nt + nb) / 2.0;
        let zoom = shot.zoom.unwrap_or(1.0);
        let hx = ((nr - nl) / 2.0) * 0.94 * zoom;
        let hy = ((nt - nb) / 2.0) * 0.94 * zoom;
        let tan_y = libm::tan(self.camera.fov / 2.0);
        let tan_x = tan_y * (w / h);
        // Camera basis (left-handed, as game space is).
        let sa = libm::sin(alpha);
        let ca = libm::cos(alpha);
        let sb = libm::sin(beta);
        let cb = libm::cos(beta);
        let ex = ca * sb;
        let ey = cb;
        let ez = sa * sb;
        // forward = -e; right = normalize(cross(up, forward)); up' = cross(forward, right)
        let mut rl = libm::hypot(ez, ex);
        if rl == 0.0 {
            rl = 1.0;
        }
        let rx = -ez / rl;
        let rz = ex / rl;
        let ux = -ey * rz;
        let uy = -ez * rx + ex * rz;
        let uz = ey * rx;
        let mut corners: Vec<[f64; 3]> = Vec::with_capacity(8);
        for y in [0.0, OVERVIEW_TOWN_HEIGHT] {
            for x in [f.x, f.x + f.w] {
                for z in [f.z, f.z + f.d] {
                    corners.push([x - gtx, y, z - gtz]);
                }
            }
        }
        let project = |r: f64, ox: f64, oy: f64| {
            let (mut min_x, mut max_x, mut min_y, mut max_y) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            for [px, py, pz] in &corners {
                let dx = px - ex * r;
                let dy = py - ey * r;
                let dz = pz - ez * r;
                let depth = -(dx * ex + dy * ey + dz * ez);
                let x = (dx * rx + dz * rz + ox) / (0.1f64.max(depth) * tan_x);
                let y = (dx * ux + dy * uy + dz * uz + oy) / (0.1f64.max(depth) * tan_y);
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
            (min_x, max_x, min_y, max_y)
        };
        let offsets = |r: f64| {
            let mut ox = ncx * r * tan_x;
            let mut oy = ncy * r * tan_y;
            for _ in 0..4 {
                let (min_x, max_x, min_y, max_y) = project(r, ox, oy);
                ox += (ncx - (min_x + max_x) / 2.0) * r * tan_x;
                oy += (ncy - (min_y + max_y) / 2.0) * r * tan_y;
            }
            (ox, oy)
        };
        let fits = |r: f64| {
            let (ox, oy) = offsets(r);
            let (min_x, max_x, min_y, max_y) = project(r, ox, oy);
            (max_x - min_x) / 2.0 <= hx && (max_y - min_y) / 2.0 <= hy
        };
        let mut lo = 4.0;
        let mut hi = OVERVIEW_FARTHEST;
        for _ in 0..28 {
            let mid = (lo + hi) / 2.0;
            if fits(mid) {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        let (gox, goy) = offsets(hi);
        self.goal.alpha = alpha;
        self.goal.beta = beta;
        self.goal.tx = gtx;
        self.goal.tz = gtz;
        self.goal.radius = hi;
        self.goal.ox = gox;
        self.goal.oy = goy;
    }
}

/// A lot of an `AreaWorld` (its box, m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AreaPlot {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// What `area_focus` reads of a world's `meta`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AreaMeta {
    pub areas: Option<Vec<AreaPlot>>,
}

/// What `area_focus` reads of a world (`WorldStructure`).
#[derive(Clone, Debug, PartialEq)]
pub struct AreaWorld {
    pub width: f64,
    pub depth: f64,
    pub storey_depth: Option<f64>,
    pub plots: Vec<AreaPlot>,
    pub meta: Option<AreaMeta>,
}

/// Land kept round an area's lots in its shot (m): the street past the last house, a field.
const AREA_MARGIN: f64 = 16.0;

/// The part of the world an area's shot frames: the lots whose middles lie in its box, with a margin; the box itself
/// while it has none (a village just placed); the whole land for an area the world doesn't have (a bare land).
pub fn area_focus(world: &AreaWorld, area: usize) -> ViewRect {
    let box_ = world
        .meta
        .as_ref()
        .and_then(|m| m.areas.as_ref())
        .and_then(|a| a.get(area));
    let depth = ground_depth(&StoreyLayout {
        depth: world.depth,
        storey_depth: world.storey_depth,
        ..Default::default()
    });
    let Some(b) = box_ else {
        return ViewRect {
            x: 0.0,
            z: 0.0,
            w: world.width,
            d: depth,
        };
    };
    let (mut x0, mut z0, mut x1, mut z1) = (
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    );
    for p in &world.plots {
        let cx = p.x + p.w / 2.0;
        let cz = p.z + p.d / 2.0;
        if cx < b.x || cx > b.x + b.w || cz < b.z || cz > b.z + b.d {
            continue;
        }
        x0 = x0.min(p.x);
        z0 = z0.min(p.z);
        x1 = x1.max(p.x + p.w);
        z1 = z1.max(p.z + p.d);
    }
    if x0 > x1 {
        (x0, z0, x1, z1) = (b.x, b.z, b.x + b.w, b.z + b.d);
    } else {
        (x0, z0, x1, z1) = (
            x0 - AREA_MARGIN,
            z0 - AREA_MARGIN,
            x1 + AREA_MARGIN,
            z1 + AREA_MARGIN,
        );
    }
    // (Within the land.)
    x0 = x0.max(0.0);
    z0 = z0.max(0.0);
    x1 = x1.min(world.width);
    z1 = z1.min(depth);
    ViewRect {
        x: x0,
        z: z0,
        w: 1f64.max(x1 - x0),
        d: 1f64.max(z1 - z0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::lens::LENS;
    use client_base::render_types::ShotFrame;
    use std::f64::consts::PI;

    const W: f64 = 1920.0;
    const H: f64 = 1080.0;
    /// The stage beside a side panel a quarter of the window wide.
    const STAGE: ShotFrame = ShotFrame {
        left: 460.0,
        top: 0.0,
        right: W,
        bottom: H,
    };

    fn close(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    fn target() -> OverviewCameraTarget {
        OverviewCameraTarget {
            alpha: 0.0,
            beta: 0.9,
            radius: 60.0,
            target: Xyz::default(),
            target_screen_offset: Xy::default(),
            fov: LENS.fov,
        }
    }

    fn camera() -> OverviewCamera {
        let mut rig = OverviewCamera::new(target());
        rig.set_viewport(W, H);
        rig.frame(0.0, W / H);
        rig
    }

    /// Where a ground point shows on the window (CSS pixels) through the pose, as `PlayCanvasRenderer`'s camera draws it.
    fn project(pose: &OverviewCameraTarget, x: f64, y: f64, z: f64) -> (f64, f64) {
        let (alpha, beta, radius) = (pose.alpha, pose.beta, pose.radius);
        let e = [
            alpha.cos() * beta.sin(),
            beta.cos(),
            alpha.sin() * beta.sin(),
        ];
        let rl = e[2].hypot(e[0]);
        let r = [-e[2] / rl, 0.0, e[0] / rl];
        let u = [-e[1] * r[2], -e[2] * r[0] + e[0] * r[2], e[1] * r[0]];
        let d = [
            x - pose.target.x - e[0] * radius,
            y - e[1] * radius,
            z - pose.target.z - e[2] * radius,
        ];
        let depth = -(d[0] * e[0] + d[1] * e[1] + d[2] * e[2]);
        let tan_y = (pose.fov / 2.0).tan();
        let tan_x = tan_y * (W / H);
        let nx = (d[0] * r[0] + d[2] * r[2] + pose.target_screen_offset.x) / (depth * tan_x);
        let ny = (d[0] * u[0] + d[1] * u[1] + d[2] * u[2] + pose.target_screen_offset.y)
            / (depth * tan_y);
        (((nx + 1.0) / 2.0) * W, ((1.0 - ny) / 2.0) * H)
    }

    fn whole(size: f64) -> TownShot {
        TownShot {
            focus: ViewRect {
                x: 0.0,
                z: 0.0,
                w: size,
                d: size,
            },
            frame: Some(STAGE),
            alpha: Some(-PI / 2.0),
            beta: Some(0.62),
            zoom: Some(1.0),
            drift: None,
            sway: None,
            duration: Some(0.0),
            minute: None,
        }
    }

    fn settle(rig: &mut OverviewCamera, steps: usize) {
        for _ in 0..steps {
            rig.frame(0.05, W / H);
        }
    }

    fn bounds(x0: f64, z0: f64, x1: f64, z1: f64) -> Option<OverviewBounds> {
        Some(OverviewBounds { x0, z0, x1, z1 })
    }

    #[test]
    fn the_whole_land_fits_the_stage() {
        for size in [640.0, 832.0, 960.0] {
            let mut rig = camera();
            rig.set_shot(whole(size), true);
            rig.frame(0.0, W / H);
            let pose = &rig.camera;
            assert!(pose.radius > OVERVIEW_NEAREST);
            assert!(pose.radius < OVERVIEW_FARTHEST);
            for (x, z) in [(0.0, 0.0), (size, 0.0), (0.0, size), (size, size)] {
                let (sx, sy) = project(pose, x, 0.0, z);
                assert!(sx >= STAGE.left - 1.0);
                assert!(sx <= STAGE.right + 1.0);
                assert!(sy >= STAGE.top - 1.0);
                assert!(sy <= STAGE.bottom + 1.0);
            }
        }
    }

    #[test]
    fn the_players_zoom_goes_out_no_further_than_the_farthest() {
        let mut rig = camera();
        rig.set_shot(whole(960.0), true);
        for _ in 0..40 {
            rig.nudge(0.0, 0.8, 0.0);
        }
        settle(&mut rig, 200);
        assert!(rig.camera.radius <= OVERVIEW_FARTHEST + 1e-6);
    }

    #[test]
    fn another_rig_takes_the_players_camera_on() {
        // (Step 3's town takes the pose step 2's land left: the player's zoom, turn and pan kept, its shot asked again.)
        let mut land = camera();
        land.set_shot(whole(640.0), true);
        land.nudge(0.4, 3.0, 0.1);
        land.pan(40.0, -30.0);
        settle(&mut land, 400);
        let mut town = camera();
        town.set_shot(whole(640.0), true);
        town.take_player(&land);
        town.set_shot(whole(640.0), false);
        settle(&mut town, 400);
        let (a, b) = (&land.camera, &town.camera);
        assert!(
            close(a.radius, b.radius, 3) && close(a.alpha, b.alpha, 3) && close(a.beta, b.beta, 3)
        );
        assert!(close(a.target.x, b.target.x, 3) && close(a.target.z, b.target.z, 3));
    }

    #[test]
    fn the_pan_keeps_the_target_over_the_land() {
        let mut rig = camera();
        rig.set_bounds(bounds(0.0, 0.0, 640.0, 640.0), None);
        rig.set_shot(whole(640.0), true);
        rig.pan(-5000.0, 9000.0);
        settle(&mut rig, 400);
        assert!(close(rig.camera.target.x, 0.0, 3));
        assert!(close(rig.camera.target.z, 640.0, 3));
        rig.pan(200.0, -100.0);
        settle(&mut rig, 400);
        assert!(close(rig.camera.target.x, 200.0, 3));
        assert!(close(rig.camera.target.z, 540.0, 3));
    }

    #[test]
    fn the_pan_is_let_go_by_a_reframe() {
        let mut rig = camera();
        rig.set_bounds(bounds(0.0, 0.0, 960.0, 960.0), None);
        rig.set_shot(whole(960.0), true);
        rig.frame(0.0, W / H);
        let framed = rig.camera.clone();
        rig.pan(150.0, 80.0);
        rig.nudge(0.4, 1.5, 0.0);
        settle(&mut rig, 400);
        assert!(!close(rig.camera.target.x, framed.target.x, 1));
        rig.reframe(0.0);
        rig.frame(0.0, W / H);
        let pose = &rig.camera;
        assert!(close(pose.target.x, framed.target.x, 6));
        assert!(close(pose.target.z, framed.target.z, 6));
        assert!(close(pose.radius, framed.radius, 6));
        assert!(close(pose.alpha, framed.alpha, 6));
    }

    #[test]
    fn the_pan_is_kept_over_a_new_shot_of_the_same_land() {
        let mut rig = camera();
        rig.set_bounds(bounds(0.0, 0.0, 960.0, 960.0), None);
        rig.set_shot(whole(960.0), true);
        rig.pan(300.0, 0.0);
        // (The same focus again: the pan stays.)
        rig.set_shot(
            TownShot {
                beta: Some(0.7),
                ..whole(960.0)
            },
            true,
        );
        rig.frame(0.0, W / H);
        assert!(close(rig.camera.target.x, 780.0, 6));
    }

    fn area_world(plots: Vec<AreaPlot>, areas: Option<Vec<AreaPlot>>) -> AreaWorld {
        AreaWorld {
            width: 960.0,
            depth: 960.0,
            storey_depth: None,
            plots,
            meta: areas.map(|a| AreaMeta { areas: Some(a) }),
        }
    }
    fn ap(x: f64, z: f64, w: f64, d: f64) -> AreaPlot {
        AreaPlot { x, z, w, d }
    }
    const VILLAGE: AreaPlot = AreaPlot {
        x: 600.0,
        z: 100.0,
        w: 200.0,
        d: 160.0,
    };

    #[test]
    fn an_areas_shot_frames_the_lots_in_its_box_with_a_margin() {
        let f = area_focus(
            &area_world(
                vec![
                    ap(640.0, 120.0, 20.0, 30.0),
                    ap(700.0, 180.0, 24.0, 30.0),
                    ap(100.0, 100.0, 20.0, 30.0),
                ],
                Some(vec![ap(0.0, 0.0, 400.0, 400.0), VILLAGE]),
            ),
            1,
        );
        assert_eq!(
            f,
            ViewRect {
                x: 624.0,
                z: 104.0,
                w: 116.0,
                d: 122.0
            }
        );
    }

    #[test]
    fn an_areas_shot_frames_its_box_while_it_has_no_lots() {
        let f = area_focus(
            &area_world(vec![], Some(vec![ap(0.0, 0.0, 400.0, 400.0), VILLAGE])),
            1,
        );
        assert_eq!(
            f,
            ViewRect {
                x: VILLAGE.x,
                z: VILLAGE.z,
                w: VILLAGE.w,
                d: VILLAGE.d
            }
        );
    }

    #[test]
    fn an_areas_shot_frames_the_whole_land_for_a_missing_area() {
        assert_eq!(
            area_focus(&area_world(vec![], None), 0),
            ViewRect {
                x: 0.0,
                z: 0.0,
                w: 960.0,
                d: 960.0
            }
        );
    }

    #[test]
    fn an_areas_shot_stays_within_the_land() {
        let f = area_focus(
            &area_world(
                vec![ap(2.0, 940.0, 20.0, 20.0)],
                Some(vec![ap(0.0, 900.0, 100.0, 60.0)]),
            ),
            0,
        );
        assert_eq!(f.x, 0.0);
        assert_eq!(f.z + f.d, 960.0);
    }

    #[test]
    fn tilts_within_its_limits_and_back_with_a_reframe() {
        let mut rig = camera();
        rig.set_shot(whole(960.0), true);
        rig.nudge(0.0, 1.0, 0.3);
        settle(&mut rig, 400);
        assert!(close(rig.camera.beta, 0.92, 6));
        rig.nudge(0.0, 1.0, 5.0);
        settle(&mut rig, 400);
        assert!(close(rig.camera.beta, TILT_MAX, 6));
        rig.nudge(0.0, 1.0, -9.0);
        settle(&mut rig, 400);
        assert!(close(rig.camera.beta, TILT_MIN, 6));
        rig.reframe(0.0);
        rig.frame(0.0, W / H);
        assert!(close(rig.camera.beta, 0.62, 6));
    }

    #[test]
    fn comes_in_to_10_m_in_the_town_steps_and_50_m_in_the_menus() {
        let mut rig = camera();
        rig.set_shot(whole(960.0), true);
        for _ in 0..80 {
            rig.nudge(0.0, 1.25, 0.0);
        }
        settle(&mut rig, 400);
        assert!(close(rig.camera.radius, OVERVIEW_NEAREST, 3));
        rig.set_nearest(OVERVIEW_CLOSE);
        for _ in 0..80 {
            rig.nudge(0.0, 1.25, 0.0);
        }
        settle(&mut rig, 400);
        assert!(close(rig.camera.radius, OVERVIEW_CLOSE, 3));
        // (Back in the menus: pulled out again to their nearest.)
        rig.set_nearest(OVERVIEW_NEAREST);
        settle(&mut rig, 400);
        assert!(close(rig.camera.radius, OVERVIEW_NEAREST, 3));
    }

    #[test]
    fn keeps_clear_of_the_land_by_a_share_of_its_distance_when_close() {
        let mut rig = camera();
        rig.ground = Some(Box::new(|_, _| 20.0));
        rig.set_nearest(OVERVIEW_CLOSE);
        rig.set_shot(whole(960.0), true);
        for _ in 0..80 {
            rig.nudge(0.0, 1.25, 0.0);
        }
        rig.nudge(0.0, 1.0, 0.55);
        settle(&mut rig, 400);
        // (On the land: the target lifted onto it, the camera 3.5 m over it at most, here 2.2 m.)
        let pose = &rig.camera;
        assert!(close(pose.target.y, 20.0, 6));
        assert!(close(pose.beta, 1.17, 6));
        let eye_y = pose.target.y + pose.beta.cos() * pose.radius;
        assert!(eye_y - 20.0 >= 12f64.min(OVERVIEW_CLOSE * 0.35) - 1e-9);
        // (From far out the target stays at the land's datum, as the shot is framed.)
        rig.reframe(0.0);
        rig.frame(0.0, W / H);
        assert_eq!(rig.camera.target.y, 0.0);
    }

    fn gorge(_x: f64, z: f64) -> f64 {
        if (z - 480.0).abs() < 9.0 { -4.0 } else { 100.0 }
    }

    #[test]
    fn not_down_a_gorge_the_eye_rises_over_the_land_round_it() {
        let mut rig = camera();
        // A slot 18 m wide and 104 m deep along x through high ground (a river's way out past a river valley's edge).
        rig.ground = Some(Box::new(gorge));
        rig.set_shot(whole(960.0), true);
        settle(&mut rig, 400);
        // Looking along it (the eye off along x), low, 300 m out, the target in it.
        let a = rig.camera.alpha;
        rig.nudge(-a, 1.0, TILT_MAX);
        let r = rig.camera.radius;
        rig.nudge(0.0, r / 300.0, 0.0);
        let (tx, tz) = (rig.camera.target.x, rig.camera.target.z);
        rig.pan(480.0 - tx, 480.0 - tz);
        settle(&mut rig, 400);
        let pose = &rig.camera;
        assert!(close(pose.radius, 300.0, 3));
        let flat = pose.beta.sin() * pose.radius;
        let eye = [
            pose.target.x + pose.alpha.cos() * flat,
            pose.target.y + pose.beta.cos() * pose.radius,
            pose.target.z + pose.alpha.sin() * flat,
        ];
        assert!((eye[2] - 480.0).abs() < 9.0);
        // (In the gorge, 65 m up, before: its sides over it on both hands.)
        assert!(eye[1] > 100.0);
        assert!(pose.beta < TILT_MAX);
        // The camera as drawn, moved by the shot's view offset (here tens of metres), over the land round it as well.
        let [sx, sy, sz] = view_shift(
            pose.alpha,
            pose.beta,
            pose.target_screen_offset.x,
            pose.target_screen_offset.y,
            &mut [0.0; 3],
        );
        assert!((sx * sx + sy * sy + sz * sz).sqrt() > 10.0);
        for (ax, az) in [
            (0.0, 0.0),
            (12.0, 0.0),
            (-12.0, 0.0),
            (0.0, 12.0),
            (0.0, -12.0),
        ] {
            assert!(eye[1] + sy >= gorge(eye[0] + sx + ax, eye[2] + sz + az));
        }
    }

    #[test]
    fn from_far_out_tilted_low_the_land_with_a_landscape_stays_more_than_a_strip() {
        let size = 832.0;
        // The share of the window's height the land takes (its corners, the middles of its sides and its middle).
        let tall = |pose: &OverviewCameraTarget| {
            let mut ys = Vec::new();
            for x in [0.0, size / 2.0, size] {
                for z in [0.0, size / 2.0, size] {
                    ys.push(project(pose, x, 0.0, z).1);
                }
            }
            let mx = ys.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
            let mn = ys.iter().cloned().fold(f64::INFINITY, f64::min);
            (H.min(mx) - 0f64.max(mn)) / H
        };
        for alpha in [-PI / 2.0, 0.0, 0.8] {
            let mut rig = camera();
            rig.set_bounds(
                bounds(0.0, 0.0, size, size),
                bounds(-260.0, -260.0, size + 260.0, size + 260.0),
            );
            rig.set_shot(
                TownShot {
                    alpha: Some(alpha),
                    ..whole(size)
                },
                true,
            );
            settle(&mut rig, 400);
            // (The whole land's shot as framed: as it was.)
            assert!(close(rig.camera.beta, 0.62, 6));
            // Tilted as low as it goes, 1,300 m out: no lower than keeps the land 40 % of the picture high.
            let r = rig.camera.radius;
            rig.nudge(0.0, r / 1300.0, TILT_MAX);
            settle(&mut rig, 400);
            assert!(close(rig.camera.radius, 1300.0, 3));
            assert!(rig.camera.beta < 1.25);
            assert!(rig.camera.beta > 0.95);
            assert!(tall(&rig.camera) > LAND_TALL - 0.01);
            assert!(tall(&rig.camera) < LAND_TALL + 0.03);
            // Further out, higher still, the land as tall as it may be from there; nearer, as low as it goes.
            let r = rig.camera.radius;
            rig.nudge(0.0, r / 2100.0, 0.0);
            settle(&mut rig, 400);
            assert!(rig.camera.beta < 1.0);
            assert!(rig.camera.beta > 0.62);
            assert!(tall(&rig.camera) > 0.3);
            let r = rig.camera.radius;
            rig.nudge(0.0, r / 300.0, 0.0);
            settle(&mut rig, 400);
            assert!(close(rig.camera.beta, TILT_MAX, 6));
        }
        // Without a landscape round the land (none given), as low as it goes from anywhere.
        let mut rig = camera();
        rig.set_bounds(bounds(0.0, 0.0, size, size), None);
        rig.set_shot(whole(size), true);
        let r = rig.camera.radius;
        rig.nudge(0.0, r / 1300.0, TILT_MAX);
        settle(&mut rig, 400);
        assert!(close(rig.camera.beta, TILT_MAX, 6));
    }

    const SIZE: f64 = 832.0;
    const REACH: OverviewBounds = OverviewBounds {
        x0: -260.0,
        z0: -260.0,
        x1: SIZE + 260.0,
        z1: SIZE + 260.0,
    };

    /// A mountain place: the land 100 m up at its edge, the ring rising from it to 280 m at the landscape's cut edge.
    fn mountain(x: f64, z: f64) -> f64 {
        let out = (0f64.max(-x).max(x - SIZE)).hypot(0f64.max(-z).max(z - SIZE));
        100.0 + 180.0 * 1f64.min(out / 260.0)
    }

    /// Whether the way from the eye as drawn to (x, z) on the land clears the ring's ground (from the cut edge in).
    fn seen(pose: &OverviewCameraTarget, x: f64, z: f64) -> bool {
        let [sx, sy, sz] = view_shift(
            pose.alpha,
            pose.beta,
            pose.target_screen_offset.x,
            pose.target_screen_offset.y,
            &mut [0.0; 3],
        );
        let flat = pose.beta.sin() * pose.radius;
        let e = [
            pose.target.x + pose.alpha.cos() * flat + sx,
            pose.target.y + pose.beta.cos() * pose.radius + sy,
            pose.target.z + pose.alpha.sin() * flat + sz,
        ];
        let mut s = 0.01;
        while s < 1.0 {
            let (px, pz) = (e[0] + (x - e[0]) * s, e[2] + (z - e[2]) * s);
            let in_land = (0.0..=SIZE).contains(&px) && (0.0..=SIZE).contains(&pz);
            let in_reach = px >= REACH.x0 && px <= REACH.x1 && pz >= REACH.z0 && pz <= REACH.z1;
            if !in_land && in_reach && mountain(px, pz) > e[1] + (mountain(x, z) - e[1]) * s {
                return false;
            }
            s += 0.01;
        }
        true
    }

    #[test]
    fn from_past_the_cut_edge_the_lands_edge_is_seen_over_the_rings_mountains() {
        for alpha in [PI / 2.0, -PI / 2.0, 0.8] {
            for far in [800.0, 1300.0, 2400.0] {
                let mut rig = camera();
                rig.set_bounds(bounds(0.0, 0.0, SIZE, SIZE), Some(REACH));
                rig.ground = Some(Box::new(mountain));
                rig.set_shot(
                    TownShot {
                        alpha: Some(alpha),
                        ..whole(SIZE)
                    },
                    true,
                );
                settle(&mut rig, 400);
                let r = rig.camera.radius;
                rig.nudge(0.0, r / far, TILT_MAX);
                settle(&mut rig, 400);
                let pose = &rig.camera;
                for (x, z) in [
                    (0.0, SIZE),
                    (SIZE / 2.0, SIZE),
                    (SIZE, SIZE),
                    (SIZE / 2.0, 0.0),
                    (SIZE, SIZE / 2.0),
                ] {
                    let flat = pose.beta.sin() * pose.radius;
                    let (ex, ez) = (
                        pose.target.x + pose.alpha.cos() * flat,
                        pose.target.z + pose.alpha.sin() * flat,
                    );
                    // (Only the sides it is past.)
                    let facing = (x == SIZE && ex > SIZE)
                        || (x == 0.0 && ex < 0.0)
                        || (z == SIZE && ez > SIZE)
                        || (z == 0.0 && ez < 0.0);
                    if facing
                        && !(ex >= REACH.x0 && ex <= REACH.x1 && ez >= REACH.z0 && ez <= REACH.z1)
                    {
                        assert!(seen(pose, x, z));
                    }
                }
                assert!(pose.beta > 0.5);
            }
        }
        // From within the landscape (500 m out, the eye over the ring): as tilted as with no ring looked over.
        let near = |with_reach: bool| {
            let mut rig = camera();
            rig.set_bounds(
                bounds(0.0, 0.0, SIZE, SIZE),
                if with_reach { Some(REACH) } else { None },
            );
            rig.ground = Some(Box::new(mountain));
            rig.set_shot(
                TownShot {
                    alpha: Some(PI / 2.0),
                    ..whole(SIZE)
                },
                true,
            );
            settle(&mut rig, 400);
            let r = rig.camera.radius;
            rig.nudge(0.0, r / 500.0, TILT_MAX);
            settle(&mut rig, 400);
            let pose = &rig.camera;
            let flat = pose.beta.sin() * pose.radius;
            assert!(pose.target.z + pose.alpha.sin() * flat < REACH.z1);
            pose.beta
        };
        assert!(close(near(true), near(false), 6));
    }

    #[test]
    fn in_a_narrow_window_the_shot_is_as_framed_and_tilts_lower() {
        let (w, h) = (800.0, 1000.0);
        let mut rig = OverviewCamera::new(target());
        rig.set_viewport(w, h);
        rig.set_bounds(
            bounds(0.0, 0.0, 832.0, 832.0),
            bounds(-260.0, -260.0, 1092.0, 1092.0),
        );
        rig.set_shot(
            TownShot {
                frame: Some(ShotFrame {
                    left: 352.0,
                    top: 20.0,
                    right: 772.0,
                    bottom: 976.0,
                }),
                ..whole(832.0)
            },
            true,
        );
        for _ in 0..400 {
            rig.frame(0.05, w / h);
        }
        // (Kept within 600 m of the land, before: from 2,400 m out, tilted to 0.42, and no lower whatever the player did.)
        assert!(rig.camera.radius > 2000.0);
        assert!(close(rig.camera.beta, 0.62, 6));
        rig.nudge(0.0, 1.0, TILT_MAX);
        for _ in 0..400 {
            rig.frame(0.05, w / h);
        }
        assert!(rig.camera.beta > 0.8);
        assert!(rig.camera.beta < 1.1);
    }

    #[test]
    fn pans_along_the_view() {
        let mut rig = camera();
        rig.set_bounds(bounds(0.0, 0.0, 960.0, 960.0), None);
        rig.set_shot(
            TownShot {
                alpha: Some(0.7),
                ..whole(960.0)
            },
            true,
        );
        rig.nudge(0.0, 3.0, 0.0);
        settle(&mut rig, 400);
        let (cx, cz) = (rig.camera.target.x, rig.camera.target.z);
        let (sx, sy) = project(&rig.camera, cx, 0.0, cz);
        rig.pan_view(40.0, 0.0);
        settle(&mut rig, 400);
        // (The point that was in the middle now shows to the left of it, at the same height.)
        let (ax, ay) = project(&rig.camera, cx, 0.0, cz);
        assert!(ax < sx - 50.0);
        assert!((ay - sy).abs() < 1.0);
        rig.pan_view(-40.0, 40.0);
        settle(&mut rig, 400);
        // (Moved into the picture: the old middle is lower down, about straight below.)
        let (bx, by) = project(&rig.camera, cx, 0.0, cz);
        assert!(by > sy + 50.0);
        assert!((bx - sx).abs() < (by - sy) * 0.2);
    }

    #[test]
    fn a_zoom_towards_a_point_keeps_it_where_it_shows() {
        let mut rig = camera();
        rig.set_bounds(bounds(0.0, 0.0, 960.0, 960.0), None);
        rig.set_shot(whole(960.0), true);
        rig.frame(0.0, W / H);
        let (px, pz) = (700.0, 300.0);
        let (sx, sy) = project(&rig.camera, px, 0.0, pz);
        rig.zoom_at(px, pz, 2.0);
        settle(&mut rig, 400);
        let (ax, ay) = project(&rig.camera, px, 0.0, pz);
        assert!((ax - sx).abs() < 1.0);
        assert!((ay - sy).abs() < 1.0);
    }

    #[test]
    fn its_drift_and_sway_stop_once_the_player_moves_it_and_come_back_with_a_reframe() {
        let mut rig = camera();
        rig.set_shot(
            TownShot {
                drift: Some(0.05),
                sway: Some(0.3),
                ..whole(960.0)
            },
            true,
        );
        settle(&mut rig, 20);
        rig.nudge(0.1, 1.0, 0.0);
        settle(&mut rig, 40);
        let still = rig.camera.alpha;
        settle(&mut rig, 200);
        assert!(close(rig.camera.alpha, still, 6));
        rig.reframe(0.0);
        settle(&mut rig, 200);
        assert!((rig.camera.alpha - still).abs() > 0.05);
    }
}
