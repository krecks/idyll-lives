//! Catalog pictures and the colour stage's model.
//!
//! A model is built with the game's own pipeline (the app builds its `Scene` template from the model's file and
//! finishes, `Scene::template`, and reads its maps) into a lot of its own on the game's device, lit like a product
//! shot, and drawn from a three-quarter view framed over its box. The pictures go into the catalog's atlas (`Atlas`,
//! 192 px cells), which the interface samples. One picture a frame, as the budgeter gives the job (`ItemWork`).
//!
//! Requests: what is on screen first, in the order asked, then pictures drawn ahead of time, but not while held
//! (`hold_ahead`: in Live, where idle pictures cost the game frames). A request whose asker went is dropped.

use super::atlas::{Atlas, Cell};
use super::coverage::{Coverage, Shade};
use super::portraits::{Priority, Signal, Ticket};
use crate::assets::sky::SkyFile;
use crate::budget::{Budget, JobId};
use crate::device::Gpu;
use crate::frame::{Diag, Frame};
use crate::gpu::instances::flags;
use crate::gpu::meshes::Vertex;
use crate::lot::{Camera, Kind, Light, Lot, Picture, Scene, Surface, look_at, mul, perspective};
use crate::pipelines::{Layouts, Set};
use crate::sun_shadow::SunShadow;
use crate::units::{StudioLight, StudioLights};
use client_base::assets_types::MaterialEntry;
use client_base::render_types::{Shading, WallMode};
use client_scene::environment::{Lighting, RGB, XYZ};
use std::collections::HashSet;
use std::rc::Rc;

/// Picture size in pixels (cards show ~80 CSS px).
pub const THUMB_PX: u32 = 192;
/// The catalog's atlas: 14 × 14 cells of 192 px (2688 × 2688): avoids LRU evictions across Furnish categories.
pub const THUMB_COLS: u32 = 14;
/// Three-quarter view from the front, a little to the side and above (radians).
pub const YAW: f64 = -0.62;
const PITCH: f64 = 0.5;
/// Smallest half-height of the view (m), so a pot plant does not fill the frame like a bed; small enough that a mug
/// on a top still shows (about a third of the picture).
const MIN_HALF: f64 = 0.3;
/// The orthographic view as a far, narrow one: the eye this many half-heights out.
const FAR: f64 = 200.0;
/// A floor covering's picture: seen from the front this far above the ground (radians), steeper than an item's so
/// the pattern reads, and this half-height in view (m): about two tiles across.
const FLOOR_PITCH: f64 = 1.1;
const FLOOR_HALF: f64 = 1.0;
/// Half the side of a floor covering's patch (m): past the view's edges at its tilt, so the picture is all floor.
const PATCH: f32 = 2.0;

/// Product-shot lighting's other lights: a cool fill from the left and a rim from behind;
/// and its contrast after the tone mapping (`CONTRAST`).
pub fn item_lights() -> StudioLights {
    let light = |way, strength, colour| StudioLight {
        way,
        strength,
        colour,
        highlights: true,
    };
    StudioLights {
        lights: vec![
            light([-0.8, -0.3, -0.4], 0.9, [0.86, 0.91, 1.0]),
            light([-0.2, -0.4, 0.9], 1.6, [1.0, 1.0, 1.0]),
        ],
        contrast: 1.1,
    }
}

/// Product-shot lighting: the warm key from the upper front, the sky's fill white from
/// above and a warm grey from below, the sky's reflections at 0.75, exposure 1.2 (the other lights: `item_lights`).
pub fn item_lighting() -> Lighting {
    let d: [f64; 3] = [0.45, -0.75, -0.5];
    let n = d.iter().map(|v| v * v).sum::<f64>().sqrt();
    let rgb = |r, g, b| RGB { r, g, b };
    Lighting {
        sun_direction: XYZ {
            x: d[0] / n,
            y: d[1] / n,
            z: d[2] / n,
        },
        sun_intensity: 2.6,
        sun_color: rgb(1.0, 0.96, 0.9),
        sky_intensity: 0.45,
        sky_color: rgb(1.0, 1.0, 1.0),
        ground_color: rgb(0.5, 0.46, 0.42),
        env_intensity: 0.75,
        exposure: 1.2,
        night: 0.0,
        sun_up: 1.0,
        lamps: 0.0,
        ..Lighting::default()
    }
}

/// A covering patch's light (`ItemStudio::load`): a white sun high overhead and a bright sky, so its colour reads as
/// on the lot by day.
fn patch_lighting() -> Lighting {
    let white = RGB {
        r: 1.0,
        g: 1.0,
        b: 1.0,
    };
    Lighting {
        sun_intensity: 1.4,
        sun_color: white,
        sky_intensity: 0.8,
        sky_color: white,
        ground_color: white,
        env_intensity: 0.5,
        exposure: 1.0,
        ..item_lighting()
    }
}

/// The 8 corners of a box (low, high).
pub fn box_corners(lo: [f64; 3], hi: [f64; 3]) -> Vec<[f64; 3]> {
    let mut out = Vec::with_capacity(8);
    for x in [lo[0], hi[0]] {
        for y in [lo[1], hi[1]] {
            for z in [lo[2], hi[2]] {
                out.push([x, y, z]);
            }
        }
    }
    out
}

/// A turn about y in game space (+x towards −z) of `p`.
pub fn turned(p: [f64; 3], angle: f64) -> [f64; 3] {
    let (s, c) = angle.sin_cos();
    [p[0] * c + p[2] * s, p[1], -p[0] * s + p[2] * c]
}

/// The turn about y as a matrix (column-major).
pub fn turn_matrix(angle: f64) -> [f32; 16] {
    let (s, c) = (angle.sin() as f32, angle.cos() as f32);
    [
        c, 0.0, -s, 0.0, 0.0, 1.0, 0.0, 0.0, s, 0.0, c, 0.0, 0.0, 0.0, 0.0, 1.0,
    ]
}

/// Where a picture looks from: the view's middle, the way back to the eye and the half-height in view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Framing {
    pub centre: [f64; 3],
    pub dir: [f64; 3],
    pub half: f64,
}

/// The model fills the picture at every angle drawn, with a 14 % margin. No corners: a metre's
/// box. A flat one (a floor covering's patch): a stretch of it fills the picture, seen from steeper.
pub fn framing(corners: &[[f64; 3]], angles: &[f64]) -> Framing {
    if corners.is_empty() {
        return framing(&box_corners([-0.5, 0.0, -0.5], [0.5, 1.0, 0.5]), angles);
    }
    if flat(corners) {
        return Framing {
            centre: [0.0; 3],
            dir: [0.0, FLOOR_PITCH.sin(), FLOOR_PITCH.cos()],
            half: FLOOR_HALF,
        };
    }
    let dir = [
        YAW.sin() * PITCH.cos(),
        PITCH.sin(),
        YAW.cos() * PITCH.cos(),
    ];
    let forward = dir.map(|v| -v);
    let norm = |v: [f64; 3]| {
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        v.map(|x| x / l)
    };
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let right = norm(cross([0.0, 1.0, 0.0], forward));
    let up = norm(cross(forward, right));
    let (mut r0, mut r1, mut u0, mut u1) = (
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
    );
    for &a in angles {
        for &v in corners {
            let p = turned(v, a);
            let (r, u) = (dot(p, right), dot(p, up));
            (r0, r1, u0, u1) = (r0.min(r), r1.max(r), u0.min(u), u1.max(u));
        }
    }
    let half = MIN_HALF
        .max((r1 - r0) / 2.0 * 1.14)
        .max((u1 - u0) / 2.0 * 1.14);
    let (rm, um) = ((r0 + r1) / 2.0, (u0 + u1) / 2.0);
    Framing {
        centre: [0, 1, 2].map(|k| right[k] * rm + up[k] * um),
        dir,
        half,
    }
}

impl Framing {
    /// The camera: orthographic as a far narrow one (no projection switch in the lot); `corners` must lie inside
    /// its near and far.
    pub fn camera(&self, corners: &[[f64; 3]]) -> Camera {
        let reach = corners
            .iter()
            .map(|p| {
                (0..3)
                    .map(|k| (p[k] - self.centre[k]).powi(2))
                    .sum::<f64>()
                    .sqrt()
            })
            .fold(1.0, f64::max);
        let d = self.half * FAR;
        Camera {
            eye: [0, 1, 2].map(|k| (self.centre[k] + self.dir[k] * d) as f32),
            target: self.centre.map(|v| v as f32),
            fov: (2.0 * (1.0 / FAR).atan()) as f32,
            near: (d - reach - 0.5).max(0.05) as f32,
            far: (d + reach + 0.5) as f32,
        }
    }
}

/// Whether a model's box has no height (a covering's patch).
fn flat(corners: &[[f64; 3]]) -> bool {
    corners.iter().all(|c| c[1].abs() < 1e-6)
}

/// The house's own pieces' pictures (a door, a window, a roof shape), built by the house's planner by the app.
pub use client_scene::house::shot::{Piece, piece_key};

/// A covering's picture's model key (`patch_of` reads it back): the house's surface for it and its tint, as the house
/// draws it (the surface's maps times the tint in the vertex colours).
pub fn patch_key(surface: &str, color: &str) -> String {
    format!("patch:{surface}|{color}")
}

/// A floor covering's `patch_key`; None: an unknown finish.
pub fn floor_key(finish: &str, color: &str) -> Option<String> {
    Some(patch_key(
        &client_scene::house::floor_material(finish)?,
        color,
    ))
}

/// A wall covering's `patch_key`.
pub fn wall_key(finish: client_base::content_types_b::WallFinish, color: &str) -> String {
    patch_key(client_scene::house::finish_material(finish), color)
}

/// A roof colour's `patch_key`.
pub fn roof_key(color: &str) -> String {
    patch_key(client_scene::house::materials::ROOF, color)
}

/// The surface and tint of a `patch_key`; None: an item's model.
pub fn patch_of(model: &str) -> Option<(&str, &str)> {
    model.strip_prefix("patch:")?.split_once('|')
}

/// A covering's patch, flat: the surface `surface` (through `material`; plain when it has none), the tint in the
/// vertex colours, UVs in metres as the house's.
pub fn patch(
    scene: &mut Scene,
    surface: &str,
    color: &str,
    material: impl Fn(&str) -> Option<MaterialEntry>,
) -> Option<usize> {
    let entry = material(surface);
    let surface = entry
        .as_ref()
        .map_or(Surface::plain(1.0, 0.0), |e| Surface::of(e, scene.layers));
    let slot = scene.surface(surface);
    let [r, g, b] =
        client_scene::model_parts_b::hex_color(color).map(|c| (c * 255.0).round() as u8);
    let vertices = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, z)| Vertex {
        position: [x * PATCH, 0.0, z * PATCH],
        normal: [0, 32767, 0],
        slot,
        colour: [r, g, b, 255],
        uv: [x * PATCH, z * PATCH],
    });
    scene.mesh(Kind::Opaque, vertices.to_vec(), vec![0, 1, 2, 0, 2, 3])
}

/// What the app builds next: the picture's key, the model's key and footprint.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub key: String,
    pub model: String,
    pub footprint: [f64; 2],
}

struct Job {
    want: Wanted,
    priority: Priority,
    waiters: Vec<(Ticket, Option<Signal>)>,
}

/// The pictures' queue.
#[derive(Default)]
pub struct ItemQueue {
    jobs: Vec<Job>,
    held: bool,
    tickets: u64,
    answers: Vec<(Ticket, Option<Cell>)>,
    /// The job out for building and drawing.
    out: Option<Job>,
    /// Pictures that could not be built or drawn: not asked again by `show`.
    failed: HashSet<String>,
}

/// A model's picture key: its model and the shading.
pub fn thumb_key(model: &str, shading: Shading) -> String {
    format!("{shading:?}|{model}")
}

impl ItemQueue {
    /// A picture of `model` under `key` (`thumb_key`). Answered through `answers`. Already aborted: answered with
    /// nothing, never queued.
    pub fn request(
        &mut self,
        key: &str,
        model: &str,
        footprint: [f64; 2],
        priority: Priority,
        signal: Option<&Signal>,
    ) -> Ticket {
        self.tickets += 1;
        let ticket = Ticket(self.tickets);
        if signal.is_some_and(Signal::aborted) {
            self.answers.push((ticket, None));
            return ticket;
        }
        let waiter = (ticket, signal.cloned());
        if let Some(job) = self.out.as_mut().filter(|j| j.want.key == key) {
            job.waiters.push(waiter);
            return ticket;
        }
        match self.jobs.iter().position(|j| j.want.key == key) {
            Some(i) => {
                let mut job = self.jobs.remove(i);
                job.waiters.push(waiter);
                // Wanted on screen now: ahead of everything drawn ahead of time.
                if priority == Priority::Now && job.priority == Priority::Idle {
                    job.priority = Priority::Now;
                    self.jobs.push(job);
                } else {
                    self.jobs.insert(i, job);
                }
            }
            None => self.jobs.push(Job {
                want: Wanted {
                    key: key.to_string(),
                    model: model.to_string(),
                    footprint,
                },
                priority,
                waiters: vec![waiter],
            }),
        }
        ticket
    }

    /// Pictures drawn ahead of time wait (in Live).
    pub fn hold_ahead(&mut self, hold: bool) {
        self.held = hold;
    }

    /// Withdrawn askers answered with nothing; an on-screen job nobody waits for any more is not drawn.
    fn sweep(&mut self) {
        let answers = &mut self.answers;
        for job in self.jobs.iter_mut().chain(self.out.as_mut()) {
            job.waiters.retain(|(t, s)| {
                let gone = s.as_ref().is_some_and(Signal::aborted);
                if gone {
                    answers.push((*t, None));
                }
                !gone
            });
        }
        self.jobs
            .retain(|j| !(j.waiters.is_empty() && j.priority == Priority::Now));
    }

    /// The next model to build: on-screen requests in order, then (not held) the rest. None while one is out.
    pub fn take_next(&mut self) -> Option<Wanted> {
        self.sweep();
        if self.out.is_some() {
            return None;
        }
        let i = match self.jobs.iter().position(|j| j.priority == Priority::Now) {
            Some(i) => i,
            None if !self.held && !self.jobs.is_empty() => 0,
            None => return None,
        };
        let job = self.jobs.remove(i);
        let want = job.want.clone();
        self.out = Some(job);
        Some(want)
    }

    /// The model out is drawn into `cell` (None: it could not be built or drawn): its askers are answered.
    pub fn drawn(&mut self, cell: Option<Cell>) {
        if let Some(job) = self.out.take() {
            if cell.is_none() {
                self.failed.insert(job.want.key.clone());
            }
            self.answers
                .extend(job.waiters.into_iter().map(|(t, _)| (t, cell)));
        }
    }

    /// The screen's pictures without one are `wanted` (in its order): those not asked yet are asked now; those asked
    /// from screen before and no longer wanted (scrolled away, another category or search) are dropped, so what is
    /// on screen is drawn next. `drawn(key)`: the picture is in the atlas already (the screen not built since).
    pub fn show(&mut self, wanted: &[Wanted], drawn: impl Fn(&str) -> bool) {
        let keys: HashSet<&str> = wanted.iter().map(|w| w.key.as_str()).collect();
        self.jobs
            .retain(|j| j.priority != Priority::Now || keys.contains(j.want.key.as_str()));
        let mut asked: HashSet<String> = (self.jobs.iter().filter(|j| j.priority == Priority::Now))
            .chain(&self.out)
            .map(|j| j.want.key.clone())
            .collect();
        for w in wanted {
            if !drawn(&w.key) && !self.failed.contains(&w.key) && asked.insert(w.key.clone()) {
                self.request(&w.key, &w.model, w.footprint, Priority::Now, None);
            }
        }
    }

    pub fn answers(&mut self) -> Vec<(Ticket, Option<Cell>)> {
        self.sweep();
        std::mem::take(&mut self.answers)
    }

    /// Something is out, or waits and may be drawn now.
    pub fn busy(&self) -> bool {
        self.out.is_some()
            || self
                .jobs
                .iter()
                .any(|j| j.priority == Priority::Now || !self.held)
    }
}

/// A model in its lot, as drawn: its corners at rest, its ground box (x0, x1, z0, z1).
struct Model {
    lot: Lot,
    corners: Vec<[f64; 3]>,
    ground: [f64; 4],
}

/// The product-shot studio: one model's lot at a time, its sun's map and picture targets kept between models.
pub struct ItemStudio {
    coverage: Coverage,
    keep: Option<(SunShadow, Option<Picture>)>,
    model: Option<Model>,
    pub shading: Shading,
    /// The sky's reflections and ambient light every model's lot takes (`set_sky`).
    sky: Option<Rc<SkyFile>>,
}

/// A soft round shade under the model: 0.42 at the middle, 0.2 at 55 %, none at the edge.
const SHADE: [f32; 4] = [0.42, 0.2, 0.0, 0.55];

impl ItemStudio {
    /// `sun`: a map made once (its budget jobs), with `?diag=noshadows`.
    pub fn new(gpu: &Gpu, set: &Set, sun: SunShadow) -> ItemStudio {
        ItemStudio {
            coverage: Coverage::new(gpu, set.key.samples),
            keep: Some((sun, None)),
            model: None,
            shading: Shading::Soft,
            sky: None,
        }
    }

    /// The sky's reflections and ambient light (`environment.sky`): the model's lot
    /// takes it, and every lot after it. (Until it comes: the lit core's harmonics and no reflections.)
    pub fn set_sky(&mut self, gpu: &Gpu, sky: &Rc<SkyFile>) {
        if self.sky.as_ref().is_some_and(|s| Rc::ptr_eq(s, sky)) {
            return;
        }
        self.sky = Some(sky.clone());
        if let Some(m) = &mut self.model {
            m.lot.set_sky(gpu, sky);
        }
    }

    /// The model of `scene`'s `template` (None: its file failed: a plain box on its footprint) in a lot of its own,
    /// with `maps` (`Scene::maps`' files). The last model's lot goes.
    #[allow(clippy::too_many_arguments)]
    pub fn load(
        &mut self,
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        mut scene: Scene,
        template: Option<usize>,
        maps: &[(String, Rc<crate::assets::ktx2::Ktx2>)],
        footprint: [f64; 2],
    ) -> Result<(), String> {
        let template = template.unwrap_or_else(|| stand_in(&mut scene, footprint));
        let (lo, hi) = scene.bounds(template);
        let (lo, hi) = (lo.map(f64::from), hi.map(f64::from));
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        scene.place(template, &m, flags::SHOWN);
        let reach = (0..3).map(|k| (hi[k] - lo[k]).powi(2)).sum::<f64>().sqrt() / 2.0 + 1.0;
        let centre = [0, 1, 2].map(|k| ((lo[k] + hi[k]) / 2.0) as f32);
        let corners = box_corners(lo, hi);
        let ground = [lo[0], hi[0], lo[2], hi[2]];
        // A covering's patch in an even, neutral light, without the product shot's warm key, fills and contrast: those
        // are made for an item's sides, and a floor facing the key square on burns redder and darker than it shows
        // on the lot.
        let (stage, studio) = if flat(&corners) {
            (patch_lighting(), None)
        } else {
            (item_lighting(), Some(item_lights()))
        };
        if let Some(m) = &mut self.model
            && m.lot
                .replace_studio(gpu, layouts, set, &scene, maps, centre, reach as f32)
                .is_ok()
        {
            m.corners = corners;
            m.ground = ground;
            m.lot.stage = Some(stage);
            m.lot.studio = studio;
            return Ok(());
        }
        if let Some(old) = self.model.take() {
            let (sun, _, picture) = old.lot.into_parts();
            self.keep = Some((sun, Some(picture)));
        }
        let (sun, picture) = self.keep.take().ok_or("no sun's map")?;
        let mut lot = Lot::new(gpu, layouts, set, &scene, maps, centre, reach as f32, sun)?;
        if let Some(sky) = &self.sky {
            lot.set_sky(gpu, sky);
        }
        if let Some(p) = picture {
            lot.set_picture(gpu, p);
        }
        lot.stage = Some(stage);
        lot.studio = studio;
        lot.clear = Some([0.0; 3]);
        lot.keep_depth = true;
        // (Still: foliage cards face the camera without swaying.)
        lot.wind = 0.0;
        self.model = Some(Model {
            lot,
            corners,
            ground,
        });
        Ok(())
    }

    /// The corners of the model's box at rest (none before `load`).
    pub fn corners(&self) -> &[[f64; 3]] {
        self.model.as_ref().map_or(&[], |m| &m.corners)
    }

    /// The model's lot (the colour stage poses its parts on it).
    pub fn lot(&mut self) -> Option<&mut Lot> {
        self.model.as_mut().map(|m| &mut m.lot)
    }

    /// The model turned by `angle` (about y, about `axis`: x and z), seen from `camera` into `into` (`size` px),
    /// its shade under it.
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        into: &wgpu::TextureView,
        camera: &Camera,
        size: (u32, u32),
        angle: f64,
        axis: [f64; 2],
    ) {
        let Some(m) = &mut self.model else {
            return;
        };
        // Turned about the axis: moved onto it, turned, moved back.
        let mut turn = turn_matrix(angle);
        let back = turned([-axis[0], 0.0, -axis[1]], angle);
        (turn[12], turn[14]) = ((back[0] + axis[0]) as f32, (back[2] + axis[1]) as f32);
        m.lot.set_placement(0, &turn);
        let light = Light {
            minute: 12.0 * 60.0,
            shading: self.shading,
            diag: Diag::from_names(["noshadows"]),
            fog: None,
            walls: WallMode::Up,
            page: true,
        };
        m.lot.draw_into(frame, into, camera, &light, size, |_| 0);
        if flat(&m.corners) {
            return;
        }
        // The shade: the model's own ground size under its middle, turned with it.
        let [x0, x1, z0, z1] = m.ground;
        let (sx, sz) = ((x0 + x1) / 2.0, (z0 + z1) / 2.0);
        let (w, d) = ((x1 - x0) * 1.3 + 0.08, (z1 - z0) * 1.3 + 0.08);
        let p = turned([sx - axis[0], 0.004, sz - axis[1]], angle);
        let (s, c) = (angle.sin() as f32, angle.cos() as f32);
        let place = [
            c * w as f32,
            0.0,
            -s * w as f32,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            s * d as f32,
            0.0,
            c * d as f32,
            0.0,
            (p[0] + axis[0]) as f32,
            p[1] as f32,
            (p[2] + axis[1]) as f32,
            1.0,
        ];
        let shade = Shade::soft(clip_of(camera, size, &place), SHADE);
        if let Some((depth, _)) = m.lot.depth() {
            self.coverage
                .draw(frame.gpu, &mut frame.encoder, depth, into, &[shade]);
        }
    }
}

/// `camera`'s view and projection (at `size`) times `place` (column-major), column-major.
pub fn clip_of(camera: &Camera, size: (u32, u32), place: &[f32; 16]) -> [f32; 16] {
    let aspect = size.0 as f32 / size.1.max(1) as f32;
    let vp = mul(
        &perspective(camera.fov, aspect, camera.near, camera.far),
        &look_at(camera.eye, camera.target),
    );
    let m: [[f32; 4]; 4] = std::array::from_fn(|c| std::array::from_fn(|r| place[c * 4 + r]));
    let out = mul(&vp, &m);
    std::array::from_fn(|i| out[i / 4][i % 4])
}

/// A plain box on `footprint` (a model whose file failed, `PICTURE_STAND_IN`).
/// shortcut: a 0.6 m box over 90 % of the footprint, not shaped by the thing's layer; upgrade with a stand-in
/// builder.
fn stand_in(scene: &mut Scene, footprint: [f64; 2]) -> usize {
    let slot = scene.surface(Surface::plain(0.7, 0.0));
    let half = [footprint[0] as f32 * 0.45, 0.3, footprint[1] as f32 * 0.45];
    let faces: [[[f32; 3]; 3]; 5] = [
        [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
        [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0]],
        [[-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
        [[0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    ];
    let (mut vertices, mut indices) = (Vec::new(), Vec::new());
    for [n, u, v] in faces {
        let first = vertices.len() as u32;
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
            let position: [f32; 3] = std::array::from_fn(|k| {
                (n[k] + u[k] * a + v[k] * b) * half[k] + if k == 1 { half[1] } else { 0.0 }
            });
            vertices.push(Vertex {
                position,
                normal: n.map(|x| (x * 32767.0) as i16),
                slot,
                colour: [200, 196, 188, 255],
                uv: [0.0; 2],
            });
        }
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    scene
        .mesh(Kind::Opaque, vertices, indices)
        .expect("a box has faces")
}

/// The catalog pictures' side of the previews: the queue, the atlas, the budget's job.
pub struct ItemWork {
    pub queue: ItemQueue,
    pub atlas: Atlas,
    pub job: JobId,
    /// The model loaded and not drawn yet (its picture's key).
    pending: Option<String>,
    pub drawn: u32,
    /// The most a frame's picture took on the thread (ms).
    pub worst: f64,
}

impl ItemWork {
    pub fn new(gpu: &Gpu, budget: &mut Budget) -> ItemWork {
        ItemWork {
            queue: ItemQueue::default(),
            atlas: Atlas::new(gpu, "item pictures", THUMB_PX, THUMB_COLS, THUMB_COLS),
            job: budget.add("item pictures", 0.0, true),
            pending: None,
            drawn: 0,
            worst: 0.0,
        }
    }

    /// The model `ItemQueue::next` gave is in the studio (`ItemStudio::load`; not: answered with nothing).
    pub fn loaded(&mut self, key: &str, ok: bool) {
        if ok {
            self.pending = Some(key.to_string());
        } else {
            self.queue.drawn(None);
        }
    }

    /// Before the frame: the job is wanted while a loaded model waits.
    pub fn plan(&self, budget: &mut Budget) {
        if self.pending.is_some() {
            budget.want(&self.job);
        }
    }

    /// In the frame, before the game's draws: the loaded model's picture into its cell, when the budgeter gave the
    /// job this frame. Whether it drew.
    pub fn frame(&mut self, frame: &mut Frame, studio: &mut ItemStudio) -> bool {
        if !frame.jobs.has(&self.job) {
            return false;
        }
        let Some(key) = self.pending.take() else {
            return false;
        };
        let t0 = (frame.gpu.hooks.now)();
        let camera = framing(studio.corners(), &[0.0]).camera(studio.corners());
        let px = self.atlas.px;
        studio.draw(
            frame,
            &self.atlas.scratch_view,
            &camera,
            (px, px),
            0.0,
            [0.0; 2],
        );
        let cell = self.atlas.take(&key);
        self.atlas.copy(&mut frame.encoder, cell);
        self.queue.drawn(Some(cell));
        self.drawn += 1;
        self.worst = self.worst.max((frame.gpu.hooks.now)() - t0);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ask(q: &mut ItemQueue, m: &str, p: Priority, s: Option<&Signal>) -> Ticket {
        q.request(&thumb_key(m, Shading::Soft), m, [1.0, 1.0], p, s)
    }

    /// On screen first in the order asked, an idle one asked again from screen moves up; held, the idle ones wait.
    #[test]
    fn on_screen_first_idle_after_none_while_held() {
        let mut q = ItemQueue::default();
        ask(&mut q, "a", Priority::Idle, None);
        ask(&mut q, "b", Priority::Now, None);
        ask(&mut q, "c", Priority::Idle, None);
        ask(&mut q, "a", Priority::Now, None);
        q.hold_ahead(true);
        let mut order = Vec::new();
        while let Some(w) = q.take_next() {
            order.push(w.model.clone());
            q.drawn(None);
        }
        assert_eq!(order, ["b", "a"]);
        assert!(!q.busy(), "held: the idle one waits");
        q.hold_ahead(false);
        assert_eq!(q.take_next().map(|w| w.model), Some("c".into()));
    }

    /// A card that scrolled away: its request is answered with nothing and the picture is not drawn.
    #[test]
    fn a_withdrawn_picture_is_not_drawn() {
        let mut q = ItemQueue::default();
        let gone = Signal::default();
        let t = ask(&mut q, "a", Priority::Now, Some(&gone));
        ask(&mut q, "b", Priority::Now, None);
        gone.abort();
        assert_eq!(q.take_next().map(|w| w.model), Some("b".into()));
        assert!(q.answers().contains(&(t, None)));
    }

    /// The screen's pictures: each asked once, in the screen's order; one scrolled away is dropped (what is on
    /// screen comes first), and asked again when it comes back without its picture; a drawn or failed one is not.
    #[test]
    fn the_screen_asks_for_what_it_shows() {
        let want = |ms: &[&str]| -> Vec<Wanted> {
            ms.iter()
                .map(|m| Wanted {
                    key: m.to_string(),
                    model: m.to_string(),
                    footprint: [1.0, 1.0],
                })
                .collect()
        };
        let none = |_: &str| false;
        let mut q = ItemQueue::default();
        q.show(&want(&["a", "b", "c"]), none);
        q.show(&want(&["a", "b", "c"]), none);
        assert_eq!(q.take_next().map(|w| w.model), Some("a".into()));
        // Scrolled on: b and c gone, d and e in view; a (out) is still drawn, once.
        q.show(&want(&["d", "a", "e"]), none);
        q.drawn(None);
        let mut order = Vec::new();
        while let Some(w) = q.take_next() {
            order.push(w.model.clone());
            q.drawn(Some(Cell {
                index: 0,
                generation: 1,
            }));
        }
        assert_eq!(order, ["d", "e"]);
        // Back up: b's picture (never drawn) asked again; a failed, d drawn: neither asked again.
        q.show(&want(&["a", "b", "d"]), |k| k == "d");
        assert_eq!(q.take_next().map(|w| w.model), Some("b".into()));
        q.drawn(None);
        assert_eq!(q.take_next(), None);
        // An evicted picture (no longer in the atlas) is asked again.
        q.show(&want(&["d"]), none);
        assert_eq!(q.take_next().map(|w| w.model), Some("d".into()));
    }

    /// The framing holds every corner at every angle inside the view with its margin, and a small thing gets the
    /// least half-height.
    #[test]
    fn the_framing_holds_the_model() {
        let corners = box_corners([-0.9, 0.0, -0.4], [0.9, 0.8, 0.4]);
        let f = framing(&corners, &[0.0]);
        assert!(f.half > 0.9 * 1.0 && f.half < 1.5, "{f:?}");
        let small = framing(&box_corners([-0.05, 0.0, -0.05], [0.05, 0.1, 0.05]), &[0.0]);
        assert_eq!(small.half, MIN_HALF);
        // (The camera sees all of it: every corner inside its near and far.)
        let cam = f.camera(&corners);
        for p in &corners {
            let d = (0..3)
                .map(|k| (p[k] - f64::from(cam.eye[k])).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(d > f64::from(cam.near) && d < f64::from(cam.far));
        }
    }
}
