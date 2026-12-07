//! Orbit camera motion: drags, the wheel and held keys turn, pan and zoom it, with inertia the same at any frame rate.

// The TS `attach(element)` (DOM listeners) is not ported: its handlers are the plain methods
// `pointer_down`, `pointer_move`, `pointer_up`, `wheel_event`, `key_event` and `blur`; the caller wires events to them.

/// Leftover motion smaller than this stops.
const EPSILON: f64 = 0.001;
/// The reference frame rate: inertia is given per frame at this rate, whatever the frame rate.
const REFERENCE_FPS: f64 = 60.0;
/// A wheel delta in lines, in pixels (a browser line).
const LINE_PIXELS: f64 = 40.0;
/// A glide slower than this (units per ms over its frame) with no new input stops.
const STILL_PER_MS: f64 = 1e-6;

const KEY_UP: [i32; 1] = [38];
const KEY_DOWN: [i32; 1] = [40];
const KEY_LEFT: [i32; 1] = [37];
const KEY_RIGHT: [i32; 1] = [39];
const KEY_ZOOM_IN: [i32; 2] = [187, 107];
const KEY_ZOOM_OUT: [i32; 2] = [189, 109];
const KEY_BACKSLASH: i32 = 220;

fn is_all_keys(key: i32) -> bool {
    KEY_UP.contains(&key)
        || KEY_DOWN.contains(&key)
        || KEY_LEFT.contains(&key)
        || KEY_RIGHT.contains(&key)
        || KEY_ZOOM_IN.contains(&key)
        || KEY_ZOOM_OUT.contains(&key)
        || key == KEY_BACKSLASH
}

/// What a drag or a held key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Interaction {
    Rotate,
    Pan,
    Zoom,
}

/// What a pointer drag does: Ctrl+left pans, left turns, right pans (the usual orbit
/// map), and the middle button turns too: it's how the camera turns while the left button draws walls.
pub fn pointer_interaction(button: i32, ctrl: bool) -> Option<Interaction> {
    if button == 0 {
        return Some(if ctrl {
            Interaction::Pan
        } else {
            Interaction::Rotate
        });
    }
    if button == 1 {
        return Some(Interaction::Rotate);
    }
    if button == 2 {
        Some(Interaction::Pan)
    } else {
        None
    }
}

/// What a held key does: + and - zoom, Ctrl+arrows pan, Alt+arrows zoom, arrows turn.
fn key_interaction(key: i32, ctrl: bool, alt: bool) -> Interaction {
    if KEY_ZOOM_IN.contains(&key) || KEY_ZOOM_OUT.contains(&key) || (!ctrl && alt) {
        Interaction::Zoom
    } else if ctrl {
        Interaction::Pan
    } else {
        Interaction::Rotate
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Xy {
    x: f64,
    y: f64,
}

/// The camera's movement: the input collected between frames becomes a velocity that decays by the inertia per 1/60 s,
/// so a frame at 60 fps moves the input itself, then k, k², ... of it, and any frame rate samples the same curve.
struct Movement {
    rotation_inertia: f64,
    zoom_inertia: f64,
    pan_inertia: f64,
    /// Collected since the last frame.
    rotation_input: Xy,
    pan_input: Xy,
    zoom_input: f64,
    /// Per 1/60 s, at the start of the next frame.
    rotation_velocity: Xy,
    pan_velocity: Xy,
    zoom_velocity: f64,
    /// The last frame's motion.
    rotation_delta: Xy,
    pan_delta: Xy,
    zoom_delta: f64,
    /// The last known frame time (0: none yet).
    dt_ms: f64,
}

impl Movement {
    fn new() -> Movement {
        Movement {
            rotation_inertia: 0.9,
            zoom_inertia: 0.9,
            pan_inertia: 0.9,
            rotation_input: Xy::default(),
            pan_input: Xy::default(),
            zoom_input: 0.0,
            rotation_velocity: Xy::default(),
            pan_velocity: Xy::default(),
            zoom_velocity: 0.0,
            rotation_delta: Xy::default(),
            pan_delta: Xy::default(),
            zoom_delta: 0.0,
            dt_ms: 0.0,
        }
    }

    /// This frame's motion from the input collected and the velocity; `dt_ms`: the frame's time (0: unknown).
    fn compute_deltas(&mut self, dt_ms: f64) {
        let dt = if dt_ms > 0.0 {
            dt_ms
        } else if self.dt_ms > 0.0 {
            self.dt_ms
        } else {
            1000.0 / REFERENCE_FPS
        };
        self.dt_ms = dt;
        let (kr, kz, kp) = (self.rotation_inertia, self.zoom_inertia, self.pan_inertia);
        let axis = |v: &mut f64, input: &mut f64, delta: &mut f64, k: f64| {
            (*v, *delta) = glide(*v, std::mem::take(input), k, dt);
        };
        let r = (
            &mut self.rotation_velocity,
            &mut self.rotation_input,
            &mut self.rotation_delta,
        );
        axis(&mut r.0.x, &mut r.1.x, &mut r.2.x, kr);
        axis(&mut r.0.y, &mut r.1.y, &mut r.2.y, kr);
        let p = (
            &mut self.pan_velocity,
            &mut self.pan_input,
            &mut self.pan_delta,
        );
        axis(&mut p.0.x, &mut p.1.x, &mut p.2.x, kp);
        axis(&mut p.0.y, &mut p.1.y, &mut p.2.y, kp);
        axis(
            &mut self.zoom_velocity,
            &mut self.zoom_input,
            &mut self.zoom_delta,
            kz,
        );
    }

    fn reset_rotation(&mut self) {
        self.rotation_input = Xy::default();
        self.rotation_velocity = Xy::default();
        self.rotation_delta = Xy::default();
    }

    fn reset_zoom(&mut self) {
        self.zoom_input = 0.0;
        self.zoom_velocity = 0.0;
        self.zoom_delta = 0.0;
    }
}

/// One frame of `dt` ms of a glide: velocity `v` (per 1/60 s) with `input` fed in and inertia `k` (per 1/60 s).
/// Returns the velocity after and the frame's motion: `v (1 − k^u) / (1 − k)` over `u` reference frames, the
/// integral of the decaying velocity, so the whole glide comes to `input / (1 − k)` at any frame rate.
fn glide(v: f64, input: f64, k: f64, dt: f64) -> (f64, f64) {
    let u = dt * REFERENCE_FPS / 1000.0;
    let decay = libm::pow(k, u);
    let (v, motion) = if k < 1.0 {
        let v = v + input;
        (v, v * (1.0 - decay) / (1.0 - k))
    } else {
        // (No decay to integrate: the input as a steady velocity, the first frame moving it all.)
        let v = v + input / u;
        (v, v * u)
    };
    if input == 0.0 && (motion / dt).abs() < STILL_PER_MS {
        return (0.0, 0.0);
    }
    (v * decay, motion)
}

/// The orbit's limits: the radius's and the tilt's, each `[min, max]`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct OrbitLimits {
    pub radius: [f64; 2],
    pub beta: [f64; 2],
}

/// The ground rectangle the target stays in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanBounds {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

/// The orbit camera's target in game space.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Target {
    pub x: f64,
    pub y: f64,
    pub z: f64,
}

/// How the orbit changes with its distance (the town view, `townCamera.ts`), each for a camera
/// `radius` m out. An orbit without one is the same at any distance.
pub trait OrbitShape {
    /// The tilt's limits there, into `out`; `limits`: the orbit's own.
    fn beta(&self, radius: f64, limits: [f64; 2], out: &mut [f64; 2]);
    /// How far (m) the pan bounds are drawn in from each edge (never past their middle).
    fn inset(&self, radius: f64) -> f64;
    /// How much faster the wheel zooms.
    fn wheel(&self, radius: f64) -> f64;
    /// How much faster the zoom keys zoom.
    fn key_zoom(&self, radius: f64) -> f64;
}

/// The drag in progress: its pointer, where it was last, and what it does.
struct Drag {
    id: i32,
    x: f64,
    y: f64,
    interaction: Option<Interaction>,
}

/// The orbit camera's pose and controls.
pub struct OrbitControls {
    pub alpha: f64,
    pub beta: f64,
    pub radius: f64,
    pub target: Target,
    pub limits: OrbitLimits,
    /// Pixels of drag per radian (higher: slower).
    pub angular_sensibility_x: f64,
    pub angular_sensibility_y: f64,
    /// Pixels of drag per metre of panning.
    pub panning_sensibility: f64,
    /// The wheel zooms by this share of the radius (0: by `wheel_precision` instead).
    pub wheel_delta_percentage: f64,
    pub wheel_precision: f64,
    /// Panning stays on the ground plane (the target never rises or sinks).
    pub map_panning: bool,
    /// Panning goes as much further per pixel as the camera is further out than this radius (m): the
    /// same drag moves the view as far across the screen at any zoom. None: as far at any radius.
    pub pan_radius: Option<f64>,
    /// The ground rectangle the target stays in (`check_limits`; None: anywhere).
    pub pan_bounds: Option<PanBounds>,
    /// How the limits and the zoom change with the camera's distance (`OrbitShape`; None: the same at any).
    pub shape: Option<Box<dyn OrbitShape>>,
    /// The keys: radians a frame (at 60 fps), and their panning and zooming sensibilities.
    pub key_angular_speed: f64,
    pub key_panning_sensibility: f64,
    pub key_zooming_sensibility: f64,
    /// The mouse buttons that move the camera (`setLeftDragCamera` takes the left one out).
    pub buttons: Vec<i32>,
    /// Input taken (dragging, the wheel, the keys); off: the pose stays wherever it is set.
    pub enabled: bool,
    /// Leftover panning applied and decayed each frame (per frame, not per time).
    pub inertial_panning_x: f64,
    pub inertial_panning_y: f64,

    movement: Movement,
    /// With a `shape`: the tilt and the target as the camera has them of its own (the player's drag, a glide, a pose
    /// set), and as the shape's limits held them last. Far out the limits hold them back; coming in, they give them
    /// back: zooming out of a home and in again ends where it began.
    own_beta: f64,
    held_beta: f64,
    own_target: (f64, f64),
    held_target: (f64, f64),
    beta_at: [f64; 2],
    /// Whether the player has panned or zoomed since `take_moved` last asked.
    moved: bool,
    /// The pose the last frame was drawn with (`pan`).
    view_alpha: f64,
    view_beta: f64,
    inertial_alpha: f64,
    inertial_beta: f64,
    inertial_radius: f64,
    keys: Vec<i32>,
    ctrl_key: bool,
    alt_key: bool,
    drag: Option<Drag>,
}

impl OrbitControls {
    pub fn new(alpha: f64, beta: f64, radius: f64, limits: OrbitLimits) -> OrbitControls {
        OrbitControls {
            alpha,
            beta,
            radius,
            target: Target::default(),
            limits,
            angular_sensibility_x: 1000.0,
            angular_sensibility_y: 1000.0,
            panning_sensibility: 1000.0,
            wheel_delta_percentage: 0.0,
            wheel_precision: 3.0,
            map_panning: false,
            pan_radius: None,
            pan_bounds: None,
            shape: None,
            key_angular_speed: 0.01,
            key_panning_sensibility: 50.0,
            key_zooming_sensibility: 25.0,
            buttons: vec![0, 1, 2],
            enabled: true,
            inertial_panning_x: 0.0,
            inertial_panning_y: 0.0,
            movement: Movement::new(),
            own_beta: 0.0,
            held_beta: f64::NAN,
            own_target: (0.0, 0.0),
            held_target: (f64::NAN, f64::NAN),
            beta_at: [0.0, 0.0],
            moved: false,
            view_alpha: 0.0,
            view_beta: 0.0,
            inertial_alpha: 0.0,
            inertial_beta: 0.0,
            inertial_radius: 0.0,
            keys: Vec::new(),
            ctrl_key: false,
            alt_key: false,
            drag: None,
        }
    }

    /// Turning and zooming inertia (per frame at 60 fps).
    pub fn inertia(&self) -> f64 {
        self.movement.rotation_inertia
    }
    pub fn set_inertia(&mut self, value: f64) {
        self.movement.rotation_inertia = value;
        self.movement.zoom_inertia = value;
    }
    /// Panning's inertia.
    pub fn panning_inertia(&self) -> f64 {
        self.movement.pan_inertia
    }
    pub fn set_panning_inertia(&mut self, value: f64) {
        self.movement.pan_inertia = value;
    }

    /// Turning, zooming and panning that are left over:
    /// setting one to 0 also stops that part of the input's motion
    /// (panning's doesn't: `inertial_panning_x/y` are plain fields).
    pub fn inertial_alpha_offset(&self) -> f64 {
        let m = &self.movement;
        left_over(self.inertial_alpha, m.rotation_input.x, m.rotation_delta.x)
    }
    pub fn set_inertial_alpha_offset(&mut self, value: f64) {
        self.inertial_alpha = value;
        if value == 0.0 {
            self.movement.reset_rotation();
        }
    }
    pub fn inertial_beta_offset(&self) -> f64 {
        let m = &self.movement;
        left_over(self.inertial_beta, m.rotation_input.y, m.rotation_delta.y)
    }
    pub fn set_inertial_beta_offset(&mut self, value: f64) {
        self.inertial_beta = value;
        if value == 0.0 {
            self.movement.reset_rotation();
        }
    }
    pub fn inertial_radius_offset(&self) -> f64 {
        let m = &self.movement;
        left_over(self.inertial_radius, m.zoom_input, m.zoom_delta)
    }
    pub fn set_inertial_radius_offset(&mut self, value: f64) {
        self.inertial_radius = value;
        if value == 0.0 {
            self.movement.reset_zoom();
        }
    }

    /// Whether the player has panned or zoomed (not turned) since this was last asked: a flight under way ends on it.
    pub fn take_moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }

    /// Stops what is left of the player's last turn, zoom and pan.
    pub fn stop_inertia(&mut self) {
        self.set_inertial_alpha_offset(0.0);
        self.set_inertial_beta_offset(0.0);
        self.set_inertial_radius_offset(0.0);
        self.inertial_panning_x = 0.0;
        self.inertial_panning_y = 0.0;
    }

    /// A pointer press (`attach`'s `pointerdown`). Returns whether it began a drag (the caller then captures the
    /// pointer, and for a middle press (button 1) prevents the browser's autoscroll).
    pub fn pointer_down(
        &mut self,
        pointer_id: i32,
        button: i32,
        ctrl: bool,
        x: f64,
        y: f64,
    ) -> bool {
        if !self.enabled || !self.buttons.contains(&button) || self.drag.is_some() {
            return false;
        }
        self.drag = Some(Drag {
            id: pointer_id,
            x,
            y,
            interaction: pointer_interaction(button, ctrl),
        });
        true
    }

    /// A pointer move (`attach`'s `pointermove`).
    pub fn pointer_move(&mut self, pointer_id: i32, x: f64, y: f64) {
        let Some(d) = self.drag.as_mut().filter(|d| d.id == pointer_id) else {
            return;
        };
        let (dx, dy) = (x - d.x, y - d.y);
        (d.x, d.y) = (x, y);
        if !self.enabled {
            return;
        }
        let m = &mut self.movement;
        match d.interaction {
            Some(Interaction::Rotate) => {
                m.rotation_input.x -= dx / self.angular_sensibility_x;
                m.rotation_input.y -= dy / self.angular_sensibility_y;
            }
            Some(Interaction::Pan) if self.panning_sensibility != 0.0 => {
                m.pan_input.x -= dx / self.panning_sensibility;
                m.pan_input.y += dy / self.panning_sensibility;
                self.moved = true;
            }
            _ => {}
        }
    }

    /// A pointer release, cancel or lost capture (`attach`'s `up`). Returns whether it ended the drag (the caller then releases the capture).
    pub fn pointer_up(&mut self, pointer_id: i32) -> bool {
        match &self.drag {
            Some(d) if d.id == pointer_id => {
                self.drag = None;
                true
            }
            _ => false,
        }
    }

    /// The window or element lost focus: no key is held, no drag goes on.
    pub fn blur(&mut self) {
        self.keys.clear();
        self.drag = None;
    }

    /// A wheel event (`attach`'s `wheel`): `delta_y` as the event gives it, `line_mode` for `DOM_DELTA_LINE`.
    pub fn wheel_event(&mut self, delta_y: f64, line_mode: bool) {
        if self.enabled {
            self.wheel(delta_y, line_mode);
        }
    }

    /// A key press (`down`) or release: `key_code` as `KeyboardEvent.keyCode`.
    pub fn key_event(&mut self, key_code: i32, ctrl: bool, alt: bool, meta: bool, down: bool) {
        if meta {
            return;
        }
        if !down {
            self.keys.retain(|&k| k != key_code);
            return;
        }
        self.ctrl_key = ctrl;
        self.alt_key = alt;
        if is_all_keys(key_code) && !self.keys.contains(&key_code) {
            self.keys.push(key_code);
        }
    }

    /// One frame: the held keys' input, then the input's motion, then what is left of earlier
    /// motion, then the limits. `dt_ms`: the frame's time (0: unknown, as the frame before).
    /// `key_scale` scales the keys' nudges (1 at 60 fps; the renderer keeps them as fast at any rate).
    pub fn step(&mut self, dt_ms: f64, key_scale: f64) {
        if self.enabled {
            self.check_keys(key_scale);
        }
        // (A pan goes along the camera's axes as the last frame showed them.)
        (self.view_alpha, self.view_beta) = (self.alpha, self.beta);
        self.movement.compute_deltas(dt_ms);
        let m = &self.movement;
        let (turn, zoom, pan) = (m.rotation_delta, m.zoom_delta, m.pan_delta);
        self.rotate_and_zoom(turn.x, turn.y, zoom);
        self.pan(pan.x, pan.y);
        // What is left of an offset set from outside: per frame, decayed by the inertia.
        let (a, b, r) = (
            self.inertial_alpha,
            self.inertial_beta,
            self.inertial_radius,
        );
        if a != 0.0 || b != 0.0 || r != 0.0 {
            self.rotate_and_zoom(a, b, r);
            let k = self.inertia();
            self.inertial_alpha = small(a * k);
            self.inertial_beta = small(b * k);
            self.inertial_radius = small(r * k);
        }
        let (x, y) = (self.inertial_panning_x, self.inertial_panning_y);
        if x != 0.0 || y != 0.0 {
            self.pan(x, y);
            let k = self.panning_inertia();
            self.inertial_panning_x = small(x * k);
            self.inertial_panning_y = small(y * k);
        }
        self.check_limits();
    }

    /// Keeps beta and the radius within the limits (a radius held at one stops zooming),
    /// and the target within its bounds. With a `shape`, the tilt's limits and the bounds are those for the radius, and
    /// a tilt or target they hold back is kept (`own_beta`, `own_target`) and comes back as they let go.
    pub fn check_limits(&mut self) {
        let OrbitLimits { radius, beta } = self.limits;
        // (The radius first: with a shape, the tilt's limits come from it.)
        if self.radius < radius[0] {
            self.radius = radius[0];
            self.set_inertial_radius_offset(0.0);
        }
        if self.radius > radius[1] {
            self.radius = radius[1];
            self.set_inertial_radius_offset(0.0);
        }
        let has_shape = self.shape.is_some();
        let mut lo = beta[0];
        let mut hi = beta[1];
        if let Some(shape) = &self.shape {
            // (Not where the limits left it: moved since. That is the camera's own tilt now.)
            if self.beta != self.held_beta {
                self.own_beta = self.beta;
            }
            shape.beta(self.radius, beta, &mut self.beta_at);
            lo = self.beta_at[0];
            hi = self.beta_at[1];
            self.beta = self.own_beta;
        }
        if self.beta < lo {
            self.beta = lo;
        }
        if self.beta > hi {
            self.beta = hi;
        }
        // (Without a shape nothing is held: one set later starts from the tilt and the target there are then.)
        self.held_beta = if has_shape { self.beta } else { f64::NAN };
        if let Some(b) = self.pan_bounds {
            let t = self.target;
            let (mut x0, mut z0, mut x1, mut z1) = (b.x0, b.z0, b.x1, b.z1);
            let (mut x, mut z) = (t.x, t.z);
            if let Some(shape) = &self.shape {
                let held = self.held_target;
                if t.x != held.0 || t.z != held.1 {
                    self.own_target = (t.x, t.z);
                }
                x = self.own_target.0;
                z = self.own_target.1;
                let inset = shape.inset(self.radius);
                if inset > 0.0 {
                    let mx = (b.x0 + b.x1) / 2.0;
                    let mz = (b.z0 + b.z1) / 2.0;
                    x0 = (b.x0 + inset).min(mx);
                    z0 = (b.z0 + inset).min(mz);
                    x1 = (b.x1 - inset).max(mx);
                    z1 = (b.z1 - inset).max(mz);
                }
            }
            x = x1.min(x0.max(x));
            z = z1.min(z0.max(z));
            // At the edge: what is left of a pan that way stops.
            if x != t.x || z != t.z {
                self.inertial_panning_x = 0.0;
                self.inertial_panning_y = 0.0;
            }
            self.target.x = x;
            self.target.z = z;
        }
        self.held_target = if has_shape && self.pan_bounds.is_some() {
            (self.target.x, self.target.z)
        } else {
            (f64::NAN, f64::NAN)
        };
    }

    fn rotate_and_zoom(&mut self, alpha: f64, beta: f64, radius: f64) {
        // (Past the pole, upside down, a drag the same way turns the other way round.)
        self.alpha += if self.beta < 0.0 { -alpha } else { alpha };
        self.beta += beta;
        self.radius -= radius;
    }

    /// Moves the target by (x, y) in the camera's own axes (right, up); on the ground with `map_panning`.
    fn pan(&mut self, x: f64, y: f64) {
        if x == 0.0 && y == 0.0 {
            return;
        }
        let scale = match self.pan_radius {
            Some(r) if r != 0.0 => (self.radius / r).max(1.0),
            _ => 1.0,
        };
        let (x, y) = (x * scale, y * scale);
        let (a, b) = (self.view_alpha, self.view_beta);
        let forward = [-(a.cos() * b.sin()), -b.cos(), -(a.sin() * b.sin())];
        // Left-handed look-at: right = up × forward, up = forward × right.
        let mut right = [forward[2], 0.0, -forward[0]];
        let len = right[0].hypot(right[2]);
        let len = if len == 0.0 { 1.0 } else { len };
        right = right.map(|v| v / len);
        let up = [
            forward[1] * right[2] - forward[2] * right[1],
            forward[2] * right[0] - forward[0] * right[2],
            forward[0] * right[1] - forward[1] * right[0],
        ];
        let step = [0, 1, 2].map(|k| x * right[k] + y * up[k]);
        self.target.x += step[0];
        if !self.map_panning {
            self.target.y += step[1];
        }
        self.target.z += step[2];
    }

    fn wheel(&mut self, delta_y: f64, line_mode: bool) {
        let w = -delta_y * if line_mode { LINE_PIXELS } else { 1.0 };
        let zoom = if self.wheel_delta_percentage != 0.0 {
            let mut zoom = self.wheel_zoom(w, self.radius);
            if w > 0.0 {
                // Going in: a share of the radius the zoom under way will leave, so quick notches slow down
                // as the camera closes in instead of overshooting.
                let (mut radius, mut left, k) = (
                    self.radius,
                    self.inertial_radius_offset() + zoom,
                    self.inertia(),
                );
                for _ in 0..20 {
                    if left.abs() < EPSILON || left >= radius {
                        break;
                    }
                    radius -= left;
                    left *= k;
                }
                zoom = self.wheel_zoom(w, radius.max(0.0));
            }
            zoom
        } else {
            w / (self.wheel_precision * LINE_PIXELS)
        };
        if zoom != 0.0 && !zoom.is_nan() {
            self.movement.zoom_input += zoom;
            self.moved = true;
        }
    }

    /// A wheel event's zoom: a share of the radius, a little less going in than out.
    fn wheel_zoom(&self, wheel_delta: f64, radius: f64) -> f64 {
        let p = self.wheel_delta_percentage;
        let faster = self.shape.as_ref().map_or(1.0, |s| s.wheel(radius));
        let zoom = wheel_delta * 0.01 * p * radius * faster;
        // (In a little less than out: a notch in and one out end where they began, not further out.)
        if wheel_delta > 0.0 {
            zoom / (1.0 + p)
        } else {
            zoom * (1.0 + p)
        }
    }

    /// The held keys' input this frame.
    fn check_keys(&mut self, scale: f64) {
        let (mut turn, mut pan, mut zoom) = (Xy::default(), Xy::default(), 0.0);
        for &key in &self.keys {
            if key == KEY_BACKSLASH {
                continue;
            }
            let (left, right) = (KEY_LEFT.contains(&key), KEY_RIGHT.contains(&key));
            let (up, down) = (KEY_UP.contains(&key), KEY_DOWN.contains(&key));
            let way = |a: bool, b: bool| f64::from(u8::from(b)) - f64::from(u8::from(a));
            match key_interaction(key, self.ctrl_key, self.alt_key) {
                Interaction::Rotate => {
                    turn.x += way(left, right);
                    turn.y += way(up, down);
                }
                Interaction::Pan => {
                    pan.x += way(left, right);
                    pan.y += way(down, up);
                }
                Interaction::Zoom => {
                    zoom += way(
                        down || KEY_ZOOM_OUT.contains(&key),
                        up || KEY_ZOOM_IN.contains(&key),
                    );
                }
            }
        }
        let m = &mut self.movement;
        // (Diagonals no faster.)
        let len = turn.x.hypot(turn.y);
        if len > 0.0 {
            let k = self.key_angular_speed * scale / len;
            m.rotation_input.x += turn.x * k;
            m.rotation_input.y += turn.y * k;
        }
        let len = pan.x.hypot(pan.y);
        if len > 0.0 {
            let k = scale / self.key_panning_sensibility / len;
            m.pan_input.x += pan.x * k;
            m.pan_input.y += pan.y * k;
            self.moved = true;
        }
        if zoom != 0.0 {
            let faster = self.shape.as_ref().map_or(1.0, |s| s.key_zoom(self.radius));
            m.zoom_input += zoom * scale / self.key_zooming_sensibility * faster;
            self.moved = true;
        }
    }
}

/// A delta or an offset under `EPSILON` is 0.
fn small(delta: f64) -> f64 {
    if delta.abs() < EPSILON { 0.0 } else { delta }
}

/// What is left of an axis's motion: an offset set from outside, else the input not yet taken, else the last frame's.
fn left_over(offset: f64, input: f64, delta: f64) -> f64 {
    if offset != 0.0 {
        offset
    } else if input != 0.0 {
        input
    } else {
        small(delta)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_middle_button_turns_the_camera_as_while_the_left_draws_walls_the_right_pans() {
        assert_eq!(pointer_interaction(1, false), Some(Interaction::Rotate));
        assert_eq!(pointer_interaction(0, false), Some(Interaction::Rotate));
        assert_eq!(pointer_interaction(0, true), Some(Interaction::Pan));
        assert_eq!(pointer_interaction(2, false), Some(Interaction::Pan));
        assert_eq!(pointer_interaction(3, false), None);
    }

    #[test]
    fn the_target_stays_on_the_land_the_town_and_60_m_round_it() {
        use crate::focus::{PanWorld, pan_bounds};
        let mut o = OrbitControls::new(
            0.0,
            1.0,
            30.0,
            OrbitLimits {
                radius: [6.0, 95.0],
                beta: [0.3, 1.35],
            },
        );
        let b = pan_bounds(&PanWorld {
            width: 200.0,
            depth: 600.0,
            storey_depth: Some(150.0),
            world_size: None,
        });
        o.pan_bounds = Some(PanBounds {
            x0: b.x0,
            z0: b.z0,
            x1: b.x1,
            z1: b.z1,
        });
        o.target.x = -500.0;
        o.target.z = 900.0;
        o.check_limits();
        assert_eq!([o.target.x, o.target.z], [-60.0, 210.0]);
    }

    // (townCamera's OrbitControls cases are in town_camera.rs; the big world's panBounds in focus.rs.)

    const F: f64 = 1000.0 / 60.0;

    fn default() -> OrbitControls {
        OrbitControls::new(
            0.0,
            1.0,
            30.0,
            OrbitLimits {
                radius: [2.0, 400.0],
                beta: [0.1, 1.5],
            },
        )
    }

    fn game() -> OrbitControls {
        let mut o = default();
        o.wheel_delta_percentage = 0.012;
        o.panning_sensibility = 90.0;
        o.map_panning = true;
        o.pan_radius = Some(24.0);
        o.set_inertia(0.82);
        o.set_panning_inertia(0.82);
        o
    }

    fn drag(o: &mut OrbitControls, button: i32, ctrl: bool, dx: f64, dy: f64) {
        o.pointer_down(1, button, ctrl, 0.0, 0.0);
        o.pointer_move(1, dx, dy);
        o.pointer_up(1);
    }

    fn steps(o: &mut OrbitControls, n: usize, dt: f64) {
        (0..n).for_each(|_| o.step(dt, 1.0));
    }

    #[track_caller]
    fn near(got: f64, want: f64) {
        assert!(
            (got - want).abs() < 2e-9 * want.abs().max(1.0),
            "{got} vs {want}"
        );
    }

    #[test]
    fn a_turn_glides_the_same_at_any_frame_rate() {
        // (frame time, [(frames, alpha, beta)])
        type Frames = &'static [(usize, f64, f64)];
        let cases: [(f64, Frames); 3] = [
            (
                F,
                &[
                    (1, -0.1, 0.95),
                    (2, -0.19, 0.905),
                    (3, -0.271, 0.8645),
                    (6, -0.468559, 0.7657205),
                    (30, -0.957608842, 0.521195579),
                    (400, -0.999840732, 0.500166495),
                ],
            ),
            (
                2.0 * F,
                &[
                    (1, -0.19, 0.905),
                    (2, -0.3439, 0.82805),
                    (3, -0.468559, 0.7657205),
                    (15, -0.957608842, 0.521195579),
                    (400, -0.999856659, 0.500166495),
                ],
            ),
            (
                F / 2.0,
                &[
                    (1, -0.051316702, 0.974341649),
                    (2, -0.1, 0.95),
                    (3, -0.146185032, 0.926907484),
                    (12, -0.468559, 0.7657205),
                    (60, -0.957608842, 0.521195579),
                ],
            ),
        ];
        for (dt, frames) in cases {
            let mut o = default();
            drag(&mut o, 0, false, 100.0, 50.0);
            let mut done = 0;
            for &(n, alpha, beta) in frames {
                steps(&mut o, n - done, dt);
                done = n;
                near(o.alpha, alpha);
                near(o.beta, beta);
            }
        }
        let mut o = default();
        drag(&mut o, 0, false, 100.0, 50.0);
        steps(&mut o, 800, F / 2.0);
        assert!((o.beta - 0.500157951).abs() < 1e-9);

        for (dt, a1, b1, a2, b2, b) in [
            (F, -0.1, 0.95, -0.182, 0.909, 0.722303518),
            (2.0 * F, -0.182, 0.909, -0.3043768, 0.8478116, 0.722321363),
        ] {
            let mut o = game();
            drag(&mut o, 0, false, 100.0, 50.0);
            o.step(dt, 1.0);
            near(o.alpha, a1);
            near(o.beta, b1);
            o.step(dt, 1.0);
            near(o.alpha, a2);
            near(o.beta, b2);
            steps(&mut o, 198, dt);
            near(o.alpha, -0.555465908);
            near(o.beta, b);
        }
    }

    #[test]
    fn a_drag_held_on_upside_down_against_a_limit_or_at_an_unknown_rate() {
        let mut o = game();
        o.pointer_down(1, 0, false, 0.0, 0.0);
        for (f, want) in [(1, -0.02), (2, -0.0564), (3, -0.106248)] {
            o.pointer_move(1, 20.0 * f as f64, 0.0);
            o.step(F, 1.0);
            near(o.alpha, want);
        }
        o.pointer_up(1);
        steps(&mut o, 300, F);
        near(o.alpha, -0.333252285);
        near(o.beta, 1.0);

        let mut o = default();
        o.limits.beta = [-1.5, 1.5];
        o.beta = -0.5;
        drag(&mut o, 0, false, 100.0, 0.0);
        steps(&mut o, 400, F);
        near(o.alpha, 0.999840732);
        near(o.beta, -0.5);

        let mut o = game();
        drag(&mut o, 0, false, 0.0, -2000.0);
        steps(&mut o, 400, F);
        near(o.beta, 1.5);

        let mut o = game();
        drag(&mut o, 0, false, 100.0, 0.0);
        o.step(0.0, 1.0);
        near(o.alpha, -0.1);
        steps(&mut o, 400, 0.0);
        near(o.alpha, -0.555465908);
    }

    #[test]
    fn a_pan_goes_along_the_ground_further_the_further_out() {
        let at = |o: &OrbitControls| [o.target.x, o.target.y, o.target.z];
        for (radius, first, settled) in [(30.0, -1.25, -6.944340879), (12.0, -1.0, -5.555472704)] {
            let mut o = game();
            o.radius = radius;
            drag(&mut o, 2, false, 90.0, 0.0);
            o.step(F, 1.0);
            assert_eq!(at(&o)[..2], [0.0, 0.0]);
            near(o.target.z, first);
            steps(&mut o, 400, F);
            near(o.target.z, settled);
            assert!(o.take_moved());
        }
        for (radius, x, z) in [
            (30.0, -2.869721073, -2.417132715),
            (12.0, -2.295776858, -1.933706172),
        ] {
            let mut o = game();
            (o.radius, o.alpha) = (radius, 0.7);
            drag(&mut o, 0, true, 0.0, 90.0);
            steps(&mut o, 400, F);
            near(o.target.x, x);
            assert_eq!(o.target.y, 0.0);
            near(o.target.z, z);
        }
        let mut o = default();
        o.alpha = 0.7;
        drag(&mut o, 2, false, 50.0, 100.0);
        steps(&mut o, 400, F);
        for (got, want) in at(&o)
            .into_iter()
            .zip([-0.091178596, 0.841336965, -0.730310617])
        {
            near(got, want);
        }
        let mut o = game();
        o.inertial_panning_x = 0.5;
        steps(&mut o, 400, F);
        near(o.target.z, 3.466159736);
    }

    #[test]
    fn the_wheel_zooms_by_a_share_of_the_radius_slowing_on_the_way_in() {
        for (delta, lines, first, settled) in [
            (100.0, false, 30.36432, 32.023918583),
            (-100.0, false, 29.667260261, 28.151536578),
            (3.0, true, 30.437184, 32.428719885),
            (-3.0, true, 29.606230270, 27.812478389),
        ] {
            let mut o = game();
            o.wheel_event(delta, lines);
            o.step(F, 1.0);
            near(o.radius, first);
            steps(&mut o, 400, F);
            near(o.radius, settled);
        }
        let mut o = game();
        o.wheel_event(-100.0, false);
        steps(&mut o, 400, 2.0 * F);
        near(o.radius, 28.151536578);
        for (delta, settled) in [(100.0, 38.333171973), (-100.0, 21.666828027)] {
            let mut o = default();
            o.wheel_event(delta, false);
            steps(&mut o, 400, F);
            near(o.radius, settled);
        }
        let mut o = game();
        o.radius = 3.0;
        o.wheel_event(-1000.0, false);
        steps(&mut o, 400, F);
        near(o.radius, 2.301112708);
    }

    #[test]
    fn held_keys_turn_pan_and_zoom() {
        type Read = fn(&OrbitControls) -> f64;
        let alpha: Read = |o| o.alpha;
        let beta: Read = |o| o.beta;
        let z: Read = |o| o.target.z;
        let x: Read = |o| o.target.x;
        let radius: Read = |o| o.radius;
        for (key, ctrl, alt, read, held, settled) in [
            (37, false, false, alpha, -0.337255366, -0.555477643),
            (38, false, false, beta, 0.662744634, 0.444522357),
            (37, true, false, z, -0.843138415, -1.388781492),
            (38, true, false, x, -0.455549630, -0.750361843),
            (38, false, true, radius, 28.650978536, 27.777855468),
            (187, false, false, radius, 28.650978536, 27.777855468),
            (189, false, false, radius, 31.349021464, 32.222144532),
        ] {
            let mut o = game();
            o.key_event(key, ctrl, alt, false, true);
            steps(&mut o, 10, F);
            o.key_event(key, ctrl, alt, false, false);
            near(read(&o), held);
            steps(&mut o, 400, F);
            near(read(&o), settled);
        }
        let mut o = game();
        o.key_event(37, false, false, false, true);
        o.key_event(38, false, false, false, true);
        steps(&mut o, 10, F);
        o.blur();
        steps(&mut o, 400, F);
        near(o.alpha, -0.392755166);
        near(o.beta, 0.607244834);

        let mut o = game();
        o.key_event(37, false, false, false, true);
        (0..5).for_each(|_| o.step(2.0 * F, 2.0));
        o.key_event(37, false, false, false, false);
        steps(&mut o, 400, 2.0 * F);
        near(o.alpha, -0.555485349);

        let mut o = game();
        o.key_event(37, false, false, true, true);
        steps(&mut o, 10, F);
        assert_eq!((o.alpha, o.beta, o.radius), (0.0, 1.0, 30.0));
    }

    #[test]
    fn offsets_set_from_outside_and_what_is_left() {
        let mut o = default();
        o.set_inertial_alpha_offset(0.1);
        o.set_inertial_radius_offset(1.0);
        o.step(F, 1.0);
        near(o.alpha, 0.1);
        near(o.radius, 29.0);
        near(o.inertial_alpha_offset(), 0.09);
        near(o.inertial_radius_offset(), 0.9);
        steps(&mut o, 400, F);
        near(o.alpha, 0.990302263);
        near(o.radius, 20.00955005);

        let mut o = default();
        o.radius = 2.5;
        o.wheel_event(-1000.0, false);
        o.step(F, 1.0);
        assert_eq!(o.radius, 2.0);
        assert_eq!(o.inertial_radius_offset(), 0.0);

        let mut o = game();
        drag(&mut o, 0, false, 100.0, 0.0);
        near(o.inertial_alpha_offset(), -0.1);
        o.step(F, 1.0);
        near(o.inertial_alpha_offset(), -0.1);
        steps(&mut o, 30, F);
        assert_eq!(o.inertial_alpha_offset(), 0.0);
        assert!(!o.take_moved());
    }
}
