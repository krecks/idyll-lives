//! The sun's shadow map on the GPU (RUST-PLAN.md 2.1 passes 5a and 5b, 6.6 row 8, R-08; `render/pc/sunShadows.ts`).
//!
//! **Fit.** The map covers a fixed square round the viewed lot (`Square`, `fit`): nothing of the eye is in it, its
//! middle is snapped to whole texels across the light, and along the light it holds whatever can cast into it (the
//! square and `CASTER_REACH` round it, as high and as low as its casters go). It is fitted again only when the
//! still casters' picture is drawn again; between two such redraws the matrix is the same bits, so orbiting, and
//! what moves on its own, change nothing in it.
//!
//! **Still / movers.** The still casters are drawn into a picture of their own (5a); a redraw copies it into the
//! map and draws what moves (`flags::MOVER`) over it (5b). Depths are depths whatever order they are drawn in: the
//! map equals one drawn at once. `?diag=wholeshadows` keeps no picture and draws everything every time.
//!
//! **When.** `policy::sun::SunShadows` says what a redraw draws and counts why; the frame's budgeter says in which
//! frame: the picture is a heavy job (urgent for the sun's turn, the walls, a thing placed), the movers a light one,
//! both at the preset's `shadowRate`. A caster's row written while its old or its new sphere is within reach of the
//! square asks for it (`wrote`): no walk over draws, and what moves across town leaves the map as it is.
//!
//! Shadow views measure LOD distances from the square's middle (`View::lod`), never from the eye, and their
//! pipelines ignore the wall-cut stream (R-03's table): the whole house casts. The edge's fade is `lit.wgsl`'s.

use crate::budget::{Budget, JobId};
use crate::device::Gpu;
use crate::frame::{Diag, Frame};
use crate::gpu::Core;
use crate::gpu::cull::{View, view};
use crate::gpu::draws::Issued;
use crate::gpu::instances::flags;
use crate::pipelines::DEPTH;
use crate::policy::sun::{CASTER_REACH, Still, SunShadows};
use crate::units::Mat4;
use client_base::quality::QualitySettings;
use client_scene::environment::{XYZ, sun_turned};

/// The sun's views among the cull's: the still casters, then what moves.
pub const VIEWS: usize = 2;
/// How far (m) over the highest caster in reach something that moves may rise and still cast.
const MOVER_HEIGHT: f64 = 3.0;

/// The square the map covers: its middle on the ground (game space), its half side (m), and how far the land in it
/// rises or falls from the middle at most (the map reaches that much further).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Square {
    pub centre: [f32; 3],
    pub radius: f32,
    pub relief: f32,
}

/// The light's view of `square` for light travelling `way` (unit): the world to the map's clip space (reversed-Z,
/// 1 nearest the sun), `texels` a side. Across the light the map lies `radius + relief` m either side of the
/// square's middle, snapped to whole texels (a square that moves keeps its texels' places in the world); along it,
/// it holds the square and `CASTER_REACH` round it from `low` to `high` (game y), 0.1 m to spare.
pub fn fit(square: &Square, way: [f64; 3], texels: u32, low: f64, high: f64) -> Mat4 {
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    // (The game's left-handed view, as `lot::look_at`: x right, y up, z along the light.)
    let up = if way[1].abs() > 0.999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let r = cross(up, way);
    let len = dot(r, r).sqrt();
    let r = r.map(|x| x / len);
    let u = cross(way, r);
    let half = f64::from(square.radius + square.relief);
    let texel = 2.0 * half / f64::from(texels);
    let c = square.centre.map(f64::from);
    let snap = |x: f64| (x / texel).round() * texel;
    let (cx, cy) = (snap(dot(r, c)), snap(dot(u, c)));
    let reach = f64::from(square.radius) + CASTER_REACH;
    let (mut near, mut far) = (f64::INFINITY, f64::NEG_INFINITY);
    for corner in 0..8 {
        let side = |bit: u32| {
            if corner >> bit & 1 == 0 {
                -reach
            } else {
                reach
            }
        };
        let y = if corner >> 2 & 1 == 0 { low } else { high };
        let d = dot(way, [c[0] + side(0), y, c[2] + side(1)]);
        near = near.min(d - 0.1);
        far = far.max(d + 0.1);
    }
    let depth = far - near;
    let col = |k: usize| {
        [
            (r[k] / half) as f32,
            (u[k] / half) as f32,
            (-way[k] / depth) as f32,
            0.0,
        ]
    };
    [
        col(0),
        col(1),
        col(2),
        [
            (-cx / half) as f32,
            (-cy / half) as f32,
            (far / depth) as f32,
            1.0,
        ],
    ]
}

/// The bounds sphere of instance `id` as its row stands (game space).
pub fn sphere(core: &Core, id: u32) -> [f32; 4] {
    let row = core.instances.get(id);
    let s = core.meshes.row(row.mesh).sphere;
    let p = row.point([s[0], s[1], s[2]]);
    [p[0], p[1], p[2], s[3] * row.scale2().sqrt()]
}

/// A pass that draws depths into `view`.
fn depth_pass(view: &wgpu::TextureView, load: wgpu::LoadOp<f32>) -> wgpu::RenderPassDescriptor<'_> {
    wgpu::RenderPassDescriptor {
        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
            view,
            depth_ops: Some(wgpu::Operations {
                load,
                store: wgpu::StoreOp::Store,
            }),
            stencil_ops: None,
        }),
        ..Default::default()
    }
}

/// What a frame draws of the map.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Redraw {
    None,
    /// The picture copied in, what moves over it.
    Movers,
    /// The still casters' picture first, and why.
    Whole(Still),
}

pub struct SunShadow {
    /// What a redraw draws, and the counts of why (`draws`).
    pub policy: SunShadows,
    /// Instance flags that never cast the sun's shadow in this session, besides `HIDDEN` (the owner's class bits
    /// for what the preset leaves out: `landscapeShadows`, `streetShadows`, `characterShadows`).
    pub skip: u32,
    /// Bumped whenever a still caster within reach changed (`wrote`).
    pub still_version: u32,
    /// Draw commands of the last frame: the still casters' picture, what moves.
    pub draws: (u32, u32),
    texels: u32,
    map: wgpu::Texture,
    map_view: wgpu::TextureView,
    /// The still casters' picture (none with `?diag=wholeshadows`: the map is drawn at once).
    still: Option<(wgpu::Texture, wgpu::TextureView)>,
    square: Square,
    /// `?diag=noshadows`: nothing is drawn, everything is lit.
    off: bool,
    /// The budgeter's jobs: the picture (heavy), what moves.
    jobs: (JobId, JobId),
    /// The picture's redraw is urgent (not held to the rate).
    urgent: bool,
    /// The light's way the map was last fitted for, and the fit.
    fitted: Option<[f64; 3]>,
    proj: Mat4,
    now: Redraw,
}

impl SunShadow {
    /// The map at the preset's size, redrawn through `budget` at the preset's rate; `diag`: `noshadows`,
    /// `wholeshadows`. Until `set_square` it covers 30 m round the origin.
    pub fn new(gpu: &Gpu, budget: &mut Budget, q: &QualitySettings, diag: Diag) -> SunShadow {
        let texels = (q.shadow_map_size as u32).clamp(1024, 4096);
        let off = diag.has("noshadows");
        let texture = |label, side: u32, usage| {
            let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            (texture, view)
        };
        // (Without shadows a texel that is never read stands in for the map.)
        let (map, map_view) = texture(
            "sun map",
            if off { 1 } else { texels },
            wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::COPY_SRC,
        );
        // (The rate is the budgeter's: the policy asks at once.)
        let mut policy = SunShadows::new(0.0);
        policy.still = !diag.has("wholeshadows");
        let still = (policy.still && !off)
            .then(|| texture("sun still casters", texels, wgpu::TextureUsages::COPY_SRC));
        let square = Square {
            centre: [0.0; 3],
            radius: 30.0,
            relief: 0.0,
        };
        let mut sun = SunShadow {
            policy,
            skip: 0,
            still_version: 0,
            draws: (0, 0),
            texels,
            map,
            map_view,
            still,
            square,
            off,
            jobs: (
                budget.add("sun still", q.shadow_rate, true),
                budget.add("sun movers", q.shadow_rate, false),
            ),
            urgent: true,
            fitted: None,
            proj: fit(&square, [0.0, -1.0, 0.0], texels, 0.0, 1.0),
            now: Redraw::None,
        };
        sun.set_square(square);
        sun
    }

    /// The square round the viewed lot (or round where the camera roams). Drawn again at once.
    pub fn set_square(&mut self, square: Square) {
        self.square = square;
        let [x, _, z] = square.centre.map(f64::from);
        self.policy.set_square(x, z, f64::from(square.radius), 0.0);
        self.urgent = true;
    }

    /// Something in the map changed: the still casters' picture is drawn again; `urgent` (the sun, the walls, a
    /// thing placed) in the next frame free for it, else at the shadow rate.
    pub fn moved(&mut self, urgent: bool) {
        self.policy.moved(true, 0.0);
        self.urgent |= urgent;
    }

    /// What moves on its own moved where it casts into the map: drawn again at the shadow rate, over the picture.
    pub fn posed(&mut self) {
        self.policy.posed(0.0);
    }

    /// A caster's row was written (`flags`: the row's): `old` and `new` are its bounds spheres before and after
    /// (None: it was not there or was hidden; it is gone or hidden now). It asks for a redraw only while one of
    /// them is within `CASTER_REACH` of the square: of the picture when it is a still caster (`urgent` as `moved`),
    /// else of what moves.
    pub fn wrote(
        &mut self,
        old: Option<[f32; 4]>,
        new: Option<[f32; 4]>,
        flags: u32,
        urgent: bool,
    ) {
        if flags & flags::CASTS_SUN == 0 || flags & self.skip != 0 {
            return;
        }
        let near = |s: Option<[f32; 4]>| {
            s.is_some_and(|s| {
                self.policy
                    .reaches(f64::from(s[0]), f64::from(s[2]), f64::from(s[3]))
            })
        };
        if !near(old) && !near(new) {
            return;
        }
        if flags & flags::MOVER != 0 {
            self.posed();
        } else {
            self.still_version += 1;
            self.moved(urgent);
        }
    }

    /// Moves instance `id` of `core`, telling the map (`wrote`).
    pub fn set_transform(&mut self, core: &mut Core, id: u32, rows: [[f32; 4]; 3], urgent: bool) {
        let old = sphere(core, id);
        core.instances.set_transform(id, rows);
        let flags = core.instances.get(id).flags;
        let there = |s| (flags & flags::HIDDEN == 0).then_some(s);
        self.wrote(there(old), there(sphere(core, id)), flags, urgent);
    }

    /// Hides or shows instance `id` of `core`, telling the map (`wrote`).
    pub fn set_hidden(&mut self, core: &mut Core, id: u32, hidden: bool, urgent: bool) {
        let was = core.instances.get(id).flags;
        if (was & flags::HIDDEN != 0) == hidden {
            return;
        }
        core.instances.set_hidden(id, hidden);
        let s = Some(sphere(core, id));
        let (old, new) = if hidden { (s, None) } else { (None, s) };
        self.wrote(old, new, was, urgent);
    }

    /// Before the renderer's frame: the light comes from `sun` (unit, towards it) now. A turn of 0.25° since the
    /// map was fitted draws the picture again; a redraw that is asked for is put to the budgeter.
    pub fn plan(&mut self, budget: &mut Budget, sun: [f32; 3]) {
        if self.off {
            return;
        }
        let xyz = |v: [f64; 3]| XYZ {
            x: v[0],
            y: v[1],
            z: v[2],
        };
        let way = sun.map(|s| -f64::from(s));
        if self
            .fitted
            .is_none_or(|was| sun_turned(&xyz(way), &xyz(was)))
        {
            self.moved(true);
        }
        if !self.policy.waiting() {
            return;
        }
        if !self.policy.whole() {
            budget.want(&self.jobs.1);
        } else if self.urgent {
            budget.urgent(&self.jobs.0);
        } else {
            budget.want(&self.jobs.0);
        }
    }

    /// In the frame, before the cull: what the map draws in it, as the cull's two views (the still casters, what
    /// moves; `view::OFF` where nothing is drawn). The map is fitted to `sun` (as `plan`) and `core`'s casters when
    /// the picture is drawn again.
    pub fn begin(&mut self, frame: &Frame, cores: &[&Core], sun: [f32; 3]) -> [View; VIEWS] {
        self.now = Redraw::None;
        self.draws = (0, 0);
        let whole = self.policy.whole();
        let due = frame
            .jobs
            .has(if whole { &self.jobs.0 } else { &self.jobs.1 });
        let redraw = !self.off && due && self.policy.take_redraw();
        if redraw && whole {
            self.refit(cores, sun.map(|s| -f64::from(s)));
        }
        let flat: [f32; 16] = std::array::from_fn(|i| self.proj[i / 4][i % 4]);
        if redraw {
            // (The map is made once: a lost device makes everything again.)
            self.now = match self.policy.still_pass(&flat, 1, &[]) {
                Some(why) => Redraw::Whole(why),
                None => Redraw::Movers,
            };
        }
        let way = self.fitted.unwrap_or([0.0, -1.0, 0.0]).map(|x| x as f32);
        let split = self.still.is_some();
        let view = |need: u32, skip: u32, on: bool| {
            let off = if on { 0 } else { view::OFF };
            let mut v = View::new(&flat, way, need, skip | self.skip, view::ORTHO | off);
            // (LOD by the distance from the square's middle, never from the eye: orbiting changes nothing.)
            let [x, y, z] = self.square.centre;
            v.lod = [x, y, z, 1.0];
            v
        };
        let still_skip = flags::HIDDEN | if split { flags::MOVER } else { 0 };
        [
            view(
                flags::CASTS_SUN,
                still_skip,
                matches!(self.now, Redraw::Whole(_)),
            ),
            view(
                flags::CASTS_SUN | flags::MOVER,
                flags::HIDDEN,
                split && self.now != Redraw::None,
            ),
        ]
    }

    /// The map's fit for light travelling `way`: as high and low as the casters within reach go.
    fn refit(&mut self, cores: &[&Core], way: [f64; 3]) {
        let c = self.square.centre.map(f64::from);
        let relief = f64::from(self.square.relief);
        let reach = f64::from(self.square.radius) + CASTER_REACH;
        let (mut low, mut high) = (c[1] - relief, c[1] + relief);
        // shortcut: every row is looked at, each time the picture is drawn again (a few times a second at most); a
        // town's rows want only the regions that touch the square (R-17).
        for (core, row) in cores
            .iter()
            .flat_map(|c| c.instances.table.rows.iter().map(move |r| (c, r)))
        {
            if row.flags & (flags::CASTS_SUN | flags::HIDDEN) != flags::CASTS_SUN
                || row.flags & self.skip != 0
            {
                continue;
            }
            let s = core.meshes.row(row.mesh).sphere;
            let p = row.point([s[0], s[1], s[2]]).map(f64::from);
            let r = f64::from(s[3] * row.scale2().sqrt());
            if (p[0] - c[0]).abs() <= reach + r && (p[2] - c[2]).abs() <= reach + r {
                low = low.min(p[1] - r);
                high = high.max(p[1] + r);
            }
        }
        self.proj = fit(&self.square, way, self.texels, low, high + MOVER_HEIGHT);
        self.fitted = Some(way);
        self.urgent = false;
    }

    /// The sun's passes (after the cull): `casters` draws view 0 (the still casters) or 1 (what moves) of `begin`'s
    /// into the pass it is given.
    pub fn draw(
        &mut self,
        frame: &mut Frame,
        mut casters: impl FnMut(&mut wgpu::RenderPass, usize) -> Issued,
    ) {
        let why = match self.now {
            Redraw::None => return,
            Redraw::Movers => None,
            Redraw::Whole(why) => {
                // 5a: the still casters (with no picture kept: every caster, into the map).
                let target = self.still.as_ref().map_or(&self.map_view, |s| &s.1);
                let mut pass =
                    frame.pass("sun still", depth_pass(target, wgpu::LoadOp::Clear(0.0)));
                self.draws.0 = casters(&mut pass, 0).draws;
                Some(why)
            }
        };
        if let Some((still, _)) = &self.still {
            // 5b: the picture into the map, then what moves over it.
            frame.encoder.copy_texture_to_texture(
                still.as_image_copy(),
                self.map.as_image_copy(),
                self.map.size(),
            );
            let mut pass = frame.pass("sun movers", depth_pass(&self.map_view, wgpu::LoadOp::Load));
            self.draws.1 = casters(&mut pass, 1).draws;
        }
        frame.sun_drew(self.draws.0 + self.draws.1, why);
    }

    /// The map, for the scene's maps group.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.map_view
    }

    /// What `FrameBlock::set_sun_map` takes: the world to the map's clip space, its texels a side, the square's half
    /// side (m), and how strong the shadows are (0 with `?diag=noshadows`).
    pub fn block(&self) -> (Mat4, u32, f32, f32) {
        let strength = if self.off { 0.0 } else { 1.0 };
        (self.proj, self.texels, self.square.radius, strength)
    }

    /// GPU bytes held: the map and the still casters' picture.
    pub fn bytes(&self) -> u64 {
        let side = u64::from(self.map.width());
        side * side * 4 * (1 + u64::from(self.still.is_some()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::Renderer;
    use crate::gpu::instances::InstanceRow;
    use crate::gpu::measure::tests::{ball, renderer};
    use crate::lot::{Camera, Kind, Light, Lot, Part, Scene, Surface};
    use crate::pipelines::{How, Key, Layouts, Set};
    use client_base::render_types::Shading;

    const SQUARE: Square = Square {
        centre: [100.0, 0.0, -40.0],
        radius: 12.0,
        relief: 0.0,
    };

    fn clip(m: &Mat4, p: [f64; 3]) -> [f64; 3] {
        std::array::from_fn(|r| {
            (0..3).map(|k| f64::from(m[k][r]) * p[k]).sum::<f64>() + f64::from(m[3][r])
        })
    }

    /// The fit holds the square's middle at the map's, on whole texels wherever the square is, and everything
    /// within reach in its depth, nearer the sun the larger.
    #[test]
    fn the_fit_holds_the_square_on_whole_texels() {
        let v = [0.35f64, -0.8, 0.25];
        let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        let way = v.map(|x| x / l);
        let m = fit(&SQUARE, way, 1024, -2.0, 9.0);
        let c = SQUARE.centre.map(f64::from);
        let texel = 2.0 / 1024.0;
        // The middle is within half a texel of the map's.
        let mid = clip(&m, c);
        assert!(mid[0].abs() <= texel / 2.0 + 1e-6 && mid[1].abs() <= texel / 2.0 + 1e-6);
        // The world's origin falls on a texel's corner: texels keep their places wherever the square is.
        let origin = clip(&m, [0.0; 3]);
        for across in &origin[..2] {
            let texels = across / texel;
            assert!((texels - texels.round()).abs() < 2e-3, "{texels}");
        }
        // A point at the square's half side across the light lies at the map's edge.
        let across = [way[2], 0.0, -way[0]].map(|x| x / (way[0] * way[0] + way[2] * way[2]).sqrt());
        let edge = clip(&m, [c[0] + across[0] * 12.0, 0.0, c[2] + across[2] * 12.0]);
        assert!(((edge[0] - mid[0]).abs() - 1.0).abs() < 1e-4, "{edge:?}");
        // Everything that can cast into the square is in the depth: the reach's corners, low and high.
        let reach = f64::from(SQUARE.radius) + CASTER_REACH;
        for i in 0..8 {
            let s = |bit: u32| if i >> bit & 1 == 0 { -reach } else { reach };
            let y = if i >> 2 & 1 == 0 { -2.0 } else { 9.0 };
            let z = clip(&m, [c[0] + s(0), y, c[2] + s(1)])[2];
            assert!((0.0..=1.0).contains(&z), "{z}");
        }
        let nearer = clip(&m, [c[0] - way[0], c[1] - way[1], c[2] - way[2]]);
        assert!(nearer[2] > mid[2]);
    }

    struct Stage {
        renderer: Renderer,
        lot: Lot,
        light: Light,
        now: f64,
    }

    /// The instance of the ball that moves (the lot's instances are its copies in order, a part each here).
    const MOVER: u32 = 3;

    fn at(x: f32, y: f32, z: f32) -> [f64; 16] {
        let mut m = [0.0; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        (m[12], m[13], m[14]) = (f64::from(x), f64::from(y), f64::from(z));
        m
    }

    /// A lawn, two balls that stand (one only casts) and one that moves, in a lot whose map is 12 m round it.
    fn stage(diag: &[&str]) -> Option<Stage> {
        let mut renderer = renderer(320, 180)?;
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        let lawn = scene.ground(SQUARE.centre, [40.0; 2], plain, [90, 140, 60, 255]);
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
            cuts: Vec::new(),
        }]);
        let [x, _, z] = SQUARE.centre;
        scene.place(lawn, &at(0.0, 0.0, 0.0), flags::SHOWN);
        scene.place(1, &at(x, 0.5, z), flags::SHOWN | flags::CASTS_SUN);
        scene.place(1, &at(x + 3.0, 2.5, z), flags::CASTS_SUN);
        scene.place(
            1,
            &at(x - 3.0, 0.5, z + 1.0),
            flags::SHOWN | flags::CASTS_SUN | flags::MOVER,
        );
        let mut sun = SunShadow::new(
            &renderer.gpu,
            &mut renderer.budget,
            &renderer.quality.settings,
            Diag::from_names(diag.iter().copied()),
        );
        sun.set_square(SQUARE);
        let lot = Lot::new(
            &renderer.gpu,
            &layouts,
            &set,
            &scene,
            &[],
            SQUARE.centre,
            12.0,
            sun,
        )
        .expect("made");
        let light = Light {
            minute: 10.0 * 60.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
            walls: client_base::render_types::WallMode::Cutaway,
            page: false,
        };
        Some(Stage {
            renderer,
            lot,
            light,
            now: 0.0,
        })
    }

    impl Stage {
        /// A frame `step` ms on, seen from `alpha` round the lot.
        fn frame(&mut self, alpha: f32, step: f64) {
            self.now += step;
            let [x, _, z] = SQUARE.centre;
            let camera = Camera {
                eye: [x + 14.0 * alpha.cos(), 9.0, z + 14.0 * alpha.sin()],
                target: SQUARE.centre,
                fov: 0.7,
                near: 0.3,
                far: 400.0,
            };
            let Stage {
                renderer,
                lot,
                light,
                now,
            } = self;
            lot.plan(&mut renderer.budget, light);
            renderer.gate.scene_changed();
            renderer.frame(*now, 0.0, |frame| {
                lot.draw(frame, &camera, light, (320, 180))
            });
        }

        /// The ball that moves, put `x` m from the middle.
        fn pose(&mut self, x: f32) {
            let [cx, _, cz] = SQUARE.centre;
            let m = at(cx + x, 0.5, cz + 1.0).map(|v| v as f32);
            self.lot
                .sun
                .set_transform(&mut self.lot.core, MOVER, InstanceRow::rows_of(&m), false);
        }

        /// The map's depths, read back.
        fn map(&self) -> Vec<u8> {
            let gpu = &self.renderer.gpu;
            let sun = &self.lot.sun;
            let side = sun.map.width();
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: None,
                size: u64::from(side) * u64::from(side) * 4,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_texture_to_buffer(
                sun.map.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(side * 4),
                        rows_per_image: None,
                    },
                },
                sun.map.size(),
            );
            gpu.queue.submit([encoder.finish()]);
            buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            buffer
                .slice(..)
                .get_mapped_range()
                .expect("mapped")
                .to_vec()
        }

        fn counts(&self) -> (u32, u32) {
            let d = &self.lot.sun.policy.draws;
            (d.whole, d.moving)
        }
    }

    /// Texels that hold a caster (the map is cleared to 0, the far end).
    fn covered(map: &[u8]) -> usize {
        map.as_chunks::<4>()
            .0
            .iter()
            .filter(|t| **t != [0; 4])
            .count()
    }

    /// Orbiting draws nothing of the map again, and the map kept through it is, bit for bit, the one a full redraw
    /// makes: with the picture kept, and with none (`?diag=wholeshadows`).
    #[test]
    fn orbiting_keeps_a_map_equal_to_a_full_redraw() {
        let Some(mut s) = stage(&[]) else {
            return;
        };
        s.frame(0.3, 100.0);
        assert_eq!(s.counts(), (1, 0));
        assert_eq!(
            s.lot.sun.draws,
            (1, 1),
            "the standing balls, then the mover"
        );
        // A second of orbiting at 120 Hz.
        for f in 0..120 {
            s.frame(0.3 + f as f32 * 0.05, 1000.0 / 120.0);
        }
        assert_eq!(s.counts(), (1, 0), "no redraw while only the eye moves");
        assert_eq!(s.lot.sun.draws, (0, 0));
        assert_eq!(s.renderer.stats.last.sun, 0);
        let kept = s.map();
        assert!(covered(&kept) > 1000, "the balls are in the map");
        // The same map drawn again in full, from where the eye is now.
        s.lot.sun.moved(true);
        s.frame(6.3, 100.0);
        assert_eq!(s.counts(), (2, 0));
        assert_eq!(s.renderer.stats.last.sun, 2 + Still::Moved as u8);
        assert!(s.map() == kept, "a full redraw differs from the kept map");
        // And drawn at once, with no picture kept, from another side.
        let mut whole = stage(&["wholeshadows"]).expect("a GPU");
        whole.frame(2.0, 100.0);
        assert_eq!(whole.lot.sun.draws, (1, 0), "every caster in one pass");
        assert!(whole.map() == kept, "the map drawn at once differs");
        assert_eq!(crate::pipelines::made_in_play(), 0);
    }

    /// What moves is drawn over the kept picture at the shadow rate, and the map is the one a full redraw makes.
    #[test]
    fn movers_are_drawn_over_the_picture_at_the_rate() {
        let Some(mut s) = stage(&[]) else {
            return;
        };
        s.frame(0.3, 100.0);
        let before = s.map();
        // A second at 120 Hz, the ball moving every frame: Medium's 30 redraws, none of the picture.
        for f in 0..120 {
            s.pose(-3.0 + f as f32 * 0.05);
            s.frame(0.3, 1000.0 / 120.0);
        }
        let (whole, moving) = s.counts();
        assert_eq!(whole, 1, "the picture is drawn once");
        assert!((29..=31).contains(&moving), "{moving} redraws in a second");
        assert_eq!(s.lot.sun.still_version, 0);
        // The last pose reaches the map (frames keep coming until it has).
        s.pose(3.5);
        loop {
            s.frame(0.3, 1000.0 / 120.0);
            if !s.renderer.wants_frame() {
                break;
            }
        }
        let moved = s.map();
        assert!(moved != before, "the mover's shadow moved");
        // Bit for bit the map drawn at once with the ball there.
        let mut whole = stage(&["wholeshadows"]).expect("a GPU");
        whole.pose(3.5);
        whole.frame(0.3, 100.0);
        assert!(whole.map() == moved, "the map drawn at once differs");
        // ... and its own picture drawn again.
        s.lot.sun.moved(true);
        s.frame(0.3, 100.0);
        assert!(s.map() == moved, "a full redraw differs");
    }

    /// A caster's write asks for a redraw only when its old or its new sphere is within reach of the square: of the
    /// picture for a still caster, of what moves for a mover.
    #[test]
    fn a_write_counts_by_its_old_and_its_new_sphere() {
        let Some(mut s) = stage(&[]) else {
            return;
        };
        s.frame(0.3, 100.0);
        let sun = &mut s.lot.sun;
        assert!(!sun.policy.waiting());
        let [x, _, z] = SQUARE.centre;
        let (inside, far) = ([x + 2.0, 0.5, z, 0.5], [x + 60.0, 0.5, z, 0.5]);
        let still = flags::CASTS_SUN | flags::SHOWN;
        // Across town: nothing, whatever it is.
        sun.wrote(Some(far), Some([x + 61.0, 0.5, z, 0.5]), still, true);
        sun.wrote(Some(far), Some(far), still | flags::MOVER, false);
        // What casts no shadow: nothing.
        sun.wrote(Some(inside), Some(inside), flags::SHOWN, true);
        assert!(!sun.policy.waiting() && sun.still_version == 0);
        // The square's edge, the reach past it (12 + 8 m), and the sphere's own radius.
        sun.wrote(None, Some([x + 20.4, 0.5, z, 0.5]), still, false);
        assert_eq!(sun.still_version, 1);
        sun.wrote(None, Some([x + 20.6, 0.5, z, 0.5]), still, false);
        assert_eq!(sun.still_version, 1);
        // It left (its old sphere was inside), it came (its new one is), it went: the picture.
        sun.wrote(Some(inside), Some(far), still, false);
        sun.wrote(Some(far), Some(inside), still, false);
        sun.wrote(Some(inside), None, still, false);
        assert_eq!(sun.still_version, 4);
        assert!(sun.policy.whole() && sun.policy.waiting());
        s.frame(0.3, 100.0);
        assert_eq!(s.counts(), (2, 0));
        // A mover: only what moves.
        let sun = &mut s.lot.sun;
        sun.wrote(Some(inside), Some(far), still | flags::MOVER, false);
        assert!(!sun.policy.whole() && sun.policy.waiting() && sun.still_version == 4);
        s.frame(0.3, 100.0);
        assert_eq!(s.counts(), (2, 1));
        // A still caster hidden through the core (once: hiding it again is no write).
        let with = s.map();
        let lot = &mut s.lot;
        lot.sun.set_hidden(&mut lot.core, 1, true, true);
        lot.sun.set_hidden(&mut lot.core, 1, true, true);
        assert_eq!(lot.sun.still_version, 5);
        s.frame(0.3, 100.0);
        assert!(
            covered(&s.map()) < covered(&with),
            "the hidden ball left the map"
        );
    }

    /// The sun's turn draws the picture again from 0.25° on; `?diag=noshadows` draws nothing and lights everything.
    #[test]
    fn the_sun_turning_redraws_and_noshadows_draws_nothing() {
        let Some(mut s) = stage(&[]) else {
            return;
        };
        s.frame(0.3, 100.0);
        // (The sun turns about 0.25° a game minute: a tenth of one is not a turn, four are.)
        s.light.minute += 0.1;
        s.frame(0.3, 100.0);
        assert_eq!(s.counts(), (1, 0));
        s.light.minute += 4.0;
        s.frame(0.3, 100.0);
        assert_eq!(s.counts(), (2, 0));
        assert_eq!(s.lot.sun.block().3, 1.0);
        let mut off = stage(&["noshadows"]).expect("a GPU");
        off.frame(0.3, 100.0);
        off.pose(1.0);
        off.frame(0.3, 100.0);
        assert_eq!(off.counts(), (0, 0));
        assert_eq!((off.lot.sun.block().3, off.lot.sun.bytes()), (0.0, 4));
    }
}
