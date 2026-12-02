//! The live stages: the household creator's (`render/preview/stage.ts`: the studio's row 0) and the colour studio's
//! (`itemStage.ts`: one item), each drawn into a texture of its host's size that the interface shows, and only
//! while something moves ("restless": 2 frames after any change; at rest the GPU is the game's). The interface
//! hands its input over as plain numbers (pointer, wheel, keys); the controllers keep today's feel.
//!
//! A turntable (the catalog's detail pane) is the item stage at its starting tilt, its turn stepped by the drag in
//! 24 steps as today's 24 frames were: drawn when it turns, not 24 pictures ahead.

use super::coverage::Shade;
use super::items::{self, ItemStudio};
use super::studio::Studio;
use crate::device::Gpu;
use crate::frame::Frame;
use crate::lot::Camera;

/// A stage's picture: a texture of its host's size (device pixels, at most 2 a CSS pixel).
pub struct Target {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
}

impl Target {
    /// `target` at `size`, made again when the size changed.
    pub fn sized(target: &mut Option<Target>, gpu: &Gpu, size: (u32, u32)) {
        let size = (size.0.max(1), size.1.max(1));
        if target
            .as_ref()
            .is_some_and(|t| (t.texture.width(), t.texture.height()) == size)
        {
            return;
        }
        let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("stage"),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: gpu.format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&Default::default());
        *target = Some(Target { texture, view });
    }
}

/// Drawing pixels a CSS pixel, at most.
pub const MAX_RATIO: f64 = 2.0;

/// A host's size in device pixels (`ratio` capped at `MAX_RATIO`).
fn pixels(width: f64, height: f64, ratio: f64) -> (u32, u32) {
    let r = ratio.min(MAX_RATIO);
    (
        (width * r).round().max(1.0) as u32,
        (height * r).round().max(1.0) as u32,
    )
}

/// A drag in progress: its pointer, where it was and when (ms).
#[derive(Clone, Copy, Debug)]
struct Drag {
    id: i32,
    x: f64,
    y: f64,
    t: f64,
}

/// A turn with momentum after a drag: eased towards its target, the velocity decaying at 3.5/s, kept within
/// ±5 rad/s, none after a pause over 80 ms.
#[derive(Clone, Copy, Debug)]
struct Turn {
    now: f64,
    target: f64,
    vel: f64,
}

impl Turn {
    fn new(at: f64) -> Turn {
        Turn {
            now: at,
            target: at,
            vel: 0.0,
        }
    }

    fn step(&mut self, dt: f64, dragging: bool) {
        if !dragging && self.vel.abs() > 1e-3 {
            self.target += self.vel * dt;
            self.vel *= (-dt * 3.5).exp();
        }
        self.now += (self.target - self.now) * (1.0 - (-dt * 16.0).exp());
    }

    fn dragged(&mut self, turn: f64, dts: f64) {
        self.target += turn;
        self.vel = self.vel * 0.5 + (turn / dts) * 0.5;
    }

    fn released(&mut self, paused: bool) {
        if paused {
            self.vel = 0.0;
        }
        self.vel = self.vel.clamp(-5.0, 5.0);
    }

    fn moving(&self) -> bool {
        (self.target - self.now).abs() > 1e-4 || self.vel.abs() > 1e-3
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The creator's stage.

pub const STAGE_FOV: f64 = 0.46;
/// Share of the picture's height kept clear at the bottom (name and trait chips).
const BOTTOM_UI: f64 = 0.23;
/// Starting turn: a touch of three-quarter view.
const START_YAW: f64 = -0.32;

/// The creator stage's controller (`StageController`): the resident (the studio's row 0) turns before a fixed
/// camera and studio lights; the camera frames anything from the full body (0) to the face (1).
/// Not here yet: the reactions (`reactions.ts`) and lip sync (`speak`), which drive the row's stage direction.
pub struct CreatorStage {
    turn: Turn,
    zoom: f64,
    zoom_target: f64,
    head_top: f64,
    last: Option<f64>,
    drag: Option<Drag>,
    pub eye: [f64; 3],
    pub target: [f64; 3],
    restless: u32,
    /// The picture (device pixels).
    pub size: (u32, u32),
    pub picture: Option<Target>,
}

impl Default for CreatorStage {
    fn default() -> Self {
        CreatorStage {
            turn: Turn::new(START_YAW),
            zoom: 0.0,
            zoom_target: 0.0,
            head_top: 1.75,
            last: None,
            drag: None,
            eye: [0.0, 1.6, 3.0],
            target: [0.0; 3],
            restless: 2,
            size: (1, 1),
            picture: None,
        }
    }
}

impl CreatorStage {
    /// The studio's row the stage shows.
    pub const ROW: usize = 0;

    /// The host's size in CSS pixels at `ratio` device pixels each (capped at `MAX_RATIO`).
    pub fn resize(&mut self, width: f64, height: f64, ratio: f64) {
        let size = pixels(width, height, ratio);
        if size != self.size {
            self.size = size;
            self.restless = 2;
        }
    }

    pub fn zoom_to(&mut self, zoom: f64) {
        self.zoom_target = zoom.clamp(0.0, 1.0);
        self.restless = 2;
    }

    pub fn zoom_target(&self) -> f64 {
        self.zoom_target
    }

    /// The look changed, or anything else drawn: the stage draws again.
    pub fn touch(&mut self) {
        self.restless = 2;
    }

    pub fn pointer_down(&mut self, id: i32, x: f64, t: f64) {
        self.drag = Some(Drag { id, x, y: 0.0, t });
        self.turn.vel = 0.0;
    }

    pub fn pointer_move(&mut self, id: i32, x: f64, t: f64) {
        let Some(d) = self.drag.as_mut().filter(|d| d.id == id) else {
            return;
        };
        let dts = (t - d.t).max(1.0) / 1000.0;
        self.turn.dragged(-(x - d.x) * 0.011, dts);
        (d.x, d.t) = (x, t);
        self.restless = 2;
    }

    pub fn pointer_up(&mut self, id: i32, t: f64) {
        if let Some(d) = self.drag.filter(|d| d.id == id) {
            // A drag that ended with a pause keeps no momentum.
            self.turn.released(t - d.t > 80.0);
            self.drag = None;
        }
    }

    /// A wheel step (`delta_mode` 1: lines).
    pub fn wheel(&mut self, delta_y: f64, delta_mode: u32) {
        let step = if delta_mode == 1 {
            delta_y * 16.0
        } else {
            delta_y
        };
        self.zoom_to(self.zoom_target - step * 0.0016);
    }

    pub fn double(&mut self) {
        self.zoom_to(if self.zoom_target > 0.5 { 0.0 } else { 1.0 });
    }

    /// A key (`KeyboardEvent.key`); whether the stage took it.
    pub fn key(&mut self, key: &str) -> bool {
        match key {
            "ArrowLeft" => self.turn.target += 0.35,
            "ArrowRight" => self.turn.target -= 0.35,
            "+" | "=" => self.zoom_to(self.zoom_target + 0.25),
            "-" => self.zoom_to(self.zoom_target - 0.25),
            _ => return false,
        }
        self.restless = 2;
        true
    }

    /// Before posing, at `now` (ms): the resident's turn (row 0's yaw) and the camera, framed for `head_top` (row
    /// 0's, when drawn). Whether the stage draws this frame.
    pub fn direct(&mut self, now: f64, head_top: Option<f64>) -> (f64, bool) {
        let t = now / 1000.0;
        let dt = self.last.map_or(0.0, |l| (t - l).min(0.1));
        self.last = Some(t);
        self.turn.step(dt, self.drag.is_some());
        self.zoom += (self.zoom_target - self.zoom) * (1.0 - (-dt * 6.0).exp());
        if self.turn.moving() || (self.zoom_target - self.zoom).abs() > 1e-4 {
            self.restless = 2;
        }
        if let Some(top) = head_top {
            // (As quickly at any frame rate: about a fifth of the way per 60th of a second.)
            self.head_top += (top - self.head_top) * (1.0 - (-dt * 12.0).exp());
        }
        self.frame();
        let draws = self.restless > 0;
        self.restless = self.restless.saturating_sub(1);
        (self.turn.now, draws)
    }

    /// Framing (`StageController.frame`): the full body above the name card, or the face; in between, the target
    /// and the distance blend (the distance in log space, so zooming feels even).
    fn frame(&mut self) {
        let top = self.head_top + 0.06;
        let aspect = f64::from(self.size.0) / f64::from(self.size.1.max(1));
        let tan = (STAGE_FOV / 2.0).tan();
        let body_lo = -0.04;
        let body_span = 1.0 - BOTTOM_UI - 0.04;
        let body_h = ((top - body_lo) / body_span).max(1.05 / aspect);
        let body_y = body_lo - BOTTOM_UI * body_h + body_h / 2.0;
        let face_h = (0.32 / aspect).max(0.5);
        let face_y = top - 0.176 - face_h * 0.06;
        let z = self.zoom * self.zoom * (3.0 - 2.0 * self.zoom);
        let h = (body_h.ln() + (face_h.ln() - body_h.ln()) * z).exp();
        let y = body_y + (face_y - body_y) * z;
        let dist = h / 2.0 / tan;
        // Looking down a little at the body (the floor reads as a stage), level with the face.
        let lift = dist * (0.11 * (1.0 - z) + 0.05 * z);
        self.eye = [0.0, y + lift, dist];
        self.target = [0.0, y, 0.0];
    }

    /// The residents' view of the stage's camera (`Studio::viewer`): its eye, the picture's height, its field of view.
    pub fn viewer(&self) -> [f32; 5] {
        let [x, y, z] = self.eye.map(|v| v as f32);
        [x, y, z, self.size.1 as f32, STAGE_FOV as f32]
    }

    pub fn camera(&self) -> Camera {
        Camera {
            eye: self.eye.map(|v| v as f32),
            target: self.target.map(|v| v as f32),
            fov: STAGE_FOV as f32,
            // Portrait residents stand 40 m and more to the side: out of view (far 30 m).
            near: 0.1,
            far: 30.0,
        }
    }

    /// The floor under the stage's resident (`Studio.makeShadows`), each composited under what is there: its blob
    /// (`blob`: where it stands), its shade falling away from the key light, the frosted disc 1.5 m across with its
    /// rim.
    pub fn shades(&self, size: (u32, u32), blob: Option<[f32; 2]>) -> Vec<Shade> {
        let camera = self.camera();
        let square = |sx: f32, sz: f32, turn: f32, x: f32, y: f32, z: f32| {
            let (s, c) = turn.sin_cos();
            [
                c * sx,
                0.0,
                -s * sx,
                0.0,
                0.0,
                1.0,
                0.0,
                0.0,
                s * sz,
                0.0,
                c * sz,
                0.0,
                x,
                y,
                z,
                1.0,
            ]
        };
        let mut out = Vec::new();
        if let Some([x, z]) = blob {
            out.push(Shade::soft(
                items::clip_of(&camera, size, &square(0.9, 0.9, 0.0, x, 0.006, z)),
                [0.6, 0.32, 0.0, 0.5],
            ));
        }
        out.push(Shade::soft(
            items::clip_of(&camera, size, &square(0.95, 1.5, -0.65, -0.22, 0.004, -0.3)),
            [0.24, 0.12, 0.0, 0.5],
        ));
        out.push(Shade {
            clip: items::clip_of(&camera, size, &square(1.5, 1.5, 0.0, 0.0, 0.002, 0.0)),
            colour: [0.97, 0.96, 0.94, 0.0],
            stops: [0.42, 0.5, 0.62, 0.82],
            // (The canvas' disc: radius n/2 − 3 of n/2, its 3 px stroke at 0.95.)
            rim: [125.0 / 128.0, 3.0 / 128.0, 0.95, 0.0],
        });
        out
    }

    /// The stage drawn into its picture (row 0 of `studio`, posed this frame), when `direct` said so.
    pub fn draw(&mut self, frame: &mut Frame, studio: &mut Studio) {
        Target::sized(&mut self.picture, frame.gpu, self.size);
        let picture = self.picture.as_ref().expect("made");
        studio.draw(frame, &picture.view, &self.camera(), self.size);
        let shades = self.shades(self.size, Some([0.0, 0.0]));
        studio.cover_with(frame, &picture.view, &shades);
        frame.flush();
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The colour studio's stage and the turntables.

const ITEM_FOV: f64 = 0.5;
const ITEM_START_YAW: f64 = -0.62;
const ITEM_START_PITCH: f64 = 0.42;
const MIN_PITCH: f64 = 0.02;
const MAX_PITCH: f64 = 1.25;
const MIN_ZOOM: f64 = 0.4;
const MAX_ZOOM: f64 = 1.5;
/// A turntable's steps a turn (today's frames).
pub const TURNTABLE_STEPS: u32 = 24;

/// The colour studio's stage controller (`ItemStageController`), or a turntable (`turntable`: the turn in steps,
/// no tilt or zoom).
/// Not here yet: the model's clips (`poseParts`: `idle` always, `use` while open), which need its moving parts as
/// templates of their own (`contents.rs` builds them for the lot).
pub struct ItemStage {
    turn: Turn,
    pitch: f64,
    pitch_target: f64,
    zoom: f64,
    zoom_target: f64,
    /// Where the camera looks (on the axis the model turns about) and how far back it stands to see all of it.
    centre: [f64; 3],
    reach: f64,
    /// The axis the model turns about (x, z): the middle of its bounds.
    pub axis: [f64; 2],
    last: Option<f64>,
    drag: Option<Drag>,
    restless: u32,
    pub turntable: bool,
    pub size: (u32, u32),
    pub picture: Option<Target>,
}

impl ItemStage {
    pub fn new(turntable: bool) -> ItemStage {
        ItemStage {
            turn: Turn::new(ITEM_START_YAW),
            pitch: ITEM_START_PITCH,
            pitch_target: ITEM_START_PITCH,
            zoom: 1.0,
            zoom_target: 1.0,
            centre: [0.0, 0.5, 0.0],
            reach: 2.0,
            axis: [0.0; 2],
            last: None,
            drag: None,
            restless: 2,
            turntable,
            size: (1, 1),
            picture: None,
        }
    }

    /// The model's box (its corners at rest): where to look and how far back to stand (`frameModel`, without the
    /// open parts' posed vertices).
    pub fn frame_model(&mut self, corners: &[[f64; 3]]) {
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for p in corners {
            for k in 0..3 {
                (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
            }
        }
        if !lo[0].is_finite() {
            return;
        }
        self.axis = [(lo[0] + hi[0]) / 2.0, (lo[2] + hi[2]) / 2.0];
        self.centre = [self.axis[0], (lo[1] + hi[1]) / 2.0, self.axis[1]];
        let d = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f64>().sqrt();
        self.reach = (d / 2.0).max(0.35) / (ITEM_FOV / 2.0).sin() * 1.02;
        self.restless = 2;
    }

    pub fn resize(&mut self, width: f64, height: f64, ratio: f64) {
        let size = pixels(width, height, ratio);
        if size != self.size {
            self.size = size;
            self.restless = 2;
        }
    }

    pub fn touch(&mut self) {
        self.restless = 2;
    }

    fn zoom_to(&mut self, zoom: f64) {
        self.zoom_target = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
        self.restless = 2;
    }

    pub fn pointer_down(&mut self, id: i32, x: f64, y: f64, t: f64) {
        self.drag = Some(Drag { id, x, y, t });
        self.turn.vel = 0.0;
    }

    pub fn pointer_move(&mut self, id: i32, x: f64, y: f64, t: f64) {
        let turntable = self.turntable;
        let Some(d) = self.drag.as_mut().filter(|d| d.id == id) else {
            return;
        };
        let dts = (t - d.t).max(1.0) / 1000.0;
        self.turn.dragged((x - d.x) * 0.011, dts);
        if !turntable {
            self.pitch_target = (self.pitch_target + (y - d.y) * 0.006).clamp(MIN_PITCH, MAX_PITCH);
        }
        (d.x, d.y, d.t) = (x, y, t);
        self.restless = 2;
    }

    pub fn pointer_up(&mut self, id: i32, t: f64) {
        if let Some(d) = self.drag.filter(|d| d.id == id) {
            self.turn.released(t - d.t > 80.0);
            self.drag = None;
        }
    }

    pub fn wheel(&mut self, delta_y: f64, delta_mode: u32) {
        if self.turntable {
            return;
        }
        let step = if delta_mode == 1 {
            delta_y * 16.0
        } else {
            delta_y
        };
        self.zoom_to(self.zoom_target * (step * 0.0015).exp());
    }

    pub fn double(&mut self) {
        if !self.turntable {
            self.zoom_to(if self.zoom_target < 0.8 { 1.0 } else { 0.55 });
        }
    }

    pub fn key(&mut self, key: &str) -> bool {
        match key {
            "ArrowLeft" => self.turn.target -= 0.35,
            "ArrowRight" => self.turn.target += 0.35,
            "ArrowUp" | "ArrowDown" if !self.turntable => {
                let d = if key == "ArrowUp" { 0.15 } else { -0.15 };
                self.pitch_target = (self.pitch_target + d).clamp(MIN_PITCH, MAX_PITCH);
            }
            "+" | "=" if !self.turntable => self.zoom_to(self.zoom_target * 0.8),
            "-" if !self.turntable => self.zoom_to(self.zoom_target * 1.25),
            _ => return false,
        }
        self.restless = 2;
        true
    }

    /// At `now` (ms): eased on; whether it draws this frame (something moved or changed in the last 2 frames).
    pub fn step(&mut self, now: f64) -> bool {
        let t = now / 1000.0;
        let dt = self.last.map_or(0.0, |l| (t - l).min(0.1));
        self.last = Some(t);
        self.turn.step(dt, self.drag.is_some());
        let ease = |from: f64, to: f64, rate: f64| from + (to - from) * (1.0 - (-dt * rate).exp());
        self.pitch = ease(self.pitch, self.pitch_target, 16.0);
        self.zoom = ease(self.zoom, self.zoom_target, 8.0);
        if self.turn.moving()
            || (self.pitch_target - self.pitch).abs() > 1e-4
            || (self.zoom_target - self.zoom).abs() > 1e-4
        {
            self.restless = 2;
        }
        let draws = self.restless > 0;
        self.restless = self.restless.saturating_sub(1);
        draws
    }

    /// The model's turn now (a turntable's in its steps).
    pub fn yaw(&self) -> f64 {
        if self.turntable {
            let step = std::f64::consts::TAU / f64::from(TURNTABLE_STEPS);
            (self.turn.now / step).round() * step
        } else {
            self.turn.now
        }
    }

    pub fn camera(&self) -> Camera {
        let d = self.reach * self.zoom;
        let c = self.centre;
        Camera {
            eye: [
                c[0] as f32,
                (c[1] + self.pitch.sin() * d) as f32,
                (c[2] + self.pitch.cos() * d) as f32,
            ],
            target: c.map(|v| v as f32),
            fov: ITEM_FOV as f32,
            near: (d * 0.05).max(0.05) as f32,
            far: (d * 3.0 + 10.0) as f32,
        }
    }

    /// The stage drawn into its picture (`step` said so; its model loaded in `studio`).
    pub fn draw(&mut self, frame: &mut Frame, studio: &mut ItemStudio) {
        Target::sized(&mut self.picture, frame.gpu, self.size);
        let picture = self.picture.as_ref().expect("made");
        let camera = self.camera();
        studio.draw(
            frame,
            &picture.view,
            &camera,
            self.size,
            self.yaw(),
            self.axis,
        );
        frame.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A drag turns the resident and keeps a little momentum; a pause before letting go keeps none; at rest the
    /// stage stops drawing.
    #[test]
    fn a_drag_turns_with_momentum_and_the_stage_rests() {
        let mut s = CreatorStage::default();
        s.resize(400.0, 600.0, 1.0);
        let mut t = 0.0;
        let frame = |s: &mut CreatorStage, t: &mut f64| {
            *t += 16.0;
            s.direct(*t, Some(1.7))
        };
        frame(&mut s, &mut t);
        s.pointer_down(1, 100.0, t);
        for k in 1..=5 {
            s.pointer_move(1, 100.0 + f64::from(k) * 20.0, t + f64::from(k) * 16.0);
        }
        s.pointer_up(1, t + 90.0);
        t += 80.0;
        let after = frame(&mut s, &mut t).0;
        for _ in 0..30 {
            frame(&mut s, &mut t);
        }
        let later = frame(&mut s, &mut t).0;
        assert!(later < after, "momentum turns on: {after} -> {later}");
        // A pause before letting go: no momentum.
        s.pointer_down(2, 0.0, t);
        s.pointer_move(2, 30.0, t + 16.0);
        s.pointer_up(2, t + 200.0);
        assert_eq!(s.turn.vel, 0.0);
        for _ in 0..400 {
            frame(&mut s, &mut t);
        }
        assert!(!frame(&mut s, &mut t).1, "at rest: nothing drawn");
    }

    /// Framing: the full body at zoom 0 (the view's half-height past half the resident's), the face at zoom 1.
    #[test]
    fn the_stage_frames_the_body_and_then_the_face() {
        let mut s = CreatorStage::default();
        s.resize(400.0, 600.0, 1.0);
        s.direct(0.0, Some(1.75));
        let half = |s: &CreatorStage| s.eye[2] * (STAGE_FOV / 2.0).tan();
        assert!(half(&s) > 0.9, "{}", half(&s));
        s.zoom_to(1.0);
        for k in 1..200 {
            s.direct(f64::from(k) * 16.0, Some(1.75));
        }
        assert!(half(&s) < 0.3 && s.target[1] > 1.5, "{:?}", s.target);
    }

    /// A turntable turns in its 24 steps and neither tilts nor zooms.
    #[test]
    fn a_turntable_steps() {
        let mut s = ItemStage::new(true);
        s.pointer_down(1, 0.0, 0.0, 0.0);
        s.pointer_move(1, 10.0, 40.0, 16.0);
        s.wheel(100.0, 0);
        for k in 0..100 {
            s.step(f64::from(k) * 16.0);
        }
        let step = std::f64::consts::TAU / 24.0;
        assert!(((s.yaw() / step).round() * step - s.yaw()).abs() < 1e-9);
        assert_eq!((s.pitch_target, s.zoom_target), (ITEM_START_PITCH, 1.0));
    }
}
