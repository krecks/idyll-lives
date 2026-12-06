//! The pipeline table and its creation (RUST-PLAN.md 2.2 "Pipelines", 3, R-03).
//!
//! `build.rs` assembles the WGSL under `src/wgsl/` and generates the table from the `//@` rows the files carry: one
//! row a (surface, pass), with its vertex format, blend, cull and depth state; the sample count and the scene's
//! format come from the session's preset (`Key`). A set is made in one go with `createRenderPipelineAsync` through
//! the carried wgpu patch (OD-3): the first view's rows first, the rest after (behind the loading cover), so nothing
//! is made in a drawn frame. A pipeline asked for before it is ready is made at once and counted (`made_in_play`,
//! today's `ShaderWatch`). A preset change starts a new set while the old one draws. Pipelines are keyed by state and
//! layout shape only.

use crate::device::{Gpu, wgpu};
use client_base::quality::QualitySettings;
use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

/// An assembled WGSL module.
pub struct Module {
    /// The file and its defines.
    pub name: &'static str,
    pub file: &'static str,
    /// A stand-in for a planned file not written yet (`lib/standin*.wgsl`).
    pub standin: bool,
    pub source: &'static str,
}

/// Which pass a row draws in (RUST-PLAN.md 2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pass {
    /// The scene (pass 11).
    Main,
    /// A reflected view (pass 7): the main pass' targets, winding flipped.
    Mirror,
    /// The position-only depth pre-pass (pass 9, Medium and High).
    Prepass,
    /// The sun's map (pass 5).
    Sun,
    /// A lamp's layer (pass 6).
    Lamp,
    /// A full-screen draw to `Target` (passes 12 to 14).
    Post,
    /// The trees' cards' bake (`plants/bake.rs`): the main pass' surface into `rgba8unorm`, one sample.
    Bake,
}

/// The vertex formats (RUST-PLAN.md 2.2 "Mega buffers"). `*Position`: only the position declared, for depth passes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Vertex {
    /// 32 B: position f32 × 3, normal snorm16 × 3 + material slot u16 (`sint16x4`), colour unorm8 × 4, uv f32 × 2.
    Static,
    /// `Static` and the wall-cut stream (u8 × 4) as a second buffer.
    House,
    /// 20 B: position f32 × 3, normal snorm8 × 4, colour unorm8 × 4.
    Terrain,
    /// 16 B: position f32 × 3, colour unorm8 × 4 (the debug lines).
    Lines,
    /// Pulled from storage (residents' arena, clusters, full-screen triangles).
    None,
    StaticPosition,
    HousePosition,
    TerrainPosition,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Opaque,
    Alpha,
    Premul,
    Add,
    /// No colour written (the far-depth triangle).
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cull {
    Back,
    None,
}

/// Depth state, reversed-Z (near 1, far 0).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Depth {
    /// Greater, written.
    Write,
    /// Greater-or-equal, not written (blended things, the sky).
    Test,
    /// Always, not written (handles, lines over everything).
    Always,
    /// Always, written (the scissored far-depth triangle before the over-layer).
    Far,
}

/// A post row's colour target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// `rgba16float` (bloom chain); scene rows ignore it.
    Hdr,
    /// `rgba8unorm` (Low's compose, glass blur).
    Ldr,
    /// The canvas' format.
    Canvas,
}

/// Layout shapes: the bind groups a row's shaders see (`Layouts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// 0: the frame block; 1: instances, visible list, materials, rooms, lamps, arena; 2: texture arrays, maps and
    /// samplers (`wgsl/lib/bind.wgsl`).
    Scene,
    /// 0: the source texture, a sampler, a uniform.
    Post,
    /// 0: the frame block.
    Lines,
    /// 0: a uniform, a read-only storage buffer, two read-write ones.
    Compute,
    /// `Scene`'s three and 3: the water's flow map and ripples, the clouds' picture, a clamping and a repeating
    /// sampler (`wgsl/lib/outdoor.wgsl`; H-07).
    Outdoor,
    /// `Scene`'s three and 3: the lawn's maps (`wgsl/lib/lawn.wgsl`, `lawn.rs` `Maps`: 7 bindings), then the
    /// ground's own (`wgsl/ground.wgsl`: the pad mask, the farmland's and the town's maps, their sampler, the ground
    /// block). Its depth passes have a fragment stage (the pad mask discards).
    Ground,
    /// `Scene`'s three and 3: the lawn's maps, the stand-in's pad mask, the blades' bunches and their window (`wgsl/grass.wgsl`,
    /// `grass.rs`): the grass and the stand-in ground.
    Lawn,
    /// The layout the entry point's own bindings make (a compute step with tables of its own: the cull's five,
    /// `gpu/cull.rs`).
    Auto,
}

/// A render pipeline of the table.
#[derive(Clone, Copy, Debug)]
pub struct RenderRow {
    pub name: &'static str,
    pub pass: Pass,
    /// Into `MODULES`.
    pub module: usize,
    pub vertex: Vertex,
    pub blend: Blend,
    pub cull: Cull,
    pub depth: Depth,
    pub target: Target,
    pub layout: Layout,
    /// Depth bias towards the eye in the colour passes (steps, slope): decals over what they lie on, glows.
    pub bias: (i32, f32),
    /// Alpha-tested leaf cards: the cover as a sample mask with MSAA (the `ALPHA_TEST` override off), the test without.
    pub cutout: bool,
    /// A line list.
    pub lines: bool,
    /// Not in the first view's set.
    pub later: bool,
    /// Only with the `dev` feature.
    pub dev: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ComputeRow {
    pub name: &'static str,
    pub module: usize,
    pub entry: &'static str,
    pub layout: Layout,
}

include!(concat!(env!("OUT_DIR"), "/pipelines.rs"));

/// What a stand-in module ends with: its salt follows (build.rs).
const STANDIN_SALT: &str = "const STANDIN_SALT: f32 = ";

/// Pipelines made because they were asked for before they were ready: in a drawn frame. Stays 0.
static MADE_IN_PLAY: AtomicU32 = AtomicU32::new(0);

/// Pipelines made in a drawn frame since start (today's `ShaderWatch` "game" phase).
pub fn made_in_play() -> u32 {
    MADE_IN_PLAY.load(Ordering::Relaxed)
}

/// What a set depends on: the preset's sample count and targets, and the canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key {
    /// 4 (Medium, High) or 1 (Low).
    pub samples: u32,
    /// The scene's format: `rg11b10ufloat` where it renders, else `rgba16float`.
    pub scene: wgpu::TextureFormat,
    pub canvas: wgpu::TextureFormat,
    /// The depth pre-pass (contact shading on).
    pub prepass: bool,
    /// Lamps cast shadows.
    pub lamp_shadows: bool,
    /// The surfaces' maps' anisotropic filtering (4 on Low, else 8): the sampler's, no pipeline's.
    pub anisotropy: u16,
}

impl Key {
    pub fn new(gpu: &Gpu, q: &QualitySettings) -> Key {
        // Every preset (owner, 2026-11-29, render-plan/gpu-budget.md): 0.04-0.07 ms and 45 MB less, mean diff < 0.5/255.
        let lean = gpu
            .features
            .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE);
        Key {
            samples: if q.msaa_samples >= 4.0 { 4 } else { 1 },
            scene: if lean {
                wgpu::TextureFormat::Rg11b10Ufloat
            } else {
                wgpu::TextureFormat::Rgba16Float
            },
            canvas: gpu.format,
            prepass: q.contact_shading,
            lamp_shadows: q.lamp_shadows > 0.0,
            anisotropy: q.anisotropy as u16,
        }
    }

    /// Whether `row` is in this key's set.
    pub fn has(&self, row: &RenderRow) -> bool {
        (!row.dev || cfg!(feature = "dev"))
            && match row.pass {
                Pass::Prepass => self.prepass,
                Pass::Lamp => self.lamp_shadows,
                _ => true,
            }
    }

    /// Whether `row` is in the first view's set (the rest are made after it, behind the cover).
    pub fn first(&self, row: &RenderRow) -> bool {
        !row.later && !matches!(row.pass, Pass::Mirror | Pass::Lamp | Pass::Bake)
    }
}

/// The bind group layouts of each shape, and their pipeline layouts. Made once a device.
#[derive(Clone)]
pub struct Layouts {
    pub scene: [wgpu::BindGroupLayout; 3],
    pub post: wgpu::BindGroupLayout,
    pub lines: wgpu::BindGroupLayout,
    pub compute: wgpu::BindGroupLayout,
    pub outdoor: wgpu::BindGroupLayout,
    pub ground: wgpu::BindGroupLayout,
    pub lawn: wgpu::BindGroupLayout,
    pipeline: [wgpu::PipelineLayout; 7],
}

impl Layouts {
    pub fn new(device: &wgpu::Device) -> Layouts {
        use wgpu::{BindingType as B, ShaderStages as S};
        let vf = S::VERTEX | S::FRAGMENT;
        let uniform = B::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let storage = |read_only| B::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let texture = |sample_type, view_dimension| B::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        };
        let float = wgpu::TextureSampleType::Float { filterable: true };
        let (d2, d2a) = (
            wgpu::TextureViewDimension::D2,
            wgpu::TextureViewDimension::D2Array,
        );
        let group = |label, entries: &[(S, B)]| {
            let entries: Vec<_> = entries
                .iter()
                .enumerate()
                .map(|(i, &(visibility, ty))| wgpu::BindGroupLayoutEntry {
                    binding: i as u32,
                    visibility,
                    ty,
                    count: None,
                })
                .collect();
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &entries,
            })
        };
        let scene = [
            group("scene frame", &[(vf, uniform)]),
            group("scene data", &[(vf, storage(true)); 6]),
            group(
                "scene maps",
                &[
                    (S::FRAGMENT, texture(float, d2a)),
                    (S::FRAGMENT, texture(float, d2a)),
                    // (The sampler, the sun's map with its sampler and the clouds' map in the vertex stage too: the
                    // lawn's blades are lit at their vertices, `grass.wgsl`.)
                    (vf, B::Sampler(wgpu::SamplerBindingType::Filtering)),
                    (vf, texture(wgpu::TextureSampleType::Depth, d2)),
                    (S::FRAGMENT, texture(wgpu::TextureSampleType::Depth, d2a)),
                    (vf, B::Sampler(wgpu::SamplerBindingType::Comparison)),
                    (S::FRAGMENT, texture(wgpu::TextureSampleType::Uint, d2)),
                    (S::FRAGMENT, texture(float, d2)),
                    // The sky's pre-filtered reflections (T-04's atlas).
                    (S::FRAGMENT, texture(float, d2)),
                    // The clouds' shadows' map (R-16).
                    (vf, texture(float, d2)),
                    // The trees' cards' pictures and their sampler (`plants/bake.rs`, `wgsl/impostor.wgsl`). With them the
                    // ground's layout has 16 sampled textures in its fragment stage: WebGPU's limit.
                    (S::FRAGMENT, texture(float, d2a)),
                    (S::FRAGMENT, B::Sampler(wgpu::SamplerBindingType::Filtering)),
                ],
            ),
        ];
        let post = group(
            "post",
            &[
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, B::Sampler(wgpu::SamplerBindingType::Filtering)),
                // (Also the vertex stage's: a mirror's glass is placed by its block, R-12.)
                (vf, uniform),
                // A second picture: the compose's bloom (R-10).
                (S::FRAGMENT, texture(float, d2)),
            ],
        );
        // (The frame block in both stages: the overlays read the haze in theirs, R-11.)
        let lines = group("lines", &[(vf, uniform)]);
        let compute = group(
            "compute",
            &[
                (S::COMPUTE, uniform),
                (S::COMPUTE, storage(true)),
                (S::COMPUTE, storage(false)),
                (S::COMPUTE, storage(false)),
            ],
        );
        let filtering = B::Sampler(wgpu::SamplerBindingType::Filtering);
        let outdoor = group(
            "outdoor",
            &[
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, filtering),
                (S::FRAGMENT, filtering),
            ],
        );
        let vertex_float = (vf, texture(float, d2));
        // The lawn's maps (`lawn.rs` `Maps`): the first seven bindings of both shapes' group 3; the eighth is the
        // lots the ground leaves out (the ground's pad mask, the stand-in's).
        let maps = [
            (vf, uniform),
            vertex_float,
            vertex_float,
            vertex_float,
            vertex_float,
            (vf, filtering),
            (vf, filtering),
        ];
        let after = |own: &[(S, B)]| [&maps[..], own].concat();
        let ground = group(
            "ground",
            &after(&[
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, texture(float, d2)),
                (S::FRAGMENT, filtering),
                (S::FRAGMENT, uniform),
            ]),
        );
        // (The blades' bunches and their window of patches, `grass.rs`.)
        let lawn = group(
            "lawn",
            &after(&[
                (S::FRAGMENT, texture(float, d2)),
                (S::VERTEX, storage(true)),
                (S::VERTEX, storage(true)),
            ]),
        );
        let layout = |label, groups: &[&wgpu::BindGroupLayout]| {
            let groups: Vec<_> = groups.iter().map(|g| Some(*g)).collect();
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(label),
                bind_group_layouts: &groups,
                immediate_size: 0,
            })
        };
        let pipeline = [
            layout("scene", &[&scene[0], &scene[1], &scene[2]]),
            layout("post", &[&post]),
            layout("lines", &[&lines]),
            layout("compute", &[&compute]),
            layout("outdoor", &[&scene[0], &scene[1], &scene[2], &outdoor]),
            layout("ground", &[&scene[0], &scene[1], &scene[2], &ground]),
            layout("lawn", &[&scene[0], &scene[1], &scene[2], &lawn]),
        ];
        Layouts {
            scene,
            post,
            lines,
            compute,
            outdoor,
            ground,
            lawn,
            pipeline,
        }
    }

    /// The shape's pipeline layout (None for `Auto`: the pipeline makes its own).
    pub fn pipeline(&self, shape: Layout) -> Option<&wgpu::PipelineLayout> {
        self.pipeline.get(shape as usize)
    }
}

const fn attr(
    format: wgpu::VertexFormat,
    offset: u64,
    shader_location: u32,
) -> wgpu::VertexAttribute {
    wgpu::VertexAttribute {
        format,
        offset,
        shader_location,
    }
}

const STATIC_ATTRS: &[wgpu::VertexAttribute] = &[
    attr(wgpu::VertexFormat::Float32x3, 0, 0),
    attr(wgpu::VertexFormat::Sint16x4, 12, 1),
    attr(wgpu::VertexFormat::Unorm8x4, 20, 2),
    attr(wgpu::VertexFormat::Float32x2, 24, 3),
];
const TERRAIN_ATTRS: &[wgpu::VertexAttribute] = &[
    attr(wgpu::VertexFormat::Float32x3, 0, 0),
    attr(wgpu::VertexFormat::Snorm8x4, 12, 1),
    attr(wgpu::VertexFormat::Unorm8x4, 16, 2),
];
const LINE_ATTRS: &[wgpu::VertexAttribute] = &[
    attr(wgpu::VertexFormat::Float32x3, 0, 0),
    attr(wgpu::VertexFormat::Unorm8x4, 12, 1),
];
const POSITION: &[wgpu::VertexAttribute] = &[attr(wgpu::VertexFormat::Float32x3, 0, 0)];
const CUT: &[wgpu::VertexAttribute] = &[attr(wgpu::VertexFormat::Uint8x4, 0, 4)];

type Buffers = &'static [Option<wgpu::VertexBufferLayout<'static>>];

const fn buffer(
    array_stride: u64,
    attributes: &'static [wgpu::VertexAttribute],
) -> Option<wgpu::VertexBufferLayout<'static>> {
    Some(wgpu::VertexBufferLayout {
        array_stride,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes,
    })
}

impl Vertex {
    /// The vertex buffers a pipeline of this format declares.
    pub fn buffers(self) -> Buffers {
        const S: Buffers = &[buffer(32, STATIC_ATTRS)];
        const H: Buffers = &[buffer(32, STATIC_ATTRS), buffer(4, CUT)];
        const T: Buffers = &[buffer(20, TERRAIN_ATTRS)];
        const L: Buffers = &[buffer(16, LINE_ATTRS)];
        const SP: Buffers = &[buffer(32, POSITION)];
        const HP: Buffers = &[buffer(32, POSITION), buffer(4, CUT)];
        const TP: Buffers = &[buffer(20, POSITION)];
        match self {
            Vertex::Static => S,
            Vertex::House => H,
            Vertex::Terrain => T,
            Vertex::Lines => L,
            Vertex::None => &[],
            Vertex::StaticPosition => SP,
            Vertex::HousePosition => HP,
            Vertex::TerrainPosition => TP,
        }
    }
}

/// The depth texture's format everywhere.
pub const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// Sun and lamp maps take different bias (reversed-Z: negative pushes away from the light). Starting values: R-08
/// and R-09 tune them.
const SUN_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: -2,
    slope_scale: -2.5,
    clamp: 0.0,
};
const LAMP_BIAS: wgpu::DepthBiasState = wgpu::DepthBiasState {
    constant: -4,
    slope_scale: -3.5,
    clamp: 0.0,
};

/// The depth-only rows' fragment stage: nothing (the set's last module).
const NO_COLOUR: &str = "@fragment fn fs() {}";

/// Calls `make` with `row`'s descriptor under `key`.
fn describe<R>(
    row: &RenderRow,
    key: &Key,
    modules: &[wgpu::ShaderModule],
    layouts: &Layouts,
    make: impl FnOnce(&wgpu::RenderPipelineDescriptor) -> R,
) -> R {
    let colour = matches!(row.pass, Pass::Main | Pass::Mirror | Pass::Bake);
    let samples = if colour && row.pass != Pass::Bake {
        key.samples
    } else {
        1
    };
    let format = match row.pass {
        Pass::Main => Some(key.scene),
        // Reflections are always `rgba16float` (the scene may be `rg11b10ufloat`).
        Pass::Mirror => Some(wgpu::TextureFormat::Rgba16Float),
        Pass::Bake => Some(wgpu::TextureFormat::Rgba8Unorm),
        Pass::Post => Some(match row.target {
            // The scene's own format, as today's bloom chain takes it (R-10).
            Target::Hdr => key.scene,
            Target::Ldr => wgpu::TextureFormat::Rgba8Unorm,
            Target::Canvas => key.canvas,
        }),
        Pass::Prepass | Pass::Sun | Pass::Lamp => None,
    };
    let add = wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    };
    let targets = [format.map(|format| wgpu::ColorTargetState {
        format,
        blend: match row.blend {
            Blend::Opaque | Blend::None => None,
            Blend::Alpha => Some(wgpu::BlendState::ALPHA_BLENDING),
            Blend::Premul => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            Blend::Add => Some(wgpu::BlendState {
                color: add,
                alpha: add,
            }),
        },
        write_mask: if row.blend == Blend::None {
            wgpu::ColorWrites::empty()
        } else {
            wgpu::ColorWrites::ALL
        },
    })];
    // A cut-out's cover with MSAA is the sample mask its shader writes (no alpha-to-coverage: the scene's
    // `rg11b10ufloat` has no alpha channel and WebGPU refuses the pipeline); without MSAA it tests alpha itself.
    let coverage = row.cutout && colour && samples > 1;
    let constants = [("ALPHA_TEST", if coverage { 0.0 } else { 1.0 })];
    let options = wgpu::PipelineCompilationOptions {
        constants: if row.cutout && colour {
            &constants
        } else {
            &[]
        },
        ..Default::default()
    };
    let module = &modules[row.module];
    let (compare, write) = match row.depth {
        Depth::Write => (wgpu::CompareFunction::Greater, true),
        Depth::Test => (wgpu::CompareFunction::GreaterEqual, false),
        Depth::Always => (wgpu::CompareFunction::Always, false),
        Depth::Far => (wgpu::CompareFunction::Always, true),
    };
    let depth_stencil = (row.pass != Pass::Post).then(|| wgpu::DepthStencilState {
        format: DEPTH,
        depth_write_enabled: Some(write),
        depth_compare: Some(compare),
        stencil: Default::default(),
        bias: match row.pass {
            Pass::Sun => SUN_BIAS,
            Pass::Lamp => LAMP_BIAS,
            // (Reversed-Z: towards the eye is up.)
            _ => wgpu::DepthBiasState {
                constant: row.bias.0,
                slope_scale: row.bias.1,
                clamp: 0.0,
            },
        },
    });
    // A depth-only row gets the empty fragment stage (`NO_COLOUR`, the set's last module), not none: Safari refuses
    // a pipeline without one in a render bundle ("setPipeline: validation failed"), and the frame with it.
    let own = format.is_some() || row.cutout || row.layout == Layout::Ground;
    let fragment = Some(wgpu::FragmentState {
        module: if own {
            module
        } else {
            modules.last().expect("NO_COLOUR")
        },
        entry_point: Some("fs"),
        compilation_options: if own {
            options.clone()
        } else {
            Default::default()
        },
        targets: if format.is_some() { &targets } else { &[] },
    });
    make(&wgpu::RenderPipelineDescriptor {
        label: Some(row.name),
        layout: layouts.pipeline(row.layout),
        vertex: wgpu::VertexState {
            module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: row.vertex.buffers(),
        },
        primitive: wgpu::PrimitiveState {
            topology: if row.lines {
                wgpu::PrimitiveTopology::LineList
            } else {
                wgpu::PrimitiveTopology::TriangleList
            },
            front_face: if row.pass == Pass::Mirror {
                wgpu::FrontFace::Cw
            } else {
                wgpu::FrontFace::Ccw
            },
            cull_mode: match row.cull {
                Cull::Back => Some(wgpu::Face::Back),
                Cull::None => None,
            },
            ..Default::default()
        },
        depth_stencil,
        multisample: wgpu::MultisampleState {
            count: samples,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment,
        multiview_mask: None,
        cache: None,
    })
}

fn describe_compute<R>(
    row: &ComputeRow,
    modules: &[wgpu::ShaderModule],
    layouts: &Layouts,
    make: impl FnOnce(&wgpu::ComputePipelineDescriptor) -> R,
) -> R {
    make(&wgpu::ComputePipelineDescriptor {
        label: Some(row.name),
        layout: layouts.pipeline(row.layout),
        module: &modules[row.module],
        entry_point: Some(row.entry),
        compilation_options: Default::default(),
        cache: None,
    })
}

/// How far a set is (ms on the device's clock from `start`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Progress {
    /// Pipelines in the set and in its first part.
    pub total: usize,
    pub first: usize,
    /// Ready so far.
    pub made: usize,
    /// Making the modules and issuing every creation took this long (the thread's own cost).
    pub issue_ms: f64,
    /// The first view's set was ready after this long.
    pub first_ms: Option<f64>,
    /// The whole set was ready after this long.
    pub all_ms: Option<f64>,
}

#[derive(Default)]
struct Slots {
    render: Vec<Option<wgpu::RenderPipeline>>,
    compute: Vec<Option<wgpu::ComputePipeline>>,
    progress: Progress,
}

/// One key's pipelines: made in the background, read by row.
pub struct Set {
    pub key: Key,
    device: wgpu::Device,
    modules: Vec<wgpu::ShaderModule>,
    layouts: Layouts,
    slots: Rc<RefCell<Slots>>,
    log: Option<fn(&str)>,
}

enum Made {
    Render(usize, wgpu::RenderPipeline),
    Compute(usize, wgpu::ComputePipeline),
}

/// (in the first view's set, row, a render row)
type Order = (bool, usize, bool);

/// How a set is made.
#[derive(Clone, Copy, Default)]
pub struct How {
    /// One at a time, to measure what one costs (never in play).
    pub serial: bool,
    /// Each pipeline made, with its phase (`?diag=shaders`).
    pub log: Option<fn(&str)>,
    /// Not 0: every stand-in compiles to new code (a cold measure on a machine whose driver cache has them).
    pub salt: u32,
}

impl Set {
    /// Starts making `key`'s set; the future fills it (spawn it; natively it is ready at once).
    pub fn start(
        gpu: &Gpu,
        layouts: &Layouts,
        key: Key,
        how: How,
    ) -> (Set, impl Future<Output = ()> + 'static) {
        let How { serial, log, salt } = how;
        let device = gpu.device.clone();
        let now = gpu.hooks.now;
        let t0 = now();
        let modules: Vec<_> = MODULES
            .iter()
            .map(|m| {
                let source = match m.standin && salt != 0 {
                    true => m
                        .source
                        .replace(STANDIN_SALT, &format!("{STANDIN_SALT}{salt}"))
                        .into(),
                    false => m.source.into(),
                };
                device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(m.name),
                    source: wgpu::ShaderSource::Wgsl(source),
                })
            })
            .chain([device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("no_colour"),
                source: wgpu::ShaderSource::Wgsl(NO_COLOUR.into()),
            })])
            .collect();
        let mut order: Vec<Order> = RENDER
            .iter()
            .enumerate()
            .filter(|(_, r)| key.has(r))
            .map(|(i, r)| (key.first(r), i, true))
            .chain((0..COMPUTE.len()).map(|i| (true, i, false)))
            .collect();
        order.sort_by_key(|&(first, ..)| !first);
        let slots = Rc::new(RefCell::new(Slots {
            render: vec![None; RENDER.len()],
            compute: vec![None; COMPUTE.len()],
            progress: Progress {
                total: order.len(),
                first: order.iter().filter(|o| o.0).count(),
                ..Default::default()
            },
        }));
        let set = Set {
            key,
            device: device.clone(),
            modules,
            layouts: layouts.clone(),
            slots: slots.clone(),
            log,
        };
        let (modules, layouts) = (set.modules.clone(), set.layouts.clone());
        let issue = move |&(_, i, render): &Order| -> Pin<Box<dyn Future<Output = Made>>> {
            if render {
                let f = describe(&RENDER[i], &key, &modules, &layouts, |d| {
                    device.create_render_pipeline_async(d)
                });
                Box::pin(async move { Made::Render(i, f.await) })
            } else {
                let f = describe_compute(&COMPUTE[i], &modules, &layouts, |d| {
                    device.create_compute_pipeline_async(d)
                });
                Box::pin(async move { Made::Compute(i, f.await) })
            }
        };
        let fill = async move {
            // Every creation is issued before the first is awaited: the browser compiles them in parallel.
            let mut pending: Vec<_> = if serial {
                Vec::new()
            } else {
                order.iter().map(&issue).collect()
            };
            slots.borrow_mut().progress.issue_ms = now() - t0;
            for (n, o) in order.iter().enumerate() {
                let made = if serial {
                    issue(o).await
                } else {
                    pending[n].as_mut().await
                };
                let mut s = slots.borrow_mut();
                let name = match made {
                    Made::Render(i, p) => {
                        s.render[i] = Some(p);
                        RENDER[i].name
                    }
                    Made::Compute(i, p) => {
                        s.compute[i] = Some(p);
                        COMPUTE[i].name
                    }
                };
                if let Some(log) = log {
                    let phase = if o.0 { "first" } else { "rest" };
                    log(&format!(
                        "[pipelines] made {name} ({phase}) at {:.1} ms",
                        now() - t0
                    ));
                }
                let p = &mut s.progress;
                p.made += 1;
                if p.made == p.first {
                    p.first_ms = Some(now() - t0);
                }
                if p.made == p.total {
                    p.all_ms = Some(now() - t0);
                }
            }
        };
        (set, fill)
    }

    pub fn progress(&self) -> Progress {
        self.slots.borrow().progress
    }

    /// `progress` read later, without the set (a set that took another's place, timed as it fills).
    pub fn progress_cell(&self) -> impl Fn() -> Progress + 'static {
        let slots = self.slots.clone();
        move || slots.borrow().progress
    }

    /// The first view's part is ready (the cover may lift).
    pub fn first_ready(&self) -> bool {
        self.progress().first_ms.is_some()
    }

    pub fn ready(&self) -> bool {
        self.progress().all_ms.is_some()
    }

    /// The row's pipeline; made at once, and counted in `made_in_play`, if it is not ready yet.
    pub fn render(&self, row: usize) -> wgpu::RenderPipeline {
        if let Some(p) = &self.slots.borrow().render[row] {
            return p.clone();
        }
        MADE_IN_PLAY.fetch_add(1, Ordering::Relaxed);
        let p = describe(&RENDER[row], &self.key, &self.modules, &self.layouts, |d| {
            self.device.create_render_pipeline(d)
        });
        if let Some(log) = self.log {
            log(&format!("[pipelines] made {} (play)", RENDER[row].name));
        }
        self.slots.borrow_mut().render[row] = Some(p.clone());
        p
    }

    pub fn compute(&self, row: usize) -> wgpu::ComputePipeline {
        if let Some(p) = &self.slots.borrow().compute[row] {
            return p.clone();
        }
        MADE_IN_PLAY.fetch_add(1, Ordering::Relaxed);
        let p = describe_compute(&COMPUTE[row], &self.modules, &self.layouts, |d| {
            self.device.create_compute_pipeline(d)
        });
        if let Some(log) = self.log {
            log(&format!("[pipelines] made {} (play)", COMPUTE[row].name));
        }
        self.slots.borrow_mut().compute[row] = Some(p.clone());
        p
    }

    /// Every message the device's compiler gave on the modules: (module, message). Empty when all compiled clean.
    pub fn messages(&self) -> impl Future<Output = Vec<(&'static str, String)>> + 'static {
        let infos: Vec<_> = self
            .modules
            .iter()
            .map(|m| m.get_compilation_info())
            .collect();
        async move {
            let mut out = Vec::new();
            for (m, info) in MODULES.iter().zip(infos) {
                for msg in info.await.messages {
                    out.push((m.name, format!("{:?}: {}", msg.message_type, msg.message)));
                }
            }
            out
        }
    }
}

/// The render row named `name` in `pass`.
pub fn find(name: &str, pass: Pass) -> Option<usize> {
    RENDER.iter().position(|r| r.name == name && r.pass == pass)
}

/// The compute row named `name`.
pub fn find_compute(name: &str) -> Option<usize> {
    COMPUTE.iter().position(|r| r.name == name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::quality::{GraphicsPreset, quality};

    fn validate(name: &str, source: &str) -> Result<(), String> {
        let module = naga::front::wgsl::parse_str(source)
            .map_err(|e| e.emit_to_string_with_path(source, name))?;
        naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        )
        .validate(&module)
        .map(|_| ())
        .map_err(|e| format!("{name}: {}", e.emit_to_string(source)))
    }

    #[test]
    fn every_wgsl_file_and_module_validates() {
        let mut errors = Vec::new();
        for (file, source) in FILES {
            errors.extend(validate(file, source).err());
        }
        for m in MODULES {
            errors.extend(validate(m.name, m.source).err());
        }
        println!(
            "naga: {} files and {} modules valid",
            FILES.len(),
            MODULES.len()
        );
        assert!(errors.is_empty(), "{}", errors.join("\n"));
    }

    /// (first view's part, whole set)
    fn count(key: &Key) -> (usize, usize) {
        let rows: Vec<_> = RENDER.iter().filter(|r| key.has(r)).collect();
        let first = rows.iter().filter(|r| key.first(r)).count() + COMPUTE.len();
        (first, rows.len() + COMPUTE.len())
    }

    fn key(preset: GraphicsPreset) -> Key {
        let q = quality(preset);
        Key {
            samples: if q.msaa_samples >= 4.0 { 4 } else { 1 },
            scene: wgpu::TextureFormat::Rg11b10Ufloat,
            canvas: wgpu::TextureFormat::Bgra8Unorm,
            prepass: q.contact_shading,
            lamp_shadows: q.lamp_shadows > 0.0,
            anisotropy: q.anisotropy as u16,
        }
    }

    #[test]
    fn the_table_prints_its_count() {
        println!(
            "pipeline table: {} render rows ({} dev), {} compute; {} modules ({} stand-ins)",
            RENDER.len(),
            RENDER.iter().filter(|r| r.dev).count(),
            COMPUTE.len(),
            MODULES.len(),
            MODULES.iter().filter(|m| m.standin).count()
        );
        for preset in [
            GraphicsPreset::Low,
            GraphicsPreset::Medium,
            GraphicsPreset::High,
        ] {
            let (first, total) = count(&key(preset));
            println!("  {preset:?}: {total} pipelines, {first} in the first view's set");
            assert!(
                (80..=220).contains(&total),
                "{preset:?}: {total}, far from the 120 to 180 planned"
            );
        }
        // Medium and High share their set (same samples and formats).
        assert_eq!(
            count(&key(GraphicsPreset::Medium)),
            count(&key(GraphicsPreset::High))
        );
    }

    #[test]
    fn rows_are_unique_and_depth_passes_read_little() {
        let mut seen = std::collections::HashSet::new();
        for r in RENDER {
            assert!(
                seen.insert((r.name, r.pass as u8)),
                "{} {:?} twice",
                r.name,
                r.pass
            );
            assert!(r.module < MODULES.len());
            let depth = matches!(r.pass, Pass::Prepass | Pass::Sun | Pass::Lamp);
            if depth && !r.cutout {
                assert!(
                    matches!(
                        r.vertex,
                        Vertex::StaticPosition
                            | Vertex::HousePosition
                            | Vertex::TerrainPosition
                            | Vertex::None
                    ),
                    "{}: a depth pass declares only the position",
                    r.name
                );
            }
            if matches!(r.pass, Pass::Sun | Pass::Lamp) {
                assert!(
                    !matches!(r.vertex, Vertex::House | Vertex::HousePosition),
                    "{}: shadows ignore the cut stream",
                    r.name
                );
            }
        }
        assert!(
            RENDER.iter().any(|r| r.lines && r.dev),
            "the line-list debug pipelines"
        );
    }

    #[test]
    fn assembling_resolves_includes_once_and_ifs() {
        let m = MODULES
            .iter()
            .find(|m| m.source.contains("fn local_vertex"))
            .unwrap();
        assert_eq!(m.source.matches("struct Frame {").count(), 1);
        assert_eq!(m.source.matches("fn unpack_colour").count(), 1);
        assert!(
            !m.source.contains("#if")
                && !m.source.contains("#include")
                && !m.source.contains("//@")
        );
        let prepass = MODULES
            .iter()
            .find(|m| m.name.contains("PASS_PREPASS") && m.name.contains("VERTEX_STATIC_POSITION"))
            .unwrap();
        assert!(!prepass.source.contains("@location(1) normal: vec4i"));
    }

    /// On the machine's GPU: every pipeline of the Low and the Medium set is made without an error, and none in play.
    #[test]
    fn every_pipeline_is_made_on_the_device() {
        fn error(e: &str) {
            panic!("{e}");
        }
        let hooks = crate::device::Hooks {
            lost: |_| {},
            error,
            now: || 0.0,
        };
        let Ok(gpu) = pollster::block_on(Gpu::new(None, 64, 64, hooks)) else {
            eprintln!("no GPU here: skipped");
            return;
        };
        let layouts = Layouts::new(&gpu.device);
        let rg11 = gpu
            .features
            .contains(wgpu::Features::RG11B10UFLOAT_RENDERABLE);
        for preset in [GraphicsPreset::Low, GraphicsPreset::Medium] {
            let k = key(preset);
            let k = Key {
                canvas: gpu.format,
                scene: if rg11 {
                    k.scene
                } else {
                    wgpu::TextureFormat::Rgba16Float
                },
                ..k
            };
            let (set, fill) = Set::start(&gpu, &layouts, k, How::default());
            pollster::block_on(fill);
            let p = set.progress();
            assert_eq!(p.made, p.total);
            assert!(set.first_ready() && set.ready());
            let messages = pollster::block_on(set.messages());
            assert!(messages.is_empty(), "{messages:?}");
            for (i, _) in RENDER.iter().enumerate().filter(|(_, r)| k.has(r)) {
                set.render(i);
            }
            for i in 0..COMPUTE.len() {
                set.compute(i);
            }
        }
        assert_eq!(made_in_play(), 0);
    }
}
