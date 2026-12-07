//! Orbit camera motion: a port of web/src/render/shared/orbit.ts (W0-064).

// The TS `attach(element)` (DOM listeners) is not ported: its handlers are the plain methods
// `pointer_down`, `pointer_move`, `pointer_up`, `wheel_event`, `key_event` and `blur`; the caller wires events to them.

/// Leftover motion smaller than this stops.
const EPSILON: f64 = 0.001;
/// The reference frame rate: inertia is given per frame at this rate, whatever the frame rate.
const REFERENCE_FPS: f64 = 60.0;
/// A wheel delta in lines, in pixels (a browser line).
const LINE_PIXELS: f64 = 40.0;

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
    todo!("X-03 clean-room: see clean-room/spec/orbit.md")
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Xy {
    x: f64,
    y: f64,
}

/// The camera's movement: input in pixels becomes a velocity with inertia, the same at any frame rate.
struct Movement {
    rotation_inertia: f64,
    zoom_inertia: f64,
    pan_inertia: f64,
    active_input: bool,
    rotation_accumulated: Xy,
    pan_accumulated: Xy,
    zoom_accumulated: f64,
    rotation_delta: Xy,
    pan_delta: Xy,
    zoom_delta: f64,
    rotation_velocity: Xy,
    pan_velocity: Xy,
    zoom_velocity: f64,
    prev_frame_ms: f64,
    dt_ms: f64,
}

impl Movement {
    fn new() -> Movement {
        Movement {
            rotation_inertia: 0.9,
            zoom_inertia: 0.9,
            pan_inertia: 0.9,
            active_input: false,
            rotation_accumulated: Xy::default(),
            pan_accumulated: Xy::default(),
            zoom_accumulated: 0.0,
            rotation_delta: Xy::default(),
            pan_delta: Xy::default(),
            zoom_delta: 0.0,
            rotation_velocity: Xy::default(),
            pan_velocity: Xy::default(),
            zoom_velocity: 0.0,
            prev_frame_ms: 0.0,
            dt_ms: 0.0,
        }
    }

    /// This frame's deltas from the input since the last (`computeCurrentFrameDeltas`); `dt_ms`: the frame's time (0: unknown).
    fn compute_deltas(&mut self, dt_ms: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    fn reset_rotation(&mut self) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    fn reset_zoom(&mut self) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    fn effective_ms(&self, dt_ms: f64) -> f64 {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    fn velocity(&self, velocity: f64, pixels: f64, inertia: f64) -> f64 {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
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
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
    pub fn set_inertial_alpha_offset(&mut self, value: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
    pub fn inertial_beta_offset(&self) -> f64 {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
    pub fn set_inertial_beta_offset(&mut self, value: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
    pub fn inertial_radius_offset(&self) -> f64 {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
    pub fn set_inertial_radius_offset(&mut self, value: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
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
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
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
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    /// One frame: the held keys' input, then the input's motion, then what is left of earlier
    /// motion, then the limits. `dt_ms`: the frame's time (0: unknown, as the frame before).
    /// `key_scale` scales the keys' nudges (1 at 60 fps; the renderer keeps them as fast at any rate).
    pub fn step(&mut self, dt_ms: f64, key_scale: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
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
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    /// Moves the target by (x, y) in the camera's own axes (right, up); on the ground with `map_panning`.
    fn pan(&mut self, x: f64, y: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    fn wheel(&mut self, delta_y: f64, line_mode: bool) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    /// A wheel event's zoom: a share of the radius, a little less going in than out.
    fn wheel_zoom(&self, wheel_delta: f64, radius: f64) -> f64 {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }

    /// The held keys' input this frame.
    fn check_keys(&mut self, scale: f64) {
        todo!("X-03 clean-room: see clean-room/spec/orbit.md")
    }
}

/// A current-frame delta under `EPSILON` reads as 0.
fn small(delta: f64) -> f64 {
    todo!("X-03 clean-room: see clean-room/spec/orbit.md")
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
}
