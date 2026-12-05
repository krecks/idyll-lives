//! The measure of the GPU-driven core on a real mesh set (RUST-PLAN.md R-02, 2.2 "Draws"): a scene taken out of
//! the TS client (`tools/bench/rs-gpu-capture.mjs`: every mesh instance of the village save, its cameras and sun)
//! is put through the core and drawn in the ten views a frame can have (main, sun still, sun movers, four lamp
//! layers, two mirrors, thumbnail), by indexed batches or by cluster pulling, with templates merged or not. The
//! bench (`tools/bench/rs-gpu.mjs`, `?probe=gpu`) reads the draw commands a view, the GPU times and the glue calls
//! from it, and checks the cull's lists against the CPU's.
//!
//! The picture is a sun-lit vertex colour (`probe.wgsl`): the geometry's cost, not the game's shading.

use super::cull::{self, Reference, View, view};
use super::draws::{Issued, Path, Recorder, Target};
use super::instances::{InstanceRow, flags};
use super::meshes::{self, NONE, Vertex};
use super::{Config, Core, Readback};
use crate::device::Gpu;
use crate::frame::Frame;
use std::collections::HashMap;

/// A camera of the capture: where it is and how it looks (game space).
#[derive(Clone, Copy, Debug, Default)]
pub struct Camera {
    pub eye: [f32; 3],
    pub forward: [f32; 3],
    pub up: [f32; 3],
    pub fov_y: f32,
    pub near: f32,
    pub far: f32,
}

/// A draw of the capture: one mesh at each of its copies.
#[derive(Clone, Debug, Default)]
pub struct SetDraw {
    pub mesh: u32,
    /// The capture's flags: 1 casts shadows, 2 blended, 4 only casts, 8 posed, 16 cut out, 32 hidden, 64 both faces.
    pub flags: u32,
    /// Draws placed by the same matrices (a template's meshes) share it.
    pub group: u32,
    pub material: u32,
    /// The pipeline it would be drawn by.
    pub kind: u32,
    pub instances: Vec<[[f32; 4]; 3]>,
}

/// A captured scene.
#[derive(Clone, Debug, Default)]
pub struct MeshSet {
    pub cameras: Vec<Camera>,
    /// The way to the sun.
    pub sun: [f32; 3],
    pub meshes: Vec<(Vec<Vertex>, Vec<u32>)>,
    pub draws: Vec<SetDraw>,
}

impl MeshSet {
    /// The file `rs-gpu-capture.mjs` writes (its layout is described there).
    pub fn parse(bytes: &[u8]) -> Result<MeshSet, String> {
        let mut at = 0usize;
        let mut take = |n: usize| -> Result<&[u8], String> {
            let part = bytes.get(at..at + n).ok_or("the mesh set is cut short")?;
            at += n;
            Ok(part)
        };
        let head: Vec<u32> = bytemuck::pod_collect_to_vec(take(32)?);
        if head[0] != 0x534d_4c4c || head[1] != 1 {
            return Err("not a mesh set (version 1)".into());
        }
        let [meshes, draws, instances, vertices, indices, cameras] =
            std::array::from_fn(|k| head[2 + k] as usize);
        let cameras: Vec<f32> = bytemuck::pod_collect_to_vec(take(cameras * 64)?);
        let sun: Vec<f32> = bytemuck::pod_collect_to_vec(take(16)?);
        let mesh_rows: Vec<[u32; 4]> = bytemuck::pod_collect_to_vec(take(meshes * 16)?);
        let draw_rows: Vec<[u32; 8]> = bytemuck::pod_collect_to_vec(take(draws * 32)?);
        let vertices: Vec<Vertex> = bytemuck::pod_collect_to_vec(take(vertices * 32)?);
        let indices: Vec<u32> = bytemuck::pod_collect_to_vec(take(indices * 4)?);
        let rows: Vec<[[f32; 4]; 3]> = bytemuck::pod_collect_to_vec(take(instances * 48)?);
        fn part<T: Clone>(list: &[T], first: u32, count: u32) -> Option<Vec<T>> {
            list.get(first as usize..first as usize + count as usize)
                .map(<[T]>::to_vec)
        }
        let mut set = MeshSet {
            cameras: cameras
                .as_chunks::<16>()
                .0
                .iter()
                .map(|c| Camera {
                    eye: [c[0], c[1], c[2]],
                    forward: [c[3], c[4], c[5]],
                    up: [c[6], c[7], c[8]],
                    fov_y: c[9],
                    near: c[11],
                    far: c[12],
                })
                .collect(),
            sun: [sun[0], sun[1], sun[2]],
            ..MeshSet::default()
        };
        for [first_vertex, vertex_count, first_index, index_count] in mesh_rows {
            let vertices = part(&vertices, first_vertex, vertex_count);
            let indices = part(&indices, first_index, index_count);
            let (Some(vertices), Some(indices)) = (vertices, indices) else {
                return Err("a mesh reaches past the file".into());
            };
            if indices.iter().any(|i| *i >= vertex_count) {
                return Err("an index reaches past its mesh".into());
            }
            set.meshes.push((vertices, indices));
        }
        for [mesh, first, count, flags, group, material, kind, _] in draw_rows {
            if mesh as usize >= set.meshes.len() {
                return Err("a draw of no mesh".into());
            }
            set.draws.push(SetDraw {
                mesh,
                flags,
                group,
                material,
                kind,
                instances: part(&rows, first, count).ok_or("a draw reaches past the file")?,
            });
        }
        Ok(set)
    }
}

/// How a scene is put through the core.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mode {
    /// A template's meshes merged into one (draws placed by the same matrices with the same pipeline and flags).
    pub merged: bool,
    /// Triangles a cluster; 0: no mesh has clusters.
    pub cluster_tris: u32,
    /// Meshes with fewer triangles than this have no clusters: they stay indexed batches in every view.
    pub min_tris: u32,
    /// The views that pull clusters, a bit a view (`VIEWS`' order).
    pub pulled: u32,
    /// The side of a region's square (m): the stand-in for lots, street groups and land rings.
    pub region: f32,
    /// Which of the capture's cameras the main view is.
    pub camera: usize,
    /// The views drawn a frame, a bit a view.
    pub drawn: u32,
    /// `Config::first_instance`.
    pub first_instance: Option<bool>,
    /// The main camera goes round its target once in this many seconds (0: it stands).
    pub round_s: f32,
}

impl Default for Mode {
    fn default() -> Mode {
        Mode {
            merged: true,
            cluster_tris: 0,
            min_tris: 0,
            pulled: 0,
            region: 64.0,
            camera: 0,
            drawn: (1 << VIEWS.len()) - 1,
            first_instance: None,
            round_s: 60.0,
        }
    }
}

/// The views of a frame, in the order of the plan's passes.
pub const VIEWS: [&str; 10] = [
    "main",
    "sun still",
    "sun movers",
    "lamp 0",
    "lamp 1",
    "lamp 2",
    "lamp 3",
    "mirror 0",
    "mirror 1",
    "thumbnail",
];

/// The capture's flag bits.
const SET_CASTS: u32 = 1;
const SET_BLEND: u32 = 2;
const SET_ONLY_CASTS: u32 = 4;
const SET_POSED: u32 = 8;
const SET_HIDDEN: u32 = 32;
const SET_BOTH: u32 = 64;

/// The sun map's square reaches this far from the lot (m), and the lamps and mirrors this far.
const SUN_REACH: f32 = 40.0;
const LAMP_REACH: f32 = 12.0;
const MIRROR_REACH: f32 = 60.0;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Bytes from one view's block to the next (the least step of a uniform binding's offset).
const BLOCK: u64 = 256;

type Mat = [f32; 16];
/// A copy's transform: three rows of four.
type Rows = [[f32; 4]; 3];

fn mul(a: &Mat, b: &Mat) -> Mat {
    std::array::from_fn(|i| {
        let (c, r) = (i / 4, i % 4);
        (0..4).map(|k| a[k * 4 + r] * b[c * 4 + k]).sum()
    })
}

fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let len = dot(a, a).sqrt().max(1e-20);
    a.map(|c| c / len)
}

/// The view matrix of an eye looking along `forward` (game space: left-handed, y up).
fn look(eye: [f32; 3], forward: [f32; 3], up: [f32; 3]) -> Mat {
    let z = unit(forward);
    let x = unit(cross(up, z));
    let y = cross(z, x);
    [
        x[0],
        y[0],
        z[0],
        0.0,
        x[1],
        y[1],
        z[1],
        0.0,
        x[2],
        y[2],
        z[2],
        0.0,
        -dot(x, eye),
        -dot(y, eye),
        -dot(z, eye),
        1.0,
    ]
}

/// A perspective projection with reversed depth (1 at `near`, 0 at `far`).
fn perspective(fov_y: f32, aspect: f32, near: f32, far: f32) -> Mat {
    let f = 1.0 / (fov_y * 0.5).tan();
    let mut m = [0.0; 16];
    m[0] = f / aspect;
    m[5] = f;
    m[10] = near / (near - far);
    m[11] = 1.0;
    m[14] = near * far / (far - near);
    m
}

/// A parallel projection of a box `half` to each side and `near` to `far` deep, with reversed depth.
fn parallel(half: f32, near: f32, far: f32) -> Mat {
    let mut m = [0.0; 16];
    m[0] = 1.0 / half;
    m[5] = 1.0 / half;
    m[10] = -1.0 / (far - near);
    m[14] = far / (far - near);
    m[15] = 1.0;
    m
}

/// The pass a view is drawn in.
struct Pass {
    colour: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    target: Target,
    /// Group 0 of the indexed and of the cluster path.
    groups: [Option<wgpu::BindGroup>; 2],
}

/// The pipelines of one kind of pass: by capture kind, the indexed and the cluster one.
type Pipelines = Vec<[Option<wgpu::RenderPipeline>; 2]>;

/// What the bundles are recorded from.
struct Passes {
    passes: Vec<Pass>,
    /// Every view's block (its view-projection and the sun), `BLOCK` bytes apart: one upload a frame.
    blocks: wgpu::Buffer,
    /// `pipelines[target class]`: the main view's, the depth-only views', the small colour views'.
    pipelines: [Pipelines; 3],
    /// The kinds drawn blended (the second phase).
    blended: Vec<bool>,
}

fn class(target: &Target) -> usize {
    match (target.colour, target.samples) {
        (Some(_), 4) => 0,
        (None, _) => 1,
        _ => 2,
    }
}

impl Recorder for Passes {
    fn target(&self, view: usize) -> Target {
        self.passes[view].target
    }

    fn pipeline(
        &self,
        view: usize,
        phase: usize,
        pipeline: u32,
        path: Path,
    ) -> Option<&wgpu::RenderPipeline> {
        // The opaque kinds, then the blended ones.
        if self.blended[pipeline as usize] != (phase == 1) {
            return None;
        }
        self.pipelines[class(&self.passes[view].target)][pipeline as usize][path as usize].as_ref()
    }

    fn bind<'a>(
        &'a self,
        view: usize,
        _phase: usize,
        path: Path,
        bundle: &mut dyn crate::gpu::draws::Encoder<'a>,
    ) {
        if let Some(group) = &self.passes[view].groups[path as usize] {
            bundle.set_bind_group(0, group, &[]);
        }
    }
}

/// What the scene became in the core.
#[derive(Clone, Copy, Debug, Default)]
pub struct Built {
    pub meshes: u32,
    pub instances: u32,
    pub regions: u32,
    pub batches: u32,
    pub slots: u32,
    pub clusters: u32,
    pub pipelines: u32,
    /// GPU bytes: geometry, and the core's other buffers.
    pub geometry: u64,
    pub other: u64,
}

/// A view's numbers from the check against the CPU's cull.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    /// Draw commands whose count is not zero.
    pub live: u32,
    /// Entries of the visible lists: instances of indexed batches, (instance, cluster) pairs.
    pub instances: u32,
    pub pairs: u32,
    /// Triangles drawn, and vertex shader runs (an indexed batch's vertices once a copy; three a triangle slot
    /// of a pulled cluster).
    pub triangles: u64,
    pub vertex_runs: u64,
}

/// The check's answer.
#[derive(Clone, Debug)]
pub struct Checked {
    /// Counts and order equal the CPU's cull but for `turned` entries rounding could turn; or what differs.
    pub equal: Result<u32, String>,
    /// Entries the CPU's cull is not sure of (within a hair of a plane, a LOD distance or a cone's edge).
    pub unsure: u32,
    pub views: Vec<Seen>,
}

pub struct Measure {
    pub core: Core,
    pub mode: Mode,
    pub built: Built,
    passes: Passes,
    layouts: [wgpu::BindGroupLayout; 2],
    /// The core's generation the bind groups were made for.
    bound: Option<u32>,
    camera: Camera,
    sun: [f32; 3],
    /// What the main camera goes round.
    pivot: [f32; 3],
    size: (u32, u32),
    views: Vec<View>,
    /// The last frame's draws, a view.
    pub issued: Vec<Issued>,
    reading: Option<(Readback, Vec<View>)>,
}

impl Measure {
    /// The scene in the core, the passes and the pipelines. `kinds`: the capture's pipeline kinds at most.
    pub fn new(gpu: &Gpu, set: &MeshSet, mode: Mode) -> Measure {
        let total =
            |f: fn(&(Vec<Vertex>, Vec<u32>)) -> usize| set.meshes.iter().map(f).sum::<usize>();
        let mut core = Core::new(
            gpu,
            &Config {
                views: VIEWS.len() as u32,
                phases: 2,
                cluster_tris: mode.cluster_tris.max(1),
                vertices: total(|m| m.0.len()) as u32 + 1024,
                indices: total(|m| m.1.len()) as u32 + 1024,
                instances: set.draws.iter().map(|d| d.instances.len()).sum::<usize>() as u32,
                first_instance: mode.first_instance,
            },
        );
        let clustered = mode.cluster_tris > 0;

        // The draws as (mesh in the core, pipeline, flags, copies): a template's draws merged into one.
        let mut placed: Vec<(u32, u32, u32, &[Rows])> = Vec::new();
        // (A blended draw keeps its place in the CPU's order: its mesh has no clusters.)
        let mut made: HashMap<(Vec<(u32, u32)>, bool), u32> = HashMap::new();
        let mut add = |core: &mut Core, parts: Vec<(u32, u32)>, flags: u32| {
            let triangles: usize = parts
                .iter()
                .map(|(mesh, _)| set.meshes[*mesh as usize].1.len() / 3)
                .sum();
            let clustered =
                clustered && flags & SET_BLEND == 0 && triangles >= mode.min_tris as usize;
            *made
                .entry((parts, clustered))
                .or_insert_with_key(|(parts, clustered)| {
                    let list: Vec<(&[Vertex], &[u32], u16)> = parts
                        .iter()
                        .map(|(mesh, material)| {
                            let (v, i) = &set.meshes[*mesh as usize];
                            (v.as_slice(), i.as_slice(), *material as u16)
                        })
                        .collect();
                    let (vertices, indices) = meshes::merge(&list);
                    core.meshes
                        .add(gpu, None, &vertices, &indices, *clustered, true)
                        .expect("room for the mesh")
                })
        };
        if mode.merged {
            let mut templates: HashMap<(u32, u32, u32), Vec<&SetDraw>> = HashMap::new();
            let mut order = Vec::new();
            for draw in &set.draws {
                let key = (draw.group, draw.kind, draw.flags);
                templates
                    .entry(key)
                    .or_insert_with(|| {
                        order.push(key);
                        Vec::new()
                    })
                    .push(draw);
            }
            for key in order {
                let draws = &templates[&key];
                let mut parts: Vec<(u32, u32)> =
                    draws.iter().map(|d| (d.mesh, d.material)).collect();
                parts.sort_unstable();
                let mesh = add(&mut core, parts, key.2);
                placed.push((mesh, key.1, key.2, &draws[0].instances));
            }
        } else {
            for draw in &set.draws {
                let mesh = add(&mut core, vec![(draw.mesh, draw.material)], draw.flags);
                placed.push((mesh, draw.kind, draw.flags, &draw.instances));
            }
        }

        // The instances, each in the region its place falls in.
        let cell = |p: [f32; 3]| {
            (
                (p[0] / mode.region).floor() as i32,
                (p[2] / mode.region).floor() as i32,
            )
        };
        let mut regions: HashMap<(i32, i32), (u32, f32)> = HashMap::new();
        let mut kinds = 0;
        let mut instances = 0;
        for (mesh, kind, set_flags, copies) in placed {
            kinds = kinds.max(kind + 1);
            let mut flags = 0;
            if set_flags & SET_CASTS != 0 {
                flags |= flags::CASTS_SUN | flags::CASTS_LAMP;
            }
            if set_flags & SET_ONLY_CASTS == 0 {
                flags |= flags::SHOWN;
            }
            if set_flags & SET_POSED != 0 {
                flags |= flags::MOVER;
            }
            if set_flags & SET_HIDDEN != 0 {
                flags |= flags::HIDDEN;
            }
            if set_flags & SET_BOTH != 0 {
                flags |= flags::BOTH_FACES;
            }
            let sphere = core.meshes.row(mesh).sphere;
            for rows in copies {
                let row = InstanceRow::new(*rows, mesh, flags);
                let centre = row.point([sphere[0], sphere[1], sphere[2]]);
                let key = cell(centre);
                let middle = [
                    (key.0 as f32 + 0.5) * mode.region,
                    0.0,
                    (key.1 as f32 + 0.5) * mode.region,
                ];
                let reach = dot(sub(centre, middle), sub(centre, middle)).sqrt()
                    + sphere[3] * row.scale2().sqrt();
                let region = regions
                    .entry(key)
                    .or_insert_with(|| (core.draws.add_region([0.0; 4]), 0.0));
                region.1 = region.1.max(reach);
                let id = core.instances.add(row);
                core.draws.place(region.0, kind, id);
                instances += 1;
            }
        }
        for ((x, z), (region, reach)) in &regions {
            let middle = [
                (*x as f32 + 0.5) * mode.region,
                0.0,
                (*z as f32 + 0.5) * mode.region,
                *reach,
            ];
            core.draws.set_sphere(*region, middle);
        }

        // The passes: the main view on the canvas through four samples, the sun's and the lamps' depth maps, the
        // mirrors' and the thumbnail's small pictures.
        let size = gpu.size();
        let texture = |label, (width, height): (u32, u32), format, samples| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let blocks = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("views"),
            size: VIEWS.len() as u64 * BLOCK,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let passes: Vec<Pass> = (0..VIEWS.len())
            .map(|v| {
                let (size, colour, samples) = match v {
                    0 => (size, true, 4),
                    1 | 2 => ((2048, 2048), false, 1),
                    3..=6 => ((1024, 1024), false, 1),
                    7 | 8 => ((size.0 / 2, size.1 / 2), true, 1),
                    _ => ((320, 180), true, 1),
                };
                Pass {
                    colour: colour.then(|| texture(VIEWS[v], size, gpu.format, samples)),
                    depth: texture(VIEWS[v], size, DEPTH, samples),
                    target: Target {
                        colour: colour.then_some(gpu.format),
                        depth: Some(DEPTH),
                        samples,
                    },
                    groups: [None, None],
                }
            })
            .collect();

        // The pipelines: one a kind, a path and a kind of pass, each with a state of its own.
        let source = include_str!("probe.wgsl");
        let source = if core.first_instance {
            source.replace("FIRST", "instance")
        } else {
            source
                .replace("//FIRST ", "")
                .replace("FIRST", "first.value + instance")
        };
        let module = gpu
            .device
            .create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("probe"),
                source: wgpu::ShaderSource::Wgsl(source.into()),
            });
        let buffer = |binding, ty, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let read = wgpu::BufferBindingType::Storage { read_only: true };
        let vertex = wgpu::ShaderStages::VERTEX;
        let entries: Vec<_> = std::iter::once(buffer(
            0,
            wgpu::BufferBindingType::Uniform,
            vertex | wgpu::ShaderStages::FRAGMENT,
        ))
        .chain((1..7).map(|b| buffer(b, read, vertex)))
        .collect();
        let layout = |entries: &[wgpu::BindGroupLayoutEntry]| {
            gpu.device
                .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("probe"),
                    entries,
                })
        };
        let layouts = [layout(&entries[..3]), layout(&entries)];
        let pipeline_layouts = [0, 1].map(|path| {
            let mut groups = vec![Some(&layouts[path])];
            groups.extend(core.draws.firsts_layout().map(Some));
            gpu.device
                .create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("probe"),
                    bind_group_layouts: &groups,
                    immediate_size: 0,
                })
        });
        // A kind's state as the capture's draws have it.
        let mut state = vec![0u32; kinds as usize];
        for draw in &set.draws {
            state[draw.kind as usize] |= draw.flags & (SET_BLEND | SET_BOTH);
        }
        let constants = |kind: u32| {
            [
                ("CLUSTER_TRIS", f64::from(mode.cluster_tris.max(1))),
                ("TINT", f64::from(kind)),
            ]
        };
        let mut count = 0;
        let pipelines = [
            Target {
                colour: Some(gpu.format),
                depth: Some(DEPTH),
                samples: 4,
            },
            Target {
                colour: None,
                depth: Some(DEPTH),
                samples: 1,
            },
            Target {
                colour: Some(gpu.format),
                depth: Some(DEPTH),
                samples: 1,
            },
        ]
        .map(|target| {
            (0..kinds)
                .map(|kind| {
                    let blend = state[kind as usize] & SET_BLEND != 0;
                    [Path::Indexed, Path::Clusters].map(|path| {
                        // (Blended things cast no shadow; no cluster pipelines without clusters.)
                        if (blend && target.colour.is_none())
                            || (path == Path::Clusters && !clustered)
                        {
                            return None;
                        }
                        count += 1;
                        let constants = constants(kind);
                        let options = wgpu::PipelineCompilationOptions {
                            constants: &constants,
                            ..Default::default()
                        };
                        let targets = [target.colour.map(|format| wgpu::ColorTargetState {
                            format,
                            blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                            write_mask: wgpu::ColorWrites::ALL,
                        })];
                        Some(
                            gpu.device
                                .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                                    label: Some("probe"),
                                    layout: Some(&pipeline_layouts[path as usize]),
                                    vertex: wgpu::VertexState {
                                        module: &module,
                                        entry_point: Some(match path {
                                            Path::Indexed => "indexed",
                                            Path::Clusters => "pulled",
                                        }),
                                        compilation_options: options.clone(),
                                        buffers: match path {
                                            Path::Indexed => &[Some(wgpu::VertexBufferLayout {
                                                array_stride: 32,
                                                step_mode: wgpu::VertexStepMode::Vertex,
                                                attributes: &Vertex::ATTRIBUTES,
                                            })],
                                            Path::Clusters => &[],
                                        },
                                    },
                                    primitive: wgpu::PrimitiveState {
                                        // (The meshes' winding: `gpu/meshes.rs`.)
                                        front_face: wgpu::FrontFace::Ccw,
                                        cull_mode: (state[kind as usize] & SET_BOTH == 0)
                                            .then_some(wgpu::Face::Back),
                                        ..Default::default()
                                    },
                                    depth_stencil: Some(wgpu::DepthStencilState {
                                        format: DEPTH,
                                        depth_write_enabled: Some(!blend),
                                        depth_compare: Some(wgpu::CompareFunction::GreaterEqual),
                                        stencil: Default::default(),
                                        // (A state of its own a kind where there is no colour to tell them by.)
                                        bias: wgpu::DepthBiasState {
                                            constant: if target.colour.is_none() {
                                                -(kind as i32)
                                            } else {
                                                0
                                            },
                                            ..Default::default()
                                        },
                                    }),
                                    multisample: wgpu::MultisampleState {
                                        count: target.samples,
                                        ..Default::default()
                                    },
                                    fragment: target.colour.map(|_| wgpu::FragmentState {
                                        module: &module,
                                        entry_point: Some("lit"),
                                        compilation_options: options.clone(),
                                        targets: &targets,
                                    }),
                                    multiview_mask: None,
                                    cache: None,
                                }),
                        )
                    })
                })
                .collect::<Pipelines>()
        });

        // Where the main camera looks at the ground: what it goes round, and where the sun map, the lamps and
        // the mirrors are.
        let camera = set.cameras.get(mode.camera).copied().unwrap_or(Camera {
            eye: [0.0, 10.0, -20.0],
            forward: [0.0, -0.4, 0.9],
            up: [0.0, 1.0, 0.0],
            fov_y: 0.7,
            near: 0.5,
            far: 2600.0,
        });
        let forward = unit(camera.forward);
        let ahead = if forward[1] < -0.05 {
            (camera.eye[1] / -forward[1]).min(400.0)
        } else {
            30.0
        };
        let pivot = std::array::from_fn(|k| camera.eye[k] + forward[k] * ahead);
        let mut measure = Measure {
            mode,
            built: Built {
                meshes: core.meshes.table.len(),
                instances,
                regions: regions.len() as u32,
                clusters: core.meshes.clusters.len(),
                pipelines: count,
                ..Built::default()
            },
            core,
            passes: Passes {
                passes,
                blocks,
                pipelines,
                blended: state.iter().map(|s| s & SET_BLEND != 0).collect(),
            },
            layouts,
            bound: None,
            camera,
            sun: unit(set.sun),
            pivot,
            size,
            views: Vec::new(),
            issued: vec![Issued::default(); VIEWS.len()],
            reading: None,
        };
        // Everything uploaded once, outside a frame (the loading cover's part).
        let views = measure.views(0.0);
        measure
            .core
            .upload(&gpu.device, &views, |buffer, offset, data| {
                gpu.queue.write_buffer(buffer, offset, data)
            });
        (measure.built.batches, measure.built.slots) = measure.core.draws.used();
        (measure.built.geometry, measure.built.other) = measure.core.bytes();
        measure
    }

    /// The frame's views at `seconds` on the shown clock, and each one's view-projection.
    fn projections(&self, seconds: f32) -> Vec<(Mat, [f32; 3], u32, u32, u32)> {
        let c = &self.camera;
        // The main camera, turned round the pivot.
        let turn = if self.mode.round_s > 0.0 {
            seconds / self.mode.round_s * std::f32::consts::TAU
        } else {
            0.0
        };
        let (sin, cos) = turn.sin_cos();
        let round = |v: [f32; 3]| [v[0] * cos + v[2] * sin, v[1], v[2] * cos - v[0] * sin];
        let offset = round(sub(c.eye, self.pivot));
        let eye = std::array::from_fn(|k| self.pivot[k] + offset[k]);
        let aspect = self.size.0 as f32 / self.size.1.max(1) as f32;
        let main = mul(
            &perspective(c.fov_y, aspect, c.near, c.far),
            &look(eye, round(c.forward), round(c.up)),
        );
        let shown = flags::SHOWN;
        let cones = view::CONES;
        // The sun's square round the lot, seen from the sun.
        let down = self.sun.map(|c| -c);
        let above = std::array::from_fn(|k| self.pivot[k] + self.sun[k] * 300.0);
        let sun = mul(
            &parallel(SUN_REACH, 1.0, 600.0),
            &look(above, down, [0.0, 0.0, 1.0]),
        );
        let mut views = vec![
            (main, eye, shown, 0, cones),
            (sun, down, flags::CASTS_SUN, flags::MOVER, view::ORTHO),
            (sun, down, flags::CASTS_SUN | flags::MOVER, 0, view::ORTHO),
        ];
        // Four lamps under the ceilings of the lot, shining down.
        for k in 0..4 {
            let at = [
                self.pivot[0] + if k % 2 == 0 { -3.0 } else { 3.0 },
                self.pivot[1] + 2.6 + (k / 2) as f32 * 3.0,
                self.pivot[2] + if k < 2 { -3.0 } else { 3.0 },
            ];
            let lamp = mul(
                &perspective(2.2, 1.0, 0.05, LAMP_REACH),
                &look(at, [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]),
            );
            views.push((lamp, at, flags::CASTS_LAMP, 0, 0));
        }
        // Two mirrors on the lot's walls, looking across it.
        for k in 0..2 {
            let at = [self.pivot[0], self.pivot[1] + 1.5, self.pivot[2]];
            let way = if k == 0 {
                [1.0, 0.0, 0.2]
            } else {
                [-0.3, 0.0, -1.0]
            };
            let mirror = mul(
                &perspective(1.0, aspect, 0.1, MIRROR_REACH),
                &look(at, way, [0.0, 1.0, 0.0]),
            );
            views.push((mirror, at, shown, 0, cones));
        }
        views.push((main, eye, shown, 0, cones));
        views
    }

    fn views(&self, seconds: f32) -> Vec<View> {
        self.projections(seconds)
            .iter()
            .enumerate()
            .map(|(v, (m, eye, need, skip, flags))| {
                let pulls = if self.mode.cluster_tris > 0 && self.mode.pulled & (1 << v) != 0 {
                    view::CLUSTERS
                } else {
                    0
                };
                // (A view not drawn this frame is not culled either.)
                let off = if self.mode.drawn & (1 << v) == 0 {
                    view::OFF
                } else {
                    0
                };
                let mut view = View::new(m, *eye, *need, *skip, flags | pulls | off);
                // (Shadow and lamp views choose the LOD from the lot, never from the eye.)
                if (1..=6).contains(&v) {
                    view.lod = [self.pivot[0], self.pivot[1], self.pivot[2], 1.0];
                }
                view
            })
            .collect()
    }

    /// The bind groups, made again when the core has a new buffer.
    fn bind(&mut self, device: &wgpu::Device) {
        let generation = self.core.generation();
        if self.bound == Some(generation) {
            return;
        }
        self.bound = Some(generation);
        let core = &self.core;
        let visible = core.cull.visible.as_ref().expect("uploaded");
        let blocks = &self.passes.blocks;
        for (v, pass) in self.passes.passes.iter_mut().enumerate() {
            let buffers = [
                blocks,
                &core.instances.table.buffer,
                visible,
                &core.draws.slots.buffer,
                &core.meshes.table.buffer,
                &core.meshes.indices.buffer,
                &core.meshes.vertices.buffer,
            ];
            for path in 0..2 {
                let entries: Vec<_> = buffers[..if path == 0 { 3 } else { 7 }]
                    .iter()
                    .enumerate()
                    .map(|(b, buffer)| wgpu::BindGroupEntry {
                        binding: b as u32,
                        resource: if b == 0 {
                            wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer,
                                offset: v as u64 * BLOCK,
                                size: std::num::NonZeroU64::new(80),
                            })
                        } else {
                            buffer.as_entire_binding()
                        },
                    })
                    .collect();
                pass.groups[path] = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("probe"),
                    layout: &self.layouts[path],
                    entries: &entries,
                }));
            }
        }
    }

    /// A frame: the compute pass, then each drawn view's pass. The main view resolves into the canvas.
    pub fn draw(&mut self, frame: &mut Frame) {
        let gpu: &Gpu = frame.gpu;
        let seconds = (frame.shown_ms / 1000.0) as f32;
        self.views = self.views(seconds);
        let views = self.views.clone();
        self.core.compute(frame, &views, |_| {});
        self.bind(&gpu.device);
        let projections = self.projections(seconds);
        let mut blocks = [0f32; VIEWS.len() * BLOCK as usize / 4];
        for (v, projection) in projections.iter().enumerate() {
            let block = &mut blocks[v * BLOCK as usize / 4..];
            block[..16].copy_from_slice(&projection.0);
            block[16..19].copy_from_slice(&self.sun);
        }
        frame.write(&self.passes.blocks, 0, bytemuck::cast_slice(&blocks));
        let canvas = frame.view;
        for v in 0..VIEWS.len() {
            self.issued[v] = Issued::default();
            if self.mode.drawn & (1 << v) == 0 {
                continue;
            }
            let pass = &self.passes.passes[v];
            let colour = pass
                .colour
                .as_ref()
                .map(|view| wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    // (The main view's four samples resolve into the canvas.)
                    resolve_target: (v == 0).then_some(canvas),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: 0.62,
                            g: 0.75,
                            b: 0.88,
                            a: 1.0,
                        }),
                        // (A multisampled picture is resolved, never stored.)
                        store: if pass.target.samples > 1 {
                            wgpu::StoreOp::Discard
                        } else {
                            wgpu::StoreOp::Store
                        },
                    },
                });
            let colours = [colour];
            let mut encoder = frame.pass(
                VIEWS[v],
                wgpu::RenderPassDescriptor {
                    color_attachments: if colours[0].is_some() { &colours } else { &[] },
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &pass.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: if pass.target.colour.is_some() {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            let mut issued = Issued::default();
            for phase in 0..if pass.target.colour.is_some() { 2 } else { 1 } {
                let more = self
                    .core
                    .draw(&gpu.device, &mut encoder, v, phase, &self.passes);
                issued.draws += more.draws;
                issued.bundles += more.bundles;
                issued.rerecorded += more.rerecorded;
            }
            drop(encoder);
            self.issued[v] = issued;
            frame.drew(issued.draws);
            for _ in 0..issued.rerecorded {
                frame.rerecorded();
            }
        }
    }

    /// Starts the check of the last frame's cull against the CPU's (its lists are on their way back).
    pub fn check(&mut self, gpu: &Gpu) {
        self.reading = Some((self.core.read(gpu, true), self.views.clone()));
    }

    /// The check's answer, once the lists are back.
    pub fn checked(&mut self) -> Option<Checked> {
        let (indirect, visible) = self.reading.as_ref()?.0.take()?;
        let (_, views) = self.reading.take()?;
        let core = &self.core;
        let reference: Reference = cull::reference(
            &views,
            &core.draws.slots.rows,
            &core.draws.batches.rows,
            &core.instances.table.rows,
            &core.meshes.table.rows,
            &core.meshes.clusters.rows,
        );
        let (slot_capacity, batch_capacity) =
            (core.draws.slots.capacity(), core.draws.batches.capacity());
        let equal = cull::compare(
            &reference,
            &core.draws.batches.rows,
            &visible,
            &indirect,
            slot_capacity,
            batch_capacity,
        );
        // What each view draws, from the GPU's own counts and lists.
        let batches = core.draws.batch_list();
        let seen = (0..views.len())
            .map(|v| {
                let mut seen = Seen::default();
                if views[v].flags & view::OFF != 0 {
                    return seen;
                }
                for (b, batch) in batches.iter().enumerate() {
                    let Some(batch) = batch else { continue };
                    let count = indirect[(v * batch_capacity as usize + b) * 5 + 1];
                    if count == 0 {
                        continue;
                    }
                    seen.live += 1;
                    if batch.mesh != NONE {
                        let mesh = core.meshes.row(batch.mesh);
                        seen.instances += count;
                        seen.triangles += u64::from(count) * u64::from(mesh.index_count / 3);
                        seen.vertex_runs += u64::from(count) * u64::from(mesh.vertex_count);
                        continue;
                    }
                    seen.pairs += count;
                    seen.vertex_runs += u64::from(count) * u64::from(core.meshes.cluster_tris) * 3;
                    let first =
                        v * slot_capacity as usize + core.draws.batches.rows[b].first_slot as usize;
                    for entry in &visible[first..first + count as usize] {
                        let slot = &core.draws.slots.rows[*entry as usize];
                        let mesh = core.meshes.row(slot.mesh);
                        let before = (slot.cluster - mesh.first_cluster) * core.meshes.cluster_tris;
                        seen.triangles += u64::from(
                            (mesh.index_count / 3 - before).min(core.meshes.cluster_tris),
                        );
                    }
                }
                seen
            })
            .collect();
        Some(Checked {
            equal,
            unsure: reference.unsure.iter().map(|u| u.len() as u32).sum(),
            views: seen,
        })
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::device::Hooks;
    use crate::frame::{Diag, Renderer};
    use client_base::quality::{GraphicsPreset, RenderQuality, quality};

    const HOOKS: Hooks = Hooks {
        lost: |why| panic!("{why}"),
        error: |error| panic!("{error}"),
        now: || 0.0,
    };

    /// A renderer on the machine's GPU with no canvas, or None where there is no adapter (a CI box).
    pub(crate) fn renderer(width: u32, height: u32) -> Option<Renderer> {
        let gpu = match pollster::block_on(Gpu::new(None, width, height, HOOKS)) {
            Ok(gpu) => gpu,
            Err(why) => {
                eprintln!("skipped: {why}");
                return None;
            }
        };
        let quality = RenderQuality {
            settings: quality(GraphicsPreset::Medium),
            preset: GraphicsPreset::Medium,
        };
        Some(Renderer::new(gpu, quality, 1080.0, 0.0, Diag::default()))
    }

    /// A small random number source (the same scene every run).
    pub(crate) struct Rng(pub u64);

    impl Rng {
        pub fn next(&mut self) -> f32 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 40) as f32) / (1u64 << 24) as f32
        }
    }

    /// The colours of the scene's two sheets of tiles (nothing else has them): front down and drawn both ways; front up.
    const SHEET_DOWN: [u8; 4] = [255, 255, 0, 255];
    const SHEET_UP: [u8; 4] = [255, 0, 0, 255];

    /// A lumpy ball of `rings` × `rings` × 2 triangles round the origin, `size` across.
    pub(crate) fn ball(rings: u32, size: f32, colour: [u8; 4]) -> (Vec<Vertex>, Vec<u32>) {
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for r in 0..=rings {
            for s in 0..=rings {
                let (lat, lon) = (
                    r as f32 / rings as f32 * std::f32::consts::PI,
                    s as f32 / rings as f32 * std::f32::consts::TAU,
                );
                let n = [lat.sin() * lon.cos(), lat.cos(), lat.sin() * lon.sin()];
                vertices.push(Vertex {
                    position: n.map(|c| c * size * 0.5),
                    normal: n.map(|c| (c * 32767.0) as i16),
                    slot: 0,
                    colour,
                    uv: [0.0; 2],
                });
            }
        }
        for r in 0..rings {
            for s in 0..rings {
                let a = r * (rings + 1) + s;
                let b = a + rings + 1;
                indices.extend([a, b, a + 1, a + 1, b, b + 1]);
            }
        }
        (vertices, indices)
    }

    /// A scene of balls: a few meshes, templates of two meshes placed by the same matrices, some copies hidden,
    /// some only casting, some posed.
    pub(crate) fn scene(copies: u32) -> MeshSet {
        let mut rng = Rng(7);
        let mut set = MeshSet {
            cameras: vec![Camera {
                eye: [0.0, 25.0, -60.0],
                forward: [0.0, -0.4, 0.9],
                up: [0.0, 0.9, 0.4],
                fov_y: 0.7,
                near: 0.5,
                far: 600.0,
            }],
            sun: [0.3, 0.8, -0.5],
            ..MeshSet::default()
        };
        for k in 0..6u32 {
            set.meshes.push(ball(
                4 + k * 3,
                1.0 + k as f32 * 0.5,
                [200, 40 * k as u8, 255 - 40 * k as u8, 255],
            ));
        }
        // Tiles over the scene with their fronts down, drawn both ways: seen from above only by their backs
        // (small tiles: a cluster the size of the scene is never left out for facing away). And beside them
        // tiles with their fronts up, drawn one way.
        let tile = |normal: i16, colour, indices: [u32; 6]| {
            let at = |x: f32, z: f32| Vertex {
                position: [x, 9.0, z],
                normal: [0, normal, 0],
                slot: 0,
                colour,
                uv: [0.0; 2],
            };
            (
                vec![at(0.0, 0.0), at(4.0, 0.0), at(0.0, 4.0), at(4.0, 4.0)],
                indices.to_vec(),
            )
        };
        set.meshes
            .push(tile(-32767, SHEET_DOWN, [0, 2, 1, 1, 2, 3]));
        set.meshes.push(tile(32767, SHEET_UP, [0, 1, 2, 1, 3, 2]));
        for (mesh, flags, kind, z) in [(6, SET_BOTH, 1, 10.0), (7, 0, 0, 80.0)] {
            set.draws.push(SetDraw {
                mesh,
                flags,
                group: 90 + mesh,
                material: 20 + mesh,
                kind,
                instances: (0..200)
                    .map(|k| {
                        let (x, z) = ((k % 20) as f32 * 4.0 - 40.0, z + (k / 20) as f32 * 4.0);
                        [[1.0, 0.0, 0.0, x], [0.0, 1.0, 0.0, 0.0], [0.0, 0.0, 1.0, z]]
                    })
                    .collect(),
            });
        }
        for group in 0..12u32 {
            let instances: Vec<[[f32; 4]; 3]> = (0..copies)
                .map(|_| {
                    let (x, z) = (rng.next() * 300.0 - 150.0, rng.next() * 300.0 - 150.0);
                    let (sin, cos) = (rng.next() * 6.3).sin_cos();
                    let s = 0.6 + rng.next() * 2.0;
                    [
                        [cos * s, 0.0, sin * s, x],
                        [0.0, s, 0.0, rng.next() * 6.0],
                        [-sin * s, 0.0, cos * s, z],
                    ]
                })
                .collect();
            let flags = match group {
                3 => SET_CASTS | SET_ONLY_CASTS,
                5 => SET_HIDDEN,
                7 => SET_CASTS | SET_POSED,
                9 => SET_BOTH,
                _ => SET_CASTS,
            };
            // A template of two meshes (one of two pipelines), or of one.
            for part in 0..if group % 3 == 0 { 2 } else { 1 } {
                set.draws.push(SetDraw {
                    mesh: (group + part * 2) % 6,
                    flags,
                    group,
                    material: group + part,
                    kind: if flags & SET_BOTH != 0 { 1 } else { 0 },
                    instances: instances.clone(),
                });
            }
        }
        set
    }

    /// Frames drawn until the check's answer is back.
    pub(crate) fn run(renderer: &mut Renderer, measure: &mut Measure, frames: u32) -> Checked {
        for f in 0..frames {
            renderer.gate.scene_changed();
            renderer.frame(f64::from(f) * 16.0, 0.0, |frame| measure.draw(frame));
        }
        measure.check(&renderer.gpu);
        loop {
            let _ = renderer
                .gpu
                .device
                .poll(wgpu::PollType::wait_indefinitely());
            if let Some(checked) = measure.checked() {
                return checked;
            }
        }
    }

    /// The stand-in canvas' pixels.
    pub(crate) fn picture(renderer: &Renderer) -> Vec<u8> {
        let gpu = &renderer.gpu;
        let texture = gpu.stand_in().expect("no canvas");
        let (width, height) = gpu.size();
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: u64::from(width * height * 4),
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width * 4),
                    rows_per_image: None,
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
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

    /// The share of pixels that differ by more than a step of rounding.
    fn differing(a: &[u8], b: &[u8]) -> f64 {
        let n = a
            .as_chunks::<4>()
            .0
            .iter()
            .zip(b.as_chunks::<4>().0)
            .filter(|(a, b)| a.iter().zip(*b).any(|(a, b)| a.abs_diff(*b) > 2))
            .count();
        n as f64 / (a.len() / 4) as f64
    }

    #[test]
    fn the_mesh_set_file_reads_back() {
        let set = scene(3);
        // The file as the capture writes it.
        let mut head = vec![
            0x534d_4c4cu32,
            1,
            set.meshes.len() as u32,
            set.draws.len() as u32,
        ];
        head.push(set.draws.iter().map(|d| d.instances.len() as u32).sum());
        head.push(set.meshes.iter().map(|m| m.0.len() as u32).sum());
        head.push(set.meshes.iter().map(|m| m.1.len() as u32).sum());
        head.push(1);
        let mut bytes: Vec<u8> = bytemuck::cast_slice(&head).to_vec();
        let c = &set.cameras[0];
        let camera = [
            c.eye[0],
            c.eye[1],
            c.eye[2],
            c.forward[0],
            c.forward[1],
            c.forward[2],
            c.up[0],
            c.up[1],
            c.up[2],
            c.fov_y,
            1.5,
            c.near,
            c.far,
            0.0,
            0.0,
            0.0,
        ];
        bytes.extend(bytemuck::cast_slice(&camera));
        bytes.extend(bytemuck::cast_slice(&[
            set.sun[0], set.sun[1], set.sun[2], 0.0,
        ]));
        let (mut v, mut i) = (0u32, 0u32);
        for (vertices, indices) in &set.meshes {
            let row = [v, vertices.len() as u32, i, indices.len() as u32];
            bytes.extend(bytemuck::cast_slice(&row));
            v += row[1];
            i += row[3];
        }
        let mut first = 0u32;
        for d in &set.draws {
            let n = d.instances.len() as u32;
            let row = [d.mesh, first, n, d.flags, d.group, d.material, d.kind, 0];
            bytes.extend(bytemuck::cast_slice(&row));
            first += n;
        }
        for (vertices, _) in &set.meshes {
            bytes.extend(bytemuck::cast_slice::<Vertex, u8>(vertices));
        }
        for (_, indices) in &set.meshes {
            bytes.extend(bytemuck::cast_slice::<u32, u8>(indices));
        }
        for d in &set.draws {
            bytes.extend(bytemuck::cast_slice::<[[f32; 4]; 3], u8>(&d.instances));
        }
        let back = MeshSet::parse(&bytes).expect("parses");
        assert_eq!(back.meshes, set.meshes);
        assert_eq!(back.draws.len(), set.draws.len());
        assert_eq!(back.draws[4].instances, set.draws[4].instances);
        assert_eq!((back.sun, back.cameras[0].eye), (set.sun, c.eye));
        assert!(MeshSet::parse(&bytes[..bytes.len() - 8]).is_err());
        assert!(MeshSet::parse(&bytes[4..]).is_err());
    }

    #[test]
    fn counts_and_order_equal_the_cpu_cull_in_every_view_and_mode() {
        let Some(mut renderer) = renderer(640, 360) else {
            return;
        };
        let set = scene(400);
        for mode in [
            Mode {
                merged: false,
                ..Mode::default()
            },
            Mode::default(),
            Mode {
                cluster_tris: 64,
                pulled: 0b11_1111_1110,
                ..Mode::default()
            },
            Mode {
                cluster_tris: 128,
                pulled: 0b11_1111_1111,
                region: 40.0,
                first_instance: Some(false),
                ..Mode::default()
            },
            // Only the main view and the sun's still map this frame: the others are not culled.
            Mode {
                cluster_tris: 128,
                pulled: 0b10,
                drawn: 0b11,
                ..Mode::default()
            },
        ] {
            let mut measure = Measure::new(&renderer.gpu, &set, mode);
            let checked = run(&mut renderer, &mut measure, 3);
            assert_eq!(checked.equal, Ok(0), "{mode:?}");
            let main = checked.views[0];
            assert!(main.triangles > 10_000, "{mode:?}: {main:?}");
            if mode.drawn & 0b100 == 0 {
                assert!(checked.views[1].triangles > 0);
                assert!(checked.views[2..].iter().all(|v| v.triangles == 0));
                continue;
            }
            // The hidden group is never drawn; the movers' view has only the posed group; the still one not.
            assert!(
                checked.views[2].triangles > 0
                    && checked.views[1].triangles > checked.views[2].triangles
            );
            if mode.pulled & 1 != 0 {
                assert!(
                    main.pairs > 0 && main.instances == 0,
                    "everything is pulled"
                );
                // One draw a pipeline in the view.
                assert_eq!(measure.issued[0].draws, 2);
            } else {
                assert!(main.pairs == 0 && main.instances > 0);
            }
        }
    }

    #[test]
    fn both_paths_and_the_fallback_draw_the_same_picture() {
        let Some(mut renderer) = renderer(640, 360) else {
            return;
        };
        let set = scene(300);
        let still = Mode {
            round_s: 0.0,
            drawn: 1,
            ..Mode::default()
        };
        let mut pictures = Vec::new();
        for mode in [
            Mode {
                merged: false,
                ..still
            },
            still,
            Mode {
                cluster_tris: 64,
                pulled: 1,
                ..still
            },
            Mode {
                cluster_tris: 128,
                pulled: 1,
                first_instance: Some(false),
                ..still
            },
            Mode {
                first_instance: Some(false),
                ..still
            },
        ] {
            let mut measure = Measure::new(&renderer.gpu, &set, mode);
            run(&mut renderer, &mut measure, 2);
            pictures.push(picture(&renderer));
        }
        // Something is drawn: not all sky. And both sheets are seen from above: the one drawn both ways by its
        // back, the other by its front (the meshes' winding and the pipelines' front face agree).
        let sky = pictures[0][..4].to_vec();
        let drawn = pictures[0].chunks(4).filter(|p| *p != sky).count();
        assert!(drawn > 640 * 360 / 20, "{drawn} pixels drawn");
        for (k, picture) in pictures.iter().enumerate() {
            let count = |yellow: bool| {
                picture
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| {
                        p[0] > 90 && p[2] < 12 && (p[1] > 90) == yellow && (yellow || p[1] < 12)
                    })
                    .count()
            };
            assert!(
                count(true) > 2000 && count(false) > 2000,
                "mode {k}: {} {}",
                count(true),
                count(false)
            );
        }
        for (k, p) in pictures.iter().enumerate().skip(1) {
            // (Merged meshes shade a part by its own slot: the unmerged picture's shades differ a little.)
            let limit = if k == 1 { 1.0 } else { 0.005 };
            let base = if k == 1 { &pictures[0] } else { &pictures[1] };
            eprintln!("mode {k}: {} of the pixels differ", differing(base, p));
            assert!(
                differing(base, p) <= limit,
                "mode {k}: {}",
                differing(base, p)
            );
        }
    }

    #[test]
    fn a_change_rewrites_its_region_and_records_only_its_bundles() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let set = scene(200);
        let mode = Mode {
            round_s: 0.0,
            ..Mode::default()
        };
        let mut measure = Measure::new(&renderer.gpu, &set, mode);
        assert_eq!(run(&mut renderer, &mut measure, 2).equal, Ok(0));
        let recorded = measure.core.draws.rerecorded;
        assert!(recorded > 0);
        // Still frames record nothing and upload only the views' rows and blocks.
        renderer.gate.scene_changed();
        renderer.frame(100.0, 0.0, |frame| measure.draw(frame));
        assert_eq!(measure.core.draws.rerecorded, recorded);
        assert_eq!(renderer.stats.last.bundles, 0);
        assert_eq!(renderer.stats.last.writes, 2);
        // Moving and hiding instances: a few merged uploads, no bundle recorded, the lists still right.
        for id in (0..2000).step_by(7) {
            let mut rows = measure.core.instances.get(id).rows;
            rows[0][3] += 3.0;
            measure.core.instances.set_transform(id, rows);
            measure.core.instances.set_hidden(id + 1, true);
        }
        renderer.gate.scene_changed();
        renderer.frame(116.0, 0.0, |frame| measure.draw(frame));
        let writes = renderer.stats.last.writes - 2;
        assert!((1..=8).contains(&writes), "{writes} instance uploads");
        assert_eq!(measure.core.draws.rerecorded, recorded);
        assert_eq!(run(&mut renderer, &mut measure, 1).equal, Ok(0));
        // A new region with one instance: its bundles only are recorded, and only its rows are uploaded.
        let row = *measure.core.instances.get(0);
        let id = measure.core.instances.add(row);
        let region = measure.core.draws.add_region([0.0, 0.0, 0.0, 1e6]);
        measure.core.draws.place(region, 0, id);
        renderer.gate.scene_changed();
        renderer.frame(132.0, 0.0, |frame| measure.draw(frame));
        let again = measure.core.draws.rerecorded - recorded;
        assert!(
            (1..=VIEWS.len() as u64).contains(&again),
            "{again} bundles recorded again"
        );
        assert_eq!(run(&mut renderer, &mut measure, 1).equal, Ok(0));
        // And taken away again.
        measure.core.draws.unplace(region, id);
        measure.core.instances.remove(id);
        assert_eq!(run(&mut renderer, &mut measure, 1).equal, Ok(0));
    }

    /// The real mesh set, where the capture is on disk (`LL_MESHSET`, or bench-results/rs-gpu/village.meshset).
    #[test]
    fn the_village_mesh_set_culls_like_the_cpu() {
        let path = std::env::var("LL_MESHSET").unwrap_or_else(|_| {
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/../../../bench-results/rs-gpu/village.meshset"
            )
            .into()
        });
        let Ok(bytes) = std::fs::read(&path) else {
            eprintln!("skipped: no mesh set at {path} (tools/bench/rs-gpu-capture.mjs makes it)");
            return;
        };
        let Some(mut renderer) = renderer(1920, 1080) else {
            return;
        };
        let set = MeshSet::parse(&bytes).expect("a mesh set");
        for mode in [
            Mode {
                camera: 1,
                ..Mode::default()
            },
            Mode {
                camera: 1,
                cluster_tris: 128,
                pulled: 0b11_1111_1110,
                ..Mode::default()
            },
        ] {
            let mut measure = Measure::new(&renderer.gpu, &set, mode);
            let checked = run(&mut renderer, &mut measure, 3);
            eprintln!(
                "{mode:?}\n {:?}\n unsure {} equal {:?}",
                measure.built, checked.unsure, checked.equal
            );
            for (v, seen) in checked.views.iter().enumerate() {
                eprintln!("  {:10} {:?} {seen:?}", VIEWS[v], measure.issued[v]);
            }
            assert!(checked.equal.is_ok(), "{:?}", checked.equal);
            assert!(checked.views[0].triangles > 100_000);
        }
    }
}
