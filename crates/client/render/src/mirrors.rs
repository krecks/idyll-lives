//! Mirror reflections. Every mirror's glass (a model's `mirror` pieces and parts: `Scene::mirrors`) is a flat face a
//! hair in front of it; the nearest few on screen facing the camera show the lot drawn once more by a reflected camera,
//! into a target of their own at a share of the render size; the rest keep their glossy glass.
//!
//! - The reflected view: the game camera's view times the glass's mirror matrix (the winding flips: the `mirror`
//!   pipelines take clockwise fronts), its projection with the near plane turned into the glass's plane (Lengyel's
//!   oblique projection, derived again for reversed-Z: the near plane is `z = w`, so `row 2 = row 3 − a·C`), then
//!   narrowed to the glass's rectangle on screen, drawn only there (viewport and scissor). Its frustum is the pyramid
//!   from the reflected eye through the glass, so the core's cull of that view is the five-plane cull (and the far).
//! - Drawn with the main view's surfaces (house, objects; residents once they are on the GPU) lit as the main view
//!   is, from the reflected eye, without contact shading (a white contact map: the main view's is not this
//!   picture's), into `rgba16float` (+ depth), multisampled as the preset, resolved; the multisampled attachments
//!   are discarded.
//! - The glass (`wgsl/mirror.wgsl`): unlit, the reflection looked up through the game camera's view × projection of
//!   when it was drawn, in gamma space times 0.92 plus a hint of tint, back to linear. A held reflection stays on
//!   the glass while the camera moves on (only its parallax lags until the next draw).
//! - When (`policy::mirrors`): drawn again when the camera, the light or the size changed, at the preset's rate and by
//!   the glass's size on screen; held in between; its target let go 10 s after its last use. No allocation per frame.

use crate::device::{Gpu, wgpu};
use crate::frame::Diag;
use crate::gpu::cull::{View, view};
use crate::gpu::instances::flags;
use crate::lot::mul;
use crate::pipelines::{DEPTH, Key, Layouts, Pass, Set};
use crate::policy::mirrors::{self as policy, Candidate, KEEP_MS, Reflection, Residents};
use crate::units::{FrameBlock, Mat4};
use bytemuck::{Pod, Zeroable};
use client_base::quality::QualitySettings;

/// Reflections at most (the views the core keeps for them: High's two).
pub const SLOTS: usize = 2;
/// Target texels round the glass's rectangle drawn too (the lookup filters across its edge).
const PAD: f64 = 2.0;
/// The glass's own tint, added to the reflection it passes (gamma space).
const TINT: [f32; 3] = [0.006, 0.008, 0.009];
/// Triangles of a round glass (a disc of 40 sides).
const DISC: u32 = 40;
/// The reflections' format.
pub const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Glasses the pick looks at.
const MAX_GLASSES: usize = 16;

/// How the mirrors reflect (the preset's `mirrors`, `mirror_scale`, `mirror_rate`; its lighting step).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Quality {
    /// Reflections at once (0: none, `?diag=nomirrors`).
    pub count: usize,
    /// A reflection's resolution as a share of the render size's along each side.
    pub scale: f64,
    /// Draws a second at most (0: every frame something changed).
    pub rate: f64,
    /// Game minutes the light may move before a held reflection is drawn again (each lighting step tells it).
    pub step: f64,
}

impl Quality {
    pub fn of(q: &QualitySettings, diag: Diag) -> Quality {
        Quality {
            count: if diag.has("nomirrors") {
                0
            } else {
                (q.mirrors.max(0.0) as usize).min(SLOTS)
            },
            scale: q.mirror_scale,
            rate: q.mirror_rate,
            step: q.lighting_step,
        }
    }
}

fn nearest_pot(x: f64) -> f64 {
    let (c, f) = (2f64.powf(x.log2().ceil()), 2f64.powf(x.log2().floor()));
    if c - x < x - f { c } else { f }
}

/// A reflection's size for the render size `(w, h)`: each side times `scale`, eased up when small, the nearest power of
/// two, at most the render size's power of two below.
pub fn size(scale: f64, (w, h): (u32, u32)) -> (u32, u32) {
    let best = |d: u32| {
        let d = f64::from(d.max(1));
        let x = d * scale;
        let curved = nearest_pot(x + 128.0 * 128.0 / (128.0 + x));
        curved.min(2f64.powf(d.log2().floor())).max(1.0) as u32
    };
    (best(w), best(h))
}

/// A glass in the lot: its face's world matrix (the unit square or disc in its xy plane, facing +z), centre, normal
/// and corners.
struct Item {
    round: bool,
    face: [f32; 16],
    centre: [f64; 3],
    normal: [f64; 3],
    corners: [[f64; 3]; 4],
    pick: Candidate,
    /// Its thing is out of sight (`Mirrors::set_hidden` or `Mirrors::set_veiled`): no reflection, no glass.
    hidden: bool,
    veiled: bool,
}

impl Item {
    fn out(&self) -> bool {
        self.hidden || self.veiled
    }
}

/// The glass's uniform block (`Glass` in `wgsl/mirror.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlassBlock {
    view_proj: Mat4,
    lookup: Mat4,
    face: [f32; 16],
    /// The tint (rgb); w 1: a disc.
    tint: [f32; 4],
}

/// A reflection's targets (made while a glass uses it).
struct Target {
    size: (u32, u32),
    /// Multisampled (with one sample: none, `resolved` is drawn into).
    colour: Option<wgpu::TextureView>,
    resolved: wgpu::TextureView,
    depth: wgpu::TextureView,
    glass: wgpu::BindGroup,
}

/// A reflection slot: its frame block (bound by its view's bundles: made once), the glass's block, its targets and
/// the camera it was last drawn with.
struct Slot {
    frame: wgpu::Buffer,
    group: wgpu::BindGroup,
    glass: wgpu::Buffer,
    target: Option<Target>,
    used: f64,
    /// The glass it was drawn for, and the glass it is given now.
    owner: Option<usize>,
    next: Option<usize>,
    drawing: bool,
    view_proj: Mat4,
    eye: [f32; 3],
    lookup: Mat4,
    /// Its viewport in the target (x, y, width, height; pixels from the top left).
    rect: [u32; 4],
}

/// The lot's mirrors on the GPU.
pub struct Mirrors {
    quality: Quality,
    samples: u32,
    items: Vec<Item>,
    /// The policy's half of each slot (`policy::due` takes them as a slice).
    held: Vec<Option<Reflection>>,
    slots: Vec<Slot>,
    pipeline: Option<wgpu::RenderPipeline>,
    post_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    size: (u32, u32),
    /// The game minute the reflections were last told the light at: a step past it marks them.
    light: Option<f64>,
    order: Vec<usize>,
    /// The pick's scratch, a glass each.
    picks: Vec<Candidate>,
    /// Reflections drawn since start, and the draw commands of the last one (`lot.rs` fills it).
    pub reflections: u64,
    pub draws: u32,
}

/// `m` · (x, y, z, 1) of a column-major matrix.
fn clip(m: &Mat4, p: [f64; 3]) -> [f64; 4] {
    std::array::from_fn(|r| {
        f64::from(m[0][r]) * p[0]
            + f64::from(m[1][r]) * p[1]
            + f64::from(m[2][r]) * p[2]
            + f64::from(m[3][r])
    })
}

fn flat(m: &Mat4) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4])
}

fn unit(v: [f64; 3]) -> [f64; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-12);
    v.map(|x| x / l)
}

/// The mirror matrix of the plane `n · p + d = 0` (`n` of unit length), column-major.
pub fn reflection(n: [f64; 3], d: f64) -> Mat4 {
    let mut m = [[0.0f32; 4]; 4];
    for c in 0..3 {
        for r in 0..3 {
            m[c][r] = (if c == r { 1.0 } else { 0.0 } - 2.0 * n[r] * n[c]) as f32;
        }
        m[3][c] = (-2.0 * d * n[c]) as f32;
    }
    m[3][3] = 1.0;
    m
}

/// The plane `n · p + d = 0` in the space of the rigid `view`, negated: the reflected camera's (the mirror takes the
/// eye's side of the glass to the far one), kept where it is positive.
fn reflected_plane(view: &Mat4, n: [f64; 3], d: f64) -> [f64; 4] {
    let nv: [f64; 3] = std::array::from_fn(|r| (0..3).map(|k| f64::from(view[k][r]) * n[k]).sum());
    let t = [0, 1, 2].map(|k| f64::from(view[3][k]));
    let dv = d - (nv[0] * t[0] + nv[1] * t[1] + nv[2] * t[2]);
    [-nv[0], -nv[1], -nv[2], -dv]
}

/// The reflected camera's projection: `proj` (reversed-Z, `lot::perspective`) with its near plane turned into the
/// view-space plane `c` (kept where `c · v ≥ 0`): `z = w − a (c · v)`, `a` putting the far plane through the far
/// corner of the frustum on the plane's side, so the glass is at depth 1 and nothing behind it is drawn. Unchanged
/// when the eye is not behind the plane.
pub fn oblique(proj: &Mat4, c: [f64; 4]) -> Mat4 {
    let mut p = *proj;
    if c[3] >= 0.0 {
        return p;
    }
    let far = -f64::from(proj[3][2]) / f64::from(proj[2][2]);
    let q = [
        c[0].signum() * far / f64::from(proj[0][0]),
        c[1].signum() * far / f64::from(proj[1][1]),
        far,
        1.0,
    ];
    let a = far / (c[0] * q[0] + c[1] * q[1] + c[2] * q[2] + c[3]);
    for (k, col) in p.iter_mut().enumerate() {
        col[2] = (f64::from(col[3]) - a * c[k]) as f32;
    }
    p
}

impl Mirrors {
    /// The glasses `faces` (each whether it is round and its face's world matrix, the game's layout), reflected as
    /// `quality` says under the session's `key`. Each slot's frame group is made here once (the bundles bind it).
    pub fn new(
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        key: Key,
        faces: &[(bool, [f64; 16])],
        quality: Quality,
    ) -> Mirrors {
        let tp =
            |m: &[f64; 16], p: [f64; 3]| client_scene::math::transform_point(m, p[0], p[1], p[2]);
        let items = faces
            .iter()
            .map(|(round, m)| Item {
                round: *round,
                face: m.map(|x| x as f32),
                centre: tp(m, [0.0; 3]),
                normal: unit(client_scene::math::transform_normal(m, 0.0, 0.0, 1.0)),
                corners: [[-0.5, -0.5], [0.5, -0.5], [0.5, 0.5], [-0.5, 0.5]]
                    .map(|[x, y]| tp(m, [x, y, 0.0])),
                pick: Candidate {
                    distance: 0.0,
                    facing: 0.0,
                    on_screen: false,
                    slot: None,
                },
                hidden: false,
                veiled: false,
            })
            .collect();
        let buffer = |label, size: usize| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let slots = (0..SLOTS)
            .map(|_| {
                let frame = buffer("mirror frame block", size_of::<FrameBlock>());
                let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("mirror frame"),
                    layout: &layouts.scene[0],
                    entries: &[wgpu::BindGroupEntry {
                        binding: 0,
                        resource: frame.as_entire_binding(),
                    }],
                });
                Slot {
                    frame,
                    group,
                    glass: buffer("mirror glass", size_of::<GlassBlock>()),
                    target: None,
                    used: 0.0,
                    owner: None,
                    next: None,
                    drawing: false,
                    view_proj: [[0.0; 4]; 4],
                    eye: [0.0; 3],
                    lookup: [[0.0; 4]; 4],
                    rect: [0; 4],
                }
            })
            .collect();
        Mirrors {
            quality,
            samples: key.samples,
            items,
            held: vec![None; quality.count],
            slots,
            pipeline: crate::pipelines::find("mirror_glass", Pass::Main).map(|r| set.render(r)),
            post_layout: layouts.post.clone(),
            sampler: gpu.device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("mirror"),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            }),
            size: (0, 0),
            light: None,
            order: Vec::with_capacity(MAX_GLASSES),
            picks: Vec::with_capacity(MAX_GLASSES),
            reflections: 0,
            draws: 0,
        }
    }

    /// Glasses in the lot.
    pub fn count(&self) -> usize {
        self.items.len()
    }

    /// Glasses reflecting now.
    pub fn live(&self) -> usize {
        self.items.iter().filter(|i| i.pick.slot.is_some()).count()
    }

    /// The first glass's centre and normal (the bench's mirror camera).
    pub fn spot(&self) -> Option<([f64; 3], [f64; 3])> {
        self.items.first().map(|i| (i.centre, i.normal))
    }

    /// A held reflection is marked but not drawn yet: a frame is wanted when it is due, even if nothing else changes.
    pub fn waiting(&self) -> bool {
        self.held.iter().flatten().any(|r| r.dirty && r.shown)
    }

    /// The reflections drawn this frame (their slots).
    pub fn drawing(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.held.len()).filter(|&s| self.slots[s].drawing)
    }

    /// Bytes of the targets made now.
    pub fn bytes(&self) -> u64 {
        let samples = u64::from(self.samples);
        let msaa = if samples > 1 { 8 * samples } else { 0 };
        self.slots
            .iter()
            .filter_map(|s| s.target.as_ref())
            .map(|t| u64::from(t.size.0) * u64::from(t.size.1) * (8 + 4 * samples + msaa))
            .sum()
    }

    fn target(&self, gpu: &Gpu, slot: &Slot) -> Target {
        let size = size(self.quality.scale, self.size);
        let make = |format, samples, label| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    texture_binding_view_dimension: None,
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let resolved = make(FORMAT, 1, "mirror");
        // (The post layout's fourth picture is not read by the glass: the reflection again.)
        let resources = [
            wgpu::BindingResource::TextureView(&resolved),
            wgpu::BindingResource::Sampler(&self.sampler),
            slot.glass.as_entire_binding(),
            wgpu::BindingResource::TextureView(&resolved),
        ];
        let entries: Vec<_> = resources
            .into_iter()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect();
        let glass = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("mirror glass"),
            layout: &self.post_layout,
            entries: &entries,
        });
        Target {
            size,
            colour: (self.samples > 1).then(|| make(FORMAT, self.samples, "mirror msaa")),
            depth: make(DEPTH, self.samples, "mirror depth"),
            resolved,
            glass,
        }
    }

    /// Glass `i` (of `new`'s `faces`) out of sight with its thing (`hidden` when held/ridden, `veiled` when on a
    /// storey above the one in view), or back: it takes no reflection and is not drawn meanwhile. The reflections are
    /// given out again with the next frame.
    pub fn set_hidden(&mut self, i: usize, hidden: bool) {
        self.set_flag(i, |item| item.hidden = hidden);
    }

    pub fn set_veiled(&mut self, i: usize, veiled: bool) {
        self.set_flag(i, |item| item.veiled = veiled);
    }

    fn set_flag(&mut self, i: usize, set: impl FnOnce(&mut Item)) {
        if let Some(item) = self.items.get_mut(i) {
            let was = item.out();
            set(item);
            if item.out() != was {
                self.light = None;
            }
        }
    }

    /// Before the frame's cull, the game camera posed (`view`, `proj`, from `eye`): gives the reflections to the
    /// nearest glasses on screen facing the camera and decides which to draw now. `light`: the game minute and
    /// whether the rest of the light (look, walls, diag) changed: either a step past the last told marks the
    /// reflections; `size`: the render size; `now`: ms. `residents`: as posed (none until they are on the GPU).
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        gpu: &Gpu,
        now: f64,
        (view, proj): (&Mat4, &Mat4),
        eye: [f32; 3],
        size: (u32, u32),
        (minute, changed): (f64, bool),
        residents: Option<Residents>,
    ) {
        for s in &mut self.slots {
            s.drawing = false;
        }
        let count = self.held.len();
        if count == 0 || self.items.is_empty() {
            return;
        }
        let step = self.quality.step.max(1e-3);
        let mut stale = changed || self.light.is_none_or(|m| (minute - m).abs() >= step);
        if stale {
            self.light = Some(minute);
        }
        if size != self.size {
            // A new size: the targets are made again at it.
            self.size = size;
            for s in &mut self.slots {
                (s.target, s.owner) = (None, None);
            }
            stale = true;
        }
        let view_proj = mul(proj, view);
        let vp = flat(&view_proj);
        let shown = residents.map_or(0, |r| r.visible.len());
        // Nothing due: the glasses keep their reflections, and the pick waits for a frame that may draw.
        if !stale && !policy::due(&mut self.held, now, &vp, residents, shown) {
            return;
        }
        let e = eye.map(f64::from);
        let frustum = View::new(&vp, eye, 0, 0, 0).planes;
        let mut picks = std::mem::take(&mut self.picks);
        picks.clear();
        picks.extend(self.items.iter().map(|i| i.pick));
        let n = picks.len();
        for (p, item) in picks.iter_mut().zip(&self.items) {
            let (c, nn) = (item.centre, item.normal);
            let to = [0, 1, 2].map(|k| e[k] - c[k]);
            p.distance = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt();
            p.facing = to[0] * nn[0] + to[1] * nn[1] + to[2] * nn[2];
            let k = &item.corners;
            let lo = std::array::from_fn(|j| k.iter().map(|p| p[j]).fold(f64::INFINITY, f64::min));
            let hi =
                std::array::from_fn(|j| k.iter().map(|p| p[j]).fold(f64::NEG_INFINITY, f64::max));
            p.on_screen = !item.out() && policy::reaches(&frustum, lo, hi, 0.0);
            p.slot = item.pick.slot;
        }
        policy::pick(&mut picks[..n], count, &mut self.order);
        let period = if self.quality.rate > 0.0 {
            1000.0 / self.quality.rate
        } else {
            0.0
        };
        for s in 0..count {
            self.slots[s].next = None;
            if let Some(r) = &mut self.held[s] {
                r.shown = false;
            }
        }
        for (i, p) in picks.iter().enumerate().take(n) {
            self.items[i].pick = *p;
            let Some(s) = p.slot else { continue };
            if self.slots[s].target.is_none() {
                self.slots[s].target = Some(self.target(gpu, &self.slots[s]));
            }
            let slot = &mut self.slots[s];
            (slot.used, slot.next) = (now, Some(i));
            let mine = slot.owner == Some(i);
            let r = self.held[s].get_or_insert_with(Reflection::default);
            r.shown = true;
            let item = &self.items[i];
            r.view_through(item.centre, item.normal, &item.corners, e);
            r.sees_residents(residents, shown);
            // Held: drawn again at once for another glass; for its own when something changed, once due.
            if !mine || r.draw_now(now, period, stale, false, &vp, residents) {
                self.draw(s, i, (view, proj), &view_proj, e);
            }
        }
        self.picks = picks;
        for (s, slot) in self.slots.iter_mut().enumerate().take(count) {
            if slot.next.is_none() && slot.target.is_some() && now - slot.used >= KEEP_MS {
                (slot.target, slot.owner, self.held[s]) = (None, None, None);
            }
        }
    }

    /// Sets slot `s` to draw glass `i` now: its camera from the game camera's, its viewport the glass's rectangle.
    fn draw(
        &mut self,
        s: usize,
        i: usize,
        (view, proj): (&Mat4, &Mat4),
        view_proj: &Mat4,
        eye: [f64; 3],
    ) {
        let item = &self.items[i];
        let (n, c) = (item.normal, item.centre);
        let d = -(n[0] * c[0] + n[1] * c[1] + n[2] * c[2]);
        let slot = &mut self.slots[s];
        let r = self.held[s].as_mut().expect("given");
        let (tw, th) = slot.target.as_ref().expect("made").size;
        // The glass's rectangle on screen (all of it if a corner is behind the eye), padded, in the target's pixels.
        let (mut x0, mut y0, mut x1, mut y1) = (1.0f64, 1.0f64, -1.0f64, -1.0f64);
        let mut whole = false;
        for p in item.corners {
            let k = clip(view_proj, p);
            if k[3] <= 1e-6 {
                whole = true;
                break;
            }
            let (x, y) = (k[0] / k[3], k[1] / k[3]);
            (x0, x1, y0, y1) = (x0.min(x), x1.max(x), y0.min(y), y1.max(y));
        }
        if whole {
            (x0, y0, x1, y1) = (-1.0, -1.0, 1.0, 1.0);
        }
        let (tw, th) = (f64::from(tw), f64::from(th));
        // (Rows from the top: NDC y is up.)
        let px0 = (((x0.max(-1.0) + 1.0) / 2.0 * tw).floor() - PAD).max(0.0);
        let px1 = (((x1.min(1.0) + 1.0) / 2.0 * tw).ceil() + PAD).min(tw);
        let py0 = (((1.0 - y1.min(1.0)) / 2.0 * th).floor() - PAD).max(0.0);
        let py1 = (((1.0 - y0.max(-1.0)) / 2.0 * th).ceil() + PAD).min(th);
        if px1 <= px0 || py1 <= py0 {
            // (Nothing of it to draw: not marked, or it would hold a frame open.)
            r.dirty = false;
            return;
        }
        r.share = (px1 - px0) * (py1 - py0) / (tw * th);
        slot.rect = [px0, py0, px1 - px0, py1 - py0].map(|x| x as u32);
        let mut p = oblique(proj, reflected_plane(view, n, d));
        // Narrowed to the rectangle (the viewport puts it back where it was on screen).
        let (nx0, nx1) = (px0 / tw * 2.0 - 1.0, px1 / tw * 2.0 - 1.0);
        let (ny0, ny1) = (1.0 - py1 / th * 2.0, 1.0 - py0 / th * 2.0);
        let (ax, bx) = (2.0 / (nx1 - nx0), -(nx1 + nx0) / (nx1 - nx0));
        let (ay, by) = (2.0 / (ny1 - ny0), -(ny1 + ny0) / (ny1 - ny0));
        for col in &mut p {
            let w = f64::from(col[3]);
            col[0] = (ax * f64::from(col[0]) + bx * w) as f32;
            col[1] = (ay * f64::from(col[1]) + by * w) as f32;
        }
        let m = reflection(n, d);
        slot.view_proj = mul(&p, &mul(view, &m));
        let e = clip(&m, eye);
        slot.eye = [e[0] as f32, e[1] as f32, e[2] as f32];
        // The glass's lookup: world to the game camera's clip space now, to texture coordinates (rows from the top).
        for (l, v) in slot.lookup.iter_mut().zip(view_proj) {
            *l = [
                0.5 * v[0] + 0.5 * v[3],
                -0.5 * v[1] + 0.5 * v[3],
                v[2],
                v[3],
            ];
        }
        r.drawn(&flat(view_proj));
        slot.owner = Some(i);
        slot.drawing = true;
        self.reflections += 1;
    }

    /// The cull's rows of the mirror views: the reflected cameras drawn now, the others off (their lists kept).
    pub fn views(&self) -> [View; SLOTS] {
        std::array::from_fn(|s| {
            let slot = &self.slots[s];
            if slot.drawing {
                View::new(
                    &flat(&slot.view_proj),
                    slot.eye,
                    flags::SHOWN,
                    flags::HIDDEN | flags::CASTS_ONLY,
                    0,
                )
            } else {
                View {
                    flags: view::OFF,
                    ..View::default()
                }
            }
        })
    }

    /// Writes the frame blocks of the reflections drawn now (the main view's `block` from their cameras) and the
    /// glasses' blocks (seen through `view_proj` now).
    pub fn write(&self, frame: &mut crate::frame::Frame, block: &FrameBlock, view_proj: &Mat4) {
        for slot in &self.slots[..self.held.len()] {
            if slot.drawing {
                let mut b = *block;
                b.view_proj = slot.view_proj;
                let [x, y, z] = slot.eye;
                b.eye = [x, y, z, block.eye[3]];
                frame.write(&slot.frame, 0, bytemuck::bytes_of(&b));
            }
            if let Some(i) = slot.owner {
                let item = &self.items[i];
                let [r, g, b] = TINT;
                let glass = GlassBlock {
                    view_proj: *view_proj,
                    lookup: slot.lookup,
                    face: item.face,
                    tint: [r, g, b, if item.round { 1.0 } else { 0.0 }],
                };
                frame.write(&slot.glass, 0, bytemuck::bytes_of(&glass));
            }
        }
    }

    /// The frame group of slot `s` (its view's bundles bind it).
    pub fn group(&self, s: usize) -> &wgpu::BindGroup {
        &self.slots[s].group
    }

    /// Slot `s`'s pass: its targets cleared to `clear`, its viewport and scissor the glass's rectangle.
    pub fn pass<'f>(
        &self,
        frame: &'f mut crate::frame::Frame,
        s: usize,
        clear: [f64; 3],
    ) -> wgpu::RenderPass<'f> {
        const NAMES: [&str; SLOTS] = ["mirror0", "mirror1"];
        let slot = &self.slots[s];
        let t = slot.target.as_ref().expect("made");
        let mut pass = frame.pass(
            NAMES[s],
            wgpu::RenderPassDescriptor {
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: t.colour.as_ref().unwrap_or(&t.resolved),
                    depth_slice: None,
                    resolve_target: t.colour.as_ref().map(|_| &t.resolved),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: clear[0],
                            g: clear[1],
                            b: clear[2],
                            a: 1.0,
                        }),
                        store: if t.colour.is_some() {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            },
        );
        let [x, y, w, h] = slot.rect;
        pass.set_viewport(x as f32, y as f32, w as f32, h as f32, 0.0, 1.0);
        pass.set_scissor_rect(x, y, w, h);
        pass
    }

    /// Draws the glasses that show a reflection into the main pass (after the opaque phase); returns the draws.
    pub fn glass(&self, pass: &mut wgpu::RenderPass) -> u32 {
        let Some(pipeline) = &self.pipeline else {
            return 0;
        };
        let mut draws = 0;
        for slot in &self.slots[..self.held.len()] {
            let (Some(i), Some(t)) = (slot.owner, &slot.target) else {
                continue;
            };
            if self.items[i].out() {
                continue;
            }
            if draws == 0 {
                pass.set_pipeline(pipeline);
            }
            pass.set_bind_group(0, &t.glass, &[]);
            pass.draw(0..if self.items[i].round { DISC * 3 } else { 6 }, 0..1);
            draws += 1;
        }
        draws
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lot::{look_at, perspective};

    #[test]
    fn a_reflection_is_a_share_of_the_render_size_in_powers_of_two() {
        let cases = [
            (
                (1920, 1080),
                [(0.4, (1024, 512)), (0.5, (1024, 512)), (0.75, (1024, 1024))],
            ),
            (
                (960, 540),
                [(0.4, (512, 256)), (0.5, (512, 256)), (0.75, (512, 512))],
            ),
            (
                (3840, 2160),
                [
                    (0.4, (2048, 1024)),
                    (0.5, (2048, 1024)),
                    (0.75, (2048, 2048)),
                ],
            ),
            (
                (320, 180),
                [(0.4, (128, 128)), (0.5, (256, 128)), (0.75, (256, 128))],
            ),
        ];
        for (screen, scales) in cases {
            for (scale, want) in scales {
                assert_eq!(size(scale, screen), want, "{screen:?} at {scale}");
            }
        }
    }

    /// The reflected camera through a glass facing −z at z = 2 seen from z = −6: the glass's plane is at depth 1,
    /// the room in front of it inside 0..1, what is behind it clipped, and a point in the room is drawn where the eye
    /// sees its mirror image behind the glass.
    #[test]
    fn the_reflected_view_starts_at_the_glass() {
        let eye = [0.5f32, 1.6, -6.0];
        let view = look_at(eye, [0.0, 1.2, 2.0]);
        let proj = perspective(0.9, 16.0 / 9.0, 0.1, 500.0);
        let (n, d) = ([0.0, 0.0, -1.0], 2.0);
        let m = reflection(n, d);
        let p = oblique(&proj, reflected_plane(&view, n, d));
        let vp = mul(&p, &mul(&view, &m));
        let depth = |q: [f64; 3]| {
            let k = clip(&vp, q);
            (k[2] / k[3], k[3])
        };
        for q in [[0.0, 1.0, 2.0], [0.3, 1.8, 2.0], [-0.4, 0.6, 2.0]] {
            let (z, w) = depth(q);
            assert!(w > 0.0 && (z - 1.0).abs() < 1e-4, "{q:?} on the glass: {z}");
        }
        for q in [[0.0, 1.0, 0.0], [1.0, 0.5, -3.0], [0.0, 1.5, -20.0]] {
            let (z, w) = depth(q);
            assert!(w > 0.0 && z > 0.0 && z < 1.0, "{q:?} in the room: {z}");
        }
        let (z, _) = depth([0.0, 1.0, 3.0]);
        assert!(z > 1.0, "behind the glass: {z}");
        let main = mul(&proj, &view);
        let (a, b) = (clip(&vp, [0.4, 1.1, -1.0]), clip(&main, [0.4, 1.1, 5.0]));
        for k in 0..2 {
            assert!(
                (a[k] / a[3] - b[k] / b[3]).abs() < 1e-4,
                "{a:?} against {b:?}"
            );
        }
    }

    /// A red ball behind the camera, a glass before it, drawn through the renderer (Medium): the glass shows the ball
    /// where the eye sees its mirror image, and nothing red is there without the mirrors; the reflection draws fewer
    /// batches than the main view, is held once drawn (an equal frame is equal), and nothing is made in play.
    #[test]
    fn a_glass_shows_what_is_in_front_of_it() {
        use crate::gpu::measure::tests::{ball, renderer};
        use crate::lot::{Camera, Kind, Light, Lot, Part, Scene, Surface};
        use crate::pipelines::How;
        use client_base::render_types::{Shading, WallMode};
        use client_scene::model_parts_b::MirrorFace;
        let (w, h) = (512, 288);
        let Some(mut renderer) = renderer(w, h) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let camera = Camera {
            eye: [0.0, 1.5, -4.0],
            target: [0.0, 1.2, 2.0],
            fov: 0.9,
            near: 0.1,
            far: 400.0,
        };
        let light = Light {
            minute: 12.0 * 60.0,
            shading: Shading::Classic,
            diag: Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        let at = |x: f64, y: f64, z: f64| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15], m[12], m[13], m[14]) = (1.0, 1.0, 1.0, 1.0, x, y, z);
            m
        };
        let mut shoot = |count: usize| {
            let mut scene = Scene {
                mirror_quality: Quality {
                    count,
                    scale: 0.5,
                    rate: 10.0,
                    step: 0.5,
                },
                ..Scene::default()
            };
            let plain = scene.surface(Surface::plain(0.8, 0.0));
            let lawn = scene.ground([0.0; 3], [20.0; 2], plain, [90, 140, 60, 255]);
            scene.place(lawn, &at(0.0, 0.0, 0.0), flags::SHOWN);
            let (vertices, mut indices) = ball(16, 0.8, [230, 20, 20, 255]);
            // (Each front wound against its normal, as the lot's meshes are.)
            for t in indices.as_chunks_mut::<3>().0 {
                let p = |i: u32| vertices[i as usize].position.map(f64::from);
                let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
                let (u, v) = (
                    [0, 1, 2].map(|k| b[k] - a[k]),
                    [0, 1, 2].map(|k| c[k] - a[k]),
                );
                let e = [
                    u[1] * v[2] - u[2] * v[1],
                    u[2] * v[0] - u[0] * v[2],
                    u[0] * v[1] - u[1] * v[0],
                ];
                if e[0] * a[0] + e[1] * a[1] + e[2] * a[2] > 0.0 {
                    t.swap(1, 2);
                }
            }
            scene.templates.push(vec![Part {
                kind: Kind::Opaque,
                vertices,
                indices,
                cuts: Vec::new(),
            }]);
            scene.place(1, &at(1.5, 1.2, -5.0), flags::SHOWN | flags::CASTS_SUN);
            // The glass: 2 × 1.5 m at z = 2, facing the camera (−z).
            scene.templates.push(Vec::new());
            let mut face = [0.0; 16];
            (face[0], face[5], face[10], face[15]) = (-2.0, 1.5, -1.0, 1.0);
            (face[12], face[13], face[14]) = (0.0, 1.2, 2.0);
            scene.mirrors.push((
                2,
                MirrorFace {
                    round: false,
                    matrix: face,
                },
            ));
            scene.place(2, &at(0.0, 0.0, 0.0), flags::SHOWN);
            let sun = crate::lot::test_sun(&mut renderer, [0.0, 1.0, 0.0], 8.0);
            let mut lot = Lot::new(
                &renderer.gpu,
                &layouts,
                &set,
                &scene,
                &[],
                [0.0, 1.0, 0.0],
                8.0,
                sun,
            )
            .expect("made");
            renderer.gate.scene_changed();
            renderer.frame(16.0, 0.0, |frame| lot.draw(frame, &camera, &light, (w, h)));
            let gpu = &renderer.gpu;
            let texture = gpu.stand_in().expect("no canvas: the stand-in");
            let read = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(w * h * 4),
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                texture.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &read,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            gpu.queue.submit([encoder.finish()]);
            read.slice(..)
                .map_async(wgpu::MapMode::Read, |r| r.unwrap());
            gpu.device
                .poll(wgpu::PollType::wait_indefinitely())
                .unwrap();
            let px = read.slice(..).get_mapped_range().unwrap().to_vec();
            let bgra = matches!(
                gpu.format,
                wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
            );
            // The picture, to judge by eye: target/tmp/mirror-<count>.png.
            let rgba: Vec<u8> = px
                .chunks(4)
                .flat_map(|c| {
                    if bgra {
                        [c[2], c[1], c[0], 255]
                    } else {
                        [c[0], c[1], c[2], 255]
                    }
                })
                .collect();
            let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../target/tmp");
            std::fs::create_dir_all(&dir).unwrap();
            let file = std::fs::File::create(dir.join(format!("mirror-{count}.png"))).unwrap();
            let mut png = png::Encoder::new(std::io::BufWriter::new(file), w, h);
            png.set_color(png::ColorType::Rgba);
            png.write_header().unwrap().write_image_data(&rgba).unwrap();
            // Where the eye sees the ball's image (1.5, 1.2, 9) in the glass: (0.69, 1.36, 2).
            let vp = mul(
                &perspective(camera.fov, w as f32 / h as f32, camera.near, camera.far),
                &look_at(camera.eye, camera.target),
            );
            let k = clip(&vp, [6.0 * 1.5 / 13.0, 1.5 - 6.0 * 0.3 / 13.0, 2.0]);
            let (x, y) = (
                (k[0] / k[3] * 0.5 + 0.5) * f64::from(w),
                (0.5 - k[1] / k[3] * 0.5) * f64::from(h),
            );
            let o = ((y as u32 * w + x as u32) * 4) as usize;
            let c = [px[o], px[o + 1], px[o + 2]];
            let rgb = if bgra { [c[2], c[1], c[0]] } else { c };
            let held = (
                lot.same(&camera, &light, (w, h)),
                lot.draws.0,
                lot.mirrors.draws,
            );
            (rgb, held, lot.mirrors.reflections)
        };
        let (with, (held, main, reflected), drawn) = shoot(1);
        let (without, _, none) = shoot(0);
        assert_eq!(
            (drawn, none),
            (1, 0),
            "one reflection drawn, none without mirrors"
        );
        assert!(
            with[0] > 120 && with[0] > with[1] * 2 && with[0] > with[2] * 2,
            "the ball in the glass: {with:?}"
        );
        assert!(
            without[0] < without[1] + 40,
            "no ball without the mirrors: {without:?}"
        );
        assert!(held, "a still frame is the same");
        assert!(
            reflected > 0 && reflected <= main,
            "{reflected} draws against the main view's {main}"
        );
        assert_eq!(crate::pipelines::made_in_play(), 0);
    }

    #[test]
    fn mirror_item_hidden_and_veiled_stay_independent() {
        let mut item = Item {
            round: false,
            face: [0.0; 16],
            centre: [0.0; 3],
            normal: [0.0, 0.0, 1.0],
            corners: [[0.0; 3]; 4],
            pick: Candidate {
                distance: 0.0,
                facing: 0.0,
                on_screen: false,
                slot: None,
            },
            hidden: false,
            veiled: false,
        };
        assert!(!item.out());
        item.veiled = true;
        assert!(item.out());
        item.hidden = false;
        assert!(item.out(), "unhiding under a veil keeps the glass out");
        item.hidden = true;
        item.veiled = false;
        assert!(item.out(), "lifting the veil keeps a hidden glass out");
        item.hidden = false;
        assert!(!item.out());
    }

    #[test]
    fn hidden_and_veiled_glass_stay_independent() {
        use crate::gpu::measure::tests::renderer;
        use crate::lot::{Camera, Kind, Light, Lot, Part, Scene, Surface};
        use crate::pipelines::How;
        use client_base::render_types::{Shading, WallMode};

        let Some(mut renderer) = renderer(160, 90) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene {
            mirror_quality: Quality::of(&renderer.quality.settings, renderer.diag),
            ..Default::default()
        };
        let slot = scene.surface(Surface::plain(0.5, 0.0));
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: vec![crate::gpu::meshes::Vertex {
                position: [0.0, 0.0, 0.0],
                normal: [0, 32767, 0],
                slot,
                colour: [255; 4],
                uv: [0.0; 2],
            }],
            indices: vec![0, 0, 0],
            cuts: Vec::new(),
        }]);
        let mut face = [0.0; 16];
        (face[0], face[5], face[10], face[15]) = (1.0, 1.0, 1.0, 1.0);
        scene.mirrors.push((
            0,
            client_scene::model_parts_b::MirrorFace {
                matrix: face,
                round: false,
            },
        ));
        scene.place(0, &face, crate::gpu::instances::flags::SHOWN);
        let sun = crate::lot::test_sun(&mut renderer, [0.0; 3], 10.0);
        let mut lot = Lot::new(
            &renderer.gpu,
            &layouts,
            &set,
            &scene,
            &[],
            [0.0; 3],
            10.0,
            sun,
        )
        .expect("made");

        assert!(!lot.mirrors.items[0].out());
        lot.set_veiled(0, true);
        assert!(lot.mirrors.items[0].out());
        lot.set_placement_hidden(0, false);
        assert!(
            lot.mirrors.items[0].out(),
            "showing placement under veil keeps mirror hidden"
        );
        lot.set_placement_hidden(0, true);
        lot.set_veiled(0, false);
        assert!(
            lot.mirrors.items[0].out(),
            "held placement stays hidden after veil lifts"
        );
        lot.set_placement_hidden(0, false);
        assert!(!lot.mirrors.items[0].out());

        // Smoke frame check so Light/Camera imports remain exercised.
        let camera = Camera {
            eye: [0.0, 1.0, 3.0],
            target: [0.0, 0.0, 0.0],
            fov: 0.9,
            near: 0.1,
            far: 100.0,
        };
        let light = Light {
            minute: 600.0,
            shading: Shading::Soft,
            diag: crate::frame::Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        lot.plan(&mut renderer.budget, &light);
        renderer.frame(16.0, 0.0, |f| lot.draw(f, &camera, &light, (160, 90)));
    }
}
