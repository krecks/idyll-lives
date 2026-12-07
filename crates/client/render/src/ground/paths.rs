//! A path renderer on the GPU (RUST-PLAN.md 3 "Town ground map and farmland map": no Canvas2D): the canvas calls the
//! ground's maps are painted with (`Canvas`: fills by the non-zero or even-odd rule, strokes with butt, round or square
//! caps and round joins, rectangles, arcs, clips, a two-stop radial gradient, a global alpha, source-over and
//! destination-out, a transform), recorded on the CPU, then drawn into an RGBA8 map (premultiplied, as the TS made
//! it) with four samples a pixel and its mips (`Painter::draw`).
//!
//! What is convex (a rectangle, one convex polygon, a stroke's pieces in one colour) is drawn at once; the rest by
//! stencil and cover: its triangle fan counts the winding in the stencil's low seven bits, then a cover over its box
//! draws where they are not zero and clears them. The stencil's top bit is the clip: set everywhere, cleared outside
//! each clip path in turn (a `restore` sets it again and lays the clips left). The map is drawn in squares of `TILE`
//! pixels (the multisampled targets stay 16 MB), each resolved and copied into the map.
//!
//! Not as Canvas2D: four samples a pixel, not exact coverage (edges differ by a level or two of 255); a miter join is
//! drawn round (the maps' strokes join round or are single segments); a gradient has two stops.

use crate::device::{Gpu, wgpu};
use bytemuck::{Pod, Zeroable};
use std::cell::RefCell;
use std::future::Future;
use std::rc::Rc;

/// The square (pixels) a map is drawn in at a time.
pub const TILE: u32 = 1024;
const SAMPLES: u32 = 4;
const STENCIL: wgpu::TextureFormat = wgpu::TextureFormat::Depth24PlusStencil8;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The stencil's clip bit, and its winding bits.
const CLIP: u32 = 0x80;
const WINDING: u32 = 0x7f;

type Affine = [f64; 6];
/// A clip path's polygons (device space), shared by the states and draws it clips.
type ClipPath = Rc<Vec<Vec<[f64; 2]>>>;

fn apply(m: &Affine, [x, y]: [f64; 2]) -> [f64; 2] {
    [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
}

fn multiply(m: &Affine, n: &Affine) -> Affine {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

fn invert(m: &Affine) -> Affine {
    let det = m[0] * m[3] - m[1] * m[2];
    let (a, b, c, d) = (m[3] / det, -m[1] / det, -m[2] / det, m[0] / det);
    [a, b, c, d, -(a * m[4] + c * m[5]), -(b * m[4] + d * m[5])]
}

/// A CSS colour (`#rgb`, `#rrggbb`, `#rrggbbaa`) as straight sRGB and alpha, 0..1. Anything else: black.
pub fn css(colour: &str) -> [f32; 4] {
    let hex = colour.trim().trim_start_matches('#');
    let byte = |i: usize| {
        u8::from_str_radix(hex.get(i..i + 2).unwrap_or("00"), 16).unwrap_or(0) as f32 / 255.0
    };
    match hex.len() {
        3 => {
            let n = |i: usize| {
                u8::from_str_radix(&hex[i..i + 1].repeat(2), 16).unwrap_or(0) as f32 / 255.0
            };
            [n(0), n(1), n(2), 1.0]
        }
        8 => [byte(0), byte(2), byte(4), byte(6)],
        _ => [byte(0), byte(2), byte(4), 1.0],
    }
}

/// A radial gradient (user space): from a circle of `r0` round (x0, y0) to one of `r1` round (x1, y1); two stops.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Gradient {
    pub from: [f64; 3],
    pub to: [f64; 3],
    pub stops: Vec<(f64, [f32; 4])>,
}

#[derive(Clone, Debug, PartialEq)]
enum Paint {
    Colour([f32; 4]),
    Radial(Gradient),
}

/// How a draw lays on what is there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Composite {
    Over,
    /// `destination-out`: takes away as much as its alpha.
    Out,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    NonZero,
    EvenOdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cap {
    Butt,
    Round,
    Square,
}

#[derive(Clone, Debug)]
struct State {
    m: Affine,
    fill: Paint,
    stroke: [f32; 4],
    width: f64,
    cap: Cap,
    alpha: f64,
    op: Composite,
    /// The clip paths laid in this state and its parents' (device space, non-zero).
    clips: Vec<ClipPath>,
}

impl Default for State {
    fn default() -> Self {
        State {
            m: [1.0, 0.0, 0.0, 1.0, 0.0, 0.0],
            fill: Paint::Colour([0.0, 0.0, 0.0, 1.0]),
            stroke: [0.0, 0.0, 0.0, 1.0],
            width: 1.0,
            cap: Cap::Butt,
            alpha: 1.0,
            op: Composite::Over,
            clips: Vec::new(),
        }
    }
}

/// What one draw paints with (`paths.wgsl` `Param`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct Param {
    /// Straight sRGB and alpha (the first stop's with a gradient).
    colour: [f32; 4],
    /// The second stop's.
    second: [f32; 4],
    /// The gradient's circles: (x0, y0, r0, kind: 0 a colour, 1 radial) and (x1, y1, r1, the global alpha).
    from: [f32; 4],
    to: [f32; 4],
    /// Device to user space (a, b, c, d) and (e, f, the stops' offsets).
    inv: [f32; 4],
    inv2: [f32; 4],
}

/// A draw as the GPU takes it.
#[derive(Clone, Debug, PartialEq)]
enum Draw {
    /// Triangles (device space) drawn as they are.
    Direct {
        tris: Vec<[f32; 2]>,
        param: u32,
        op: Composite,
    },
    /// A triangle fan's triangles into the stencil by `rule`, then a cover over `bx`.
    Stencil {
        tris: Vec<[f32; 2]>,
        rule: Rule,
        bx: [f32; 4],
        param: u32,
        op: Composite,
    },
}

/// The canvas calls the maps are painted with, recorded (see the file's comment). `w` × `h` pixels.
#[derive(Clone)]
pub struct Canvas {
    pub w: u32,
    pub h: u32,
    state: State,
    stack: Vec<State>,
    /// The path: its subpaths in user space (the transform at each point taken as the one at `stroke` or `fill`).
    path: Vec<Vec<[f64; 2]>>,
    params: Vec<Param>,
    /// Each draw and the clips it is drawn in (an index into `clips`; 0: none).
    draws: Vec<(Draw, usize)>,
    clips: Vec<Vec<ClipPath>>,
}

/// The corners of a circle of `r` (device pixels at `scale`) round `c`, user space.
fn circle(c: [f64; 2], r: f64, scale: f64) -> Vec<[f64; 2]> {
    let n = ((std::f64::consts::TAU * r * scale / 1.5).ceil() as usize).clamp(8, 96);
    (0..n)
        .map(|k| {
            let a = k as f64 / n as f64 * std::f64::consts::TAU;
            [c[0] + r * a.cos(), c[1] + r * a.sin()]
        })
        .collect()
}

/// Whether the polygon `p` is convex (its turns all one way).
fn convex(p: &[[f64; 2]]) -> bool {
    let n = p.len();
    if n < 3 {
        return false;
    }
    let mut sign = 0.0f64;
    for i in 0..n {
        let (a, b, c) = (p[i], p[(i + 1) % n], p[(i + 2) % n]);
        let cross = (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0]);
        if cross.abs() < 1e-9 {
            continue;
        }
        if sign == 0.0 {
            sign = cross.signum();
        } else if cross.signum() != sign {
            return false;
        }
    }
    true
}

/// A polygon's triangle fan from its first corner (device space).
fn fan(p: &[[f64; 2]], out: &mut Vec<[f32; 2]>) {
    for i in 1..p.len().saturating_sub(1) {
        for q in [p[0], p[i], p[i + 1]] {
            out.push([q[0] as f32, q[1] as f32]);
        }
    }
}

impl Canvas {
    pub fn new(w: u32, h: u32) -> Canvas {
        Canvas {
            w,
            h,
            state: State::default(),
            stack: Vec::new(),
            path: Vec::new(),
            params: Vec::new(),
            draws: Vec::new(),
            clips: vec![Vec::new()],
        }
    }

    /// Draws recorded.
    pub fn len(&self) -> usize {
        self.draws.len()
    }

    pub fn is_empty(&self) -> bool {
        self.draws.is_empty()
    }

    pub fn set_transform(&mut self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        self.state.m = [a, b, c, d, e, f];
    }

    pub fn transform(&mut self, a: f64, b: f64, c: f64, d: f64, e: f64, f: f64) {
        self.state.m = multiply(&self.state.m, &[a, b, c, d, e, f]);
    }

    pub fn save(&mut self) {
        self.stack.push(self.state.clone());
    }

    pub fn restore(&mut self) {
        if let Some(s) = self.stack.pop() {
            self.state = s;
        }
    }

    pub fn fill_style(&mut self, colour: &str) {
        self.state.fill = Paint::Colour(css(colour));
    }

    pub fn fill_gradient(&mut self, g: &Gradient) {
        self.state.fill = Paint::Radial(g.clone());
    }

    pub fn stroke_style(&mut self, colour: &str) {
        self.state.stroke = css(colour);
    }

    pub fn line_width(&mut self, w: f64) {
        self.state.width = w;
    }

    pub fn line_cap(&mut self, cap: Cap) {
        self.state.cap = cap;
    }

    pub fn global_alpha(&mut self, a: f64) {
        self.state.alpha = a;
    }

    pub fn composite(&mut self, op: Composite) {
        self.state.op = op;
    }

    pub fn begin_path(&mut self) {
        self.path.clear();
    }

    pub fn move_to(&mut self, x: f64, y: f64) {
        self.path.push(vec![[x, y]]);
    }

    pub fn line_to(&mut self, x: f64, y: f64) {
        match self.path.last_mut() {
            Some(p) => p.push([x, y]),
            None => self.path.push(vec![[x, y]]),
        }
    }

    pub fn close_path(&mut self) {
        if let Some(first) = self.path.last().and_then(|p| p.first().copied()) {
            self.path.last_mut().expect("there").push(first);
            self.path.push(vec![first]);
        }
    }

    pub fn rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        self.path
            .push(vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]]);
        self.path.push(vec![[x, y]]);
    }

    /// `arc(x, y, r, start, end)` clockwise, joined to the subpath it continues.
    pub fn arc(&mut self, x: f64, y: f64, r: f64, start: f64, end: f64) {
        let sweep = (end - start).clamp(-std::f64::consts::TAU, std::f64::consts::TAU);
        let n = ((sweep.abs() * r * self.scale() / 1.5).ceil() as usize).clamp(8, 96);
        for k in 0..=n {
            let a = start + sweep * k as f64 / n as f64;
            self.line_to(x + r * a.cos(), y + r * a.sin());
        }
    }

    /// The transform's largest scale (pixels a user unit).
    fn scale(&self) -> f64 {
        let m = &self.state.m;
        (m[0] * m[0] + m[1] * m[1])
            .sqrt()
            .max((m[2] * m[2] + m[3] * m[3]).sqrt())
    }

    fn param(&mut self, paint: &Paint, colour: Option<[f32; 4]>) -> u32 {
        let inv = invert(&self.state.m);
        let mut p = Param {
            inv: [inv[0], inv[1], inv[2], inv[3]].map(|v| v as f32),
            inv2: [inv[4] as f32, inv[5] as f32, 0.0, 1.0],
            ..Param::default()
        };
        p.to[3] = self.state.alpha as f32;
        match (paint, colour) {
            (_, Some(c)) => p.colour = c,
            (Paint::Colour(c), None) => p.colour = *c,
            (Paint::Radial(g), None) => {
                let first = g.stops.first().copied().unwrap_or((0.0, [0.0; 4]));
                let last = g.stops.last().copied().unwrap_or(first);
                p.colour = first.1;
                p.second = last.1;
                p.from = [g.from[0] as f32, g.from[1] as f32, g.from[2] as f32, 1.0];
                p.to = [g.to[0] as f32, g.to[1] as f32, g.to[2] as f32, p.to[3]];
                p.inv2[2] = first.0 as f32;
                p.inv2[3] = last.0 as f32;
            }
        }
        self.params.push(p);
        self.params.len() as u32 - 1
    }

    /// The clips of the state now, as an index into `clips`.
    fn clip_index(&mut self) -> usize {
        let now = &self.state.clips;
        if now.is_empty() {
            return 0;
        }
        let last = self.clips.len() - 1;
        let same = |a: &[ClipPath], b: &[ClipPath]| {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| Rc::ptr_eq(x, y))
        };
        if same(&self.clips[last], now) {
            return last;
        }
        self.clips.push(now.clone());
        self.clips.len() - 1
    }

    fn push(&mut self, draw: Draw) {
        let clip = self.clip_index();
        self.draws.push((draw, clip));
    }

    /// Polygons (device space) filled by `rule` with `paint`.
    fn fill_polys(&mut self, polys: Vec<Vec<[f64; 2]>>, rule: Rule, paint: Paint) {
        let polys: Vec<_> = polys.into_iter().filter(|p| p.len() >= 3).collect();
        if polys.is_empty() {
            return;
        }
        let param = self.param(&paint, None);
        let op = self.state.op;
        let mut tris = Vec::new();
        for p in &polys {
            fan(p, &mut tris);
        }
        if polys.len() == 1 && convex(&polys[0]) {
            self.push(Draw::Direct { tris, param, op });
            return;
        }
        let mut bx = [
            f32::INFINITY,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::NEG_INFINITY,
        ];
        for t in &tris {
            bx = [
                bx[0].min(t[0]),
                bx[1].min(t[1]),
                bx[2].max(t[0]),
                bx[3].max(t[1]),
            ];
        }
        self.push(Draw::Stencil {
            tris,
            rule,
            bx,
            param,
            op,
        });
    }

    fn device(&self, p: &[[f64; 2]]) -> Vec<[f64; 2]> {
        p.iter().map(|q| apply(&self.state.m, *q)).collect()
    }

    pub fn fill(&mut self) {
        self.fill_rule(Rule::NonZero);
    }

    pub fn fill_rule(&mut self, rule: Rule) {
        let polys: Vec<_> = self.path.iter().map(|p| self.device(p)).collect();
        self.fill_polys(polys, rule, self.state.fill.clone());
    }

    pub fn fill_rect(&mut self, x: f64, y: f64, w: f64, h: f64) {
        let p = self.device(&[[x, y], [x + w, y], [x + w, y + h], [x, y + h]]);
        self.fill_polys(vec![p], Rule::NonZero, self.state.fill.clone());
    }

    /// The path's stroke: each segment's band, its joins round, its ends by the cap; drawn at once in one colour
    /// where it is opaque (overlaps change nothing), else by the stencil (overlaps counted once).
    pub fn stroke(&mut self) {
        let (half, cap, scale) = (self.state.width / 2.0, self.state.cap, self.scale());
        if half <= 0.0 {
            return;
        }
        let mut pieces: Vec<Vec<[f64; 2]>> = Vec::new();
        for sub in &self.path {
            let mut pts: Vec<[f64; 2]> = Vec::with_capacity(sub.len());
            for &p in sub {
                if pts.last() != Some(&p) {
                    pts.push(p);
                }
            }
            if pts.len() < 2 {
                continue;
            }
            let n = pts.len();
            for i in 0..n - 1 {
                let (mut a, mut b) = (pts[i], pts[i + 1]);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let len = (dx * dx + dy * dy).sqrt();
                let (ux, uy) = (dx / len, dy / len);
                if cap == Cap::Square {
                    if i == 0 {
                        a = [a[0] - ux * half, a[1] - uy * half];
                    }
                    if i == n - 2 {
                        b = [b[0] + ux * half, b[1] + uy * half];
                    }
                }
                let (nx, ny) = (-uy * half, ux * half);
                pieces.push(vec![
                    [a[0] + nx, a[1] + ny],
                    [b[0] + nx, b[1] + ny],
                    [b[0] - nx, b[1] - ny],
                    [a[0] - nx, a[1] - ny],
                ]);
            }
            // Round joins (a miter is drawn so too), round caps.
            let closed = pts[0] == pts[n - 1];
            for (i, &p) in pts.iter().enumerate() {
                let end = i == 0 || i == n - 1;
                if (end && !closed && cap == Cap::Round) || !end || (closed && i == 0) {
                    pieces.push(circle(p, half, scale));
                }
            }
        }
        if pieces.is_empty() {
            return;
        }
        let polys: Vec<_> = pieces.iter().map(|p| self.device(p)).collect();
        let colour = self.state.stroke;
        let param = self.param(&Paint::Colour(colour), Some(colour));
        let op = self.state.op;
        let mut tris = Vec::new();
        for p in &polys {
            fan(p, &mut tris);
        }
        // shortcut: a translucent stroke's pieces overlap at its joins and lay their alpha twice there; the maps'
        // strokes are all opaque. Draw a translucent one by the stencil (replace, not count) when one comes.
        self.push(Draw::Direct { tris, param, op });
    }

    /// The path as a clip (non-zero), within the clips there are.
    pub fn clip(&mut self) {
        let polys: Vec<_> = self.path.iter().map(|p| self.device(p)).collect();
        self.state.clips.push(Rc::new(polys));
    }
}

/// The renderer's pipelines (made once, asynchronously, with the session's set: none in a drawn frame).
pub struct Pipes {
    direct: [wgpu::RenderPipeline; 2],
    stencil: [wgpu::RenderPipeline; 2],
    cover: [wgpu::RenderPipeline; 2],
    /// Clear the clip bit where the winding is 0; clear the winding; set the clip bit everywhere.
    clip: [wgpu::RenderPipeline; 3],
    mip: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    mip_layout: wgpu::BindGroupLayout,
}

/// The path renderer: its pipelines once made.
#[derive(Clone, Default)]
pub struct Painter {
    pipes: Rc<RefCell<Option<Rc<Pipes>>>>,
}

const SHADER: &str = include_str!("../wgsl/paths.wgsl");

impl Painter {
    /// Starts making the pipelines; the future fills the painter (spawn it; natively it is ready at once).
    pub fn start(gpu: &Gpu) -> (Painter, impl Future<Output = ()> + 'static) {
        let painter = Painter::default();
        let device = gpu.device.clone();
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("paths"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let vf = wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("paths"),
            entries: &[
                entry(
                    0,
                    vf,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: None,
                    },
                ),
                entry(
                    1,
                    vf,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
            ],
        });
        let mip_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("paths mip"),
            entries: &[
                entry(
                    2,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                ),
                entry(
                    3,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pl = |l: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("paths"),
                bind_group_layouts: &[Some(l)],
                immediate_size: 0,
            })
        };
        let (main, mips) = (pl(&layout), pl(&mip_layout));
        let face = |compare, fail, pass| wgpu::StencilFaceState {
            compare,
            fail_op: fail,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: pass,
        };
        use wgpu::CompareFunction as C;
        use wgpu::StencilOperation as O;
        let over = wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING;
        let out_part = wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::Zero,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        };
        let out = wgpu::BlendState {
            color: out_part,
            alpha: out_part,
        };
        // (entry, blend (None: no colour), stencil front, back, read mask, write mask, the stencil's reference)
        type Row = (
            &'static str,
            Option<wgpu::BlendState>,
            wgpu::StencilFaceState,
            wgpu::StencilFaceState,
            u32,
            u32,
        );
        let clipped = face(C::Equal, O::Keep, O::Keep);
        let covered = face(C::Less, O::Zero, O::Zero);
        let rows: [Row; 9] = [
            // direct (over, out), stencil (even-odd, non-zero), cover (over, out), clip (and, clear, set)
            ("fs_paint", Some(over), clipped, clipped, CLIP, 0),
            ("fs_paint", Some(out), clipped, clipped, CLIP, 0),
            (
                "fs_none",
                None,
                face(C::Always, O::Keep, O::Invert),
                face(C::Always, O::Keep, O::Invert),
                0xff,
                WINDING,
            ),
            (
                "fs_none",
                None,
                face(C::Always, O::Keep, O::IncrementWrap),
                face(C::Always, O::Keep, O::DecrementWrap),
                0xff,
                WINDING,
            ),
            ("fs_paint", Some(over), covered, covered, 0xff, WINDING),
            ("fs_paint", Some(out), covered, covered, 0xff, WINDING),
            (
                "fs_none",
                None,
                face(C::Equal, O::Keep, O::Zero),
                face(C::Equal, O::Keep, O::Zero),
                WINDING,
                CLIP,
            ),
            (
                "fs_none",
                None,
                face(C::Always, O::Keep, O::Zero),
                face(C::Always, O::Keep, O::Zero),
                0xff,
                WINDING,
            ),
            (
                "fs_none",
                None,
                face(C::Always, O::Keep, O::Replace),
                face(C::Always, O::Keep, O::Replace),
                0xff,
                CLIP,
            ),
        ];
        let made = rows.map(|(fs, blend, front, back, read, write)| {
            let targets = [Some(wgpu::ColorTargetState {
                format: FORMAT,
                blend,
                write_mask: if blend.is_some() {
                    wgpu::ColorWrites::ALL
                } else {
                    wgpu::ColorWrites::empty()
                },
            })];
            device.create_render_pipeline_async(&wgpu::RenderPipelineDescriptor {
                label: Some("paths"),
                layout: Some(&main),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: 12,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &[
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Float32x2,
                                offset: 0,
                                shader_location: 0,
                            },
                            wgpu::VertexAttribute {
                                format: wgpu::VertexFormat::Uint32,
                                offset: 8,
                                shader_location: 1,
                            },
                        ],
                    })],
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: STENCIL,
                    depth_write_enabled: Some(false),
                    depth_compare: Some(C::Always),
                    stencil: wgpu::StencilState {
                        front,
                        back,
                        read_mask: read,
                        write_mask: write,
                    },
                    bias: Default::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: SAMPLES,
                    mask: !0,
                    alpha_to_coverage_enabled: false,
                },
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fs),
                    compilation_options: Default::default(),
                    targets: &targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let mip = device.create_render_pipeline_async(&wgpu::RenderPipelineDescriptor {
            label: Some("paths mip"),
            layout: Some(&mips),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs_mip"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fs_mip"),
                compilation_options: Default::default(),
                targets: &[Some(FORMAT.into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let into = painter.pipes.clone();
        let fill = async move {
            let [a, b, c, d, e, f, g, h, i] = made;
            let pipes = Pipes {
                direct: [a.await, b.await],
                stencil: [c.await, d.await],
                cover: [e.await, f.await],
                clip: [g.await, h.await, i.await],
                mip: mip.await,
                layout,
                mip_layout,
            };
            *into.borrow_mut() = Some(Rc::new(pipes));
        };
        (painter, fill)
    }

    pub fn ready(&self) -> bool {
        self.pipes.borrow().is_some()
    }

    /// `canvas` drawn into a new map (premultiplied RGBA8, its mips made), or None before the pipelines are.
    pub fn draw(&self, gpu: &Gpu, canvas: &Canvas, label: &'static str) -> Option<wgpu::Texture> {
        let pipes = self.pipes.borrow().clone()?;
        let (w, h) = (canvas.w.max(1), canvas.h.max(1));
        let levels = 32 - w.max(h).leading_zeros();
        let map = texture(gpu, label, FORMAT, (w, h), levels);
        // The vertices: each draw's, then its cover's box; the clips' polygons' fans; one square over everything.
        #[repr(C)]
        #[derive(Clone, Copy, Pod, Zeroable)]
        struct V {
            at: [f32; 2],
            draw: u32,
        }
        let mut vs: Vec<V> = Vec::new();
        let mut put = |tris: &[[f32; 2]], draw: u32| -> std::ops::Range<u32> {
            let at = vs.len() as u32;
            vs.extend(tris.iter().map(|&p| V { at: p, draw }));
            at..vs.len() as u32
        };
        let quad = |b: [f32; 4]| {
            [
                [b[0], b[1]],
                [b[2], b[1]],
                [b[2], b[3]],
                [b[0], b[1]],
                [b[2], b[3]],
                [b[0], b[3]],
            ]
        };
        let everything = put(&quad([-1.0, -1.0, w as f32 + 1.0, h as f32 + 1.0]), 0);
        enum Step {
            Clip(usize),
            Direct(std::ops::Range<u32>, Composite),
            Stencil(std::ops::Range<u32>, Rule, std::ops::Range<u32>, Composite),
        }
        let mut steps = Vec::new();
        let mut clip_tris: Vec<Vec<std::ops::Range<u32>>> = vec![Vec::new()];
        for clips in &canvas.clips[1..] {
            let mut list = Vec::new();
            for polys in clips {
                let mut tris = Vec::new();
                for p in polys.iter() {
                    fan(p, &mut tris);
                }
                list.push(put(&tris, 0));
            }
            clip_tris.push(list);
        }
        let mut clip_now = 0;
        for (draw, clip) in &canvas.draws {
            if *clip != clip_now {
                steps.push(Step::Clip(*clip));
                clip_now = *clip;
            }
            match draw {
                Draw::Direct { tris, param, op } => {
                    steps.push(Step::Direct(put(tris, *param), *op))
                }
                Draw::Stencil {
                    tris,
                    rule,
                    bx,
                    param,
                    op,
                } => {
                    let fill = put(tris, *param);
                    let cover = put(&quad(*bx), *param);
                    steps.push(Step::Stencil(fill, *rule, cover, *op));
                }
            }
        }
        let device = &gpu.device;
        let buffer = |label, usage, bytes: &[u8]| {
            let b = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.len() as u64).max(16).next_multiple_of(4),
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&b, 0, bytes);
            b
        };
        let vertices = buffer(
            "paths vertices",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(&vs),
        );
        let params: &[Param] = if canvas.params.is_empty() {
            &[Param::zeroed()]
        } else {
            &canvas.params
        };
        let params = buffer(
            "paths params",
            wgpu::BufferUsages::STORAGE,
            bytemuck::cast_slice(params),
        );
        // A block a square: its corner and size (pixels) and the map's (256 bytes apart: dynamic offsets).
        let side = TILE.min(w.max(h).next_power_of_two());
        let (tx, ty) = (w.div_ceil(side), h.div_ceil(side));
        let mut blocks = vec![0f32; (tx * ty) as usize * 64];
        for j in 0..ty {
            for i in 0..tx {
                let b = &mut blocks[((j * tx + i) * 64) as usize..];
                b[..4].copy_from_slice(&[
                    (i * side) as f32,
                    (j * side) as f32,
                    side as f32,
                    side as f32,
                ]);
            }
        }
        let blocks = buffer(
            "paths squares",
            wgpu::BufferUsages::UNIFORM,
            bytemuck::cast_slice(&blocks),
        );
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("paths"),
            layout: &pipes.layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &blocks,
                        offset: 0,
                        size: wgpu::BufferSize::new(16),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: params.as_entire_binding(),
                },
            ],
        });
        let make = |label, format, samples| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: samples,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
            })
        };
        let colour = make("paths samples", FORMAT, SAMPLES).create_view(&Default::default());
        let stencil = make("paths stencil", STENCIL, SAMPLES).create_view(&Default::default());
        let resolved = make("paths square", FORMAT, 1);
        let resolved_view = resolved.create_view(&Default::default());
        let mut encoder = device.create_command_encoder(&Default::default());
        for j in 0..ty {
            for i in 0..tx {
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("paths"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &colour,
                            depth_slice: None,
                            resolve_target: Some(&resolved_view),
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                                store: wgpu::StoreOp::Discard,
                            },
                        })],
                        depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                            view: &stencil,
                            depth_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(0.0),
                                store: wgpu::StoreOp::Discard,
                            }),
                            stencil_ops: Some(wgpu::Operations {
                                load: wgpu::LoadOp::Clear(CLIP),
                                store: wgpu::StoreOp::Discard,
                            }),
                        }),
                        ..Default::default()
                    });
                    pass.set_bind_group(0, &group, &[(j * tx + i) * 256]);
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    let clips = |pass: &mut wgpu::RenderPass, k: usize| {
                        // The clip bit set everywhere, then cleared outside each clip path in turn.
                        pass.set_pipeline(&pipes.clip[2]);
                        pass.set_stencil_reference(CLIP);
                        pass.draw(everything.clone(), 0..1);
                        for r in &clip_tris[k] {
                            pass.set_pipeline(&pipes.stencil[1]);
                            pass.draw(r.clone(), 0..1);
                            pass.set_pipeline(&pipes.clip[0]);
                            pass.set_stencil_reference(0);
                            pass.draw(everything.clone(), 0..1);
                            pass.set_pipeline(&pipes.clip[1]);
                            pass.draw(everything.clone(), 0..1);
                        }
                    };
                    for s in &steps {
                        match s {
                            Step::Clip(k) => clips(&mut pass, *k),
                            Step::Direct(r, op) => {
                                pass.set_pipeline(&pipes.direct[(*op == Composite::Out) as usize]);
                                pass.set_stencil_reference(CLIP);
                                pass.draw(r.clone(), 0..1);
                            }
                            Step::Stencil(fill, rule, cover, op) => {
                                pass.set_pipeline(
                                    &pipes.stencil[(*rule == Rule::NonZero) as usize],
                                );
                                pass.draw(fill.clone(), 0..1);
                                pass.set_pipeline(&pipes.cover[(*op == Composite::Out) as usize]);
                                pass.set_stencil_reference(CLIP);
                                pass.draw(cover.clone(), 0..1);
                            }
                        }
                    }
                }
                let (x, y) = (i * side, j * side);
                encoder.copy_texture_to_texture(
                    resolved.as_image_copy(),
                    wgpu::TexelCopyTextureInfo {
                        texture: &map,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x, y, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    wgpu::Extent3d {
                        width: side.min(w - x),
                        height: side.min(h - y),
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        // The mips, each from the one before (premultiplied: they stay true at an edge).
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        for level in 1..levels {
            let view = |l| {
                map.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: l,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            };
            let (from, to) = (view(level - 1), view(level));
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("paths mip"),
                layout: &pipes.mip_layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&from),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("paths mip"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &to,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&pipes.mip);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
        }
        gpu.queue.submit([encoder.finish()]);
        Some(map)
    }
}

/// A 2D texture to sample, copy into and draw into, `levels` mips.
pub fn texture(
    gpu: &Gpu,
    label: &'static str,
    format: wgpu::TextureFormat,
    (w, h): (u32, u32),
    levels: u32,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: levels.max(1),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    })
}

/// A map's bytes read back (tests: what was drawn), RGBA8 rows of `w`.
#[cfg(test)]
pub fn read(gpu: &Gpu, map: &wgpu::Texture) -> Vec<u8> {
    let (w, h) = (map.width(), map.height());
    let row = (w * 4).next_multiple_of(256);
    let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("paths read"),
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        map.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buffer,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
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
    buffer.slice(..).map_async(wgpu::MapMode::Read, |_| {});
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("mapped");
    let data = buffer.slice(..).get_mapped_range().expect("mapped");
    (0..h as usize)
        .flat_map(|y| data[y * row as usize..][..w as usize * 4].to_vec())
        .collect()
}
