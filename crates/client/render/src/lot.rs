//! The first lot (RUST-PLAN.md R-05): the simulation's lot meshes (floors, full and low walls), the placed things
//! from their templates (a model file baked once into meshes, a mesh a pipeline kind; the copies are instances),
//! and one sun map, drawn through the GPU-driven core (`gpu`) with the lit core (`wgsl/surface.wgsl`, H-01).
//!
//! `Scene` is the CPU side: materials (deduplicated into slots), templates and their placements; `Lot` is the GPU
//! side made from it: the core's meshes, instances and one region, the material table, the two map arrays, the
//! frame and post blocks, the sun map and the scene targets. A frame: the frame block, the core's compute pass (the
//! cull of the two views), the sun map, the main pass (opaque, then glass) into the multisampled scene, `present`
//! to the canvas.
//!
//! M0's choices (render-plan/notes/R-05.md): the walls are drawn cut away as the low walls, and the full walls cast
//! the sun's shadow only; every mesh is an indexed batch (no surface row pulls clusters yet); the maps are one
//! albedo and one normal array at 512² (the scene layout binds one of each); the ground is a flat stand-in.

use crate::assets::ktx2::Ktx2;
use crate::assets::model::{self, LoadedFile};
use crate::device::{Gpu, wgpu};
use crate::frame::{Diag, Frame};
use crate::gpu::cull::{self, View};
use crate::gpu::draws::{Path, Recorder, Target};
use crate::gpu::instances::{InstanceRow, flags};
use crate::gpu::meshes::{CLUSTER_TRIS, Vertex};
use crate::gpu::{Config, Core};
use crate::pipelines::{self, DEPTH, Key, Layouts, Pass, Set};
use crate::units::{FrameBlock, Mat4, PostBlock};
use bytemuck::{Pod, Zeroable};
use client_base::assets_types::MaterialEntry;
use client_base::protocol_build::MeshArrays;
use client_base::render_types::Shading;
use client_scene::environment::{Lighting, lighting_at};
use client_scene::look::LOOK;
use client_scene::model_entry::{Align, MaterialOverride, ModelEntryX, entry_space, named_finish};
use client_scene::model_parts_a::{Floats, VData, copy_data, flip_faces, transform_data};
use client_scene::model_parts_b::{fit_into, hex_color, restyled_data};

/// The map arrays' side: every map of the lot at this size (a larger file from its level of this size).
pub const MAP_SIZE: u32 = 512;
/// The sky file's ambient harmonics (`web/public/assets/env/belfast_open_field.pcenv`, its header's `sh`), until
/// the sky file is read (T-04): the numbers H-01's check uses.
pub const SKY_SH: [f32; 27] = [
    0.6522983, 0.665332, 0.6840596, -0.0002548, 0.00024, -0.0068002, 0.5658726, 0.6226212,
    0.7432369, -0.1016735, -0.106604, -0.1130406, 0.041776, 0.0410124, 0.0479926, -0.0790208,
    -0.0749312, -0.072072, 0.0290796, 0.0206775, 0.0115093, -0.0270805, -0.0291206, -0.0356223,
    -0.0578652, -0.0628866, -0.0764008,
];

/// How a part is drawn: the pipeline it takes (its key in the core's batches).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Opaque = 0,
    Cutout = 1,
    /// A contact shadow (`wgsl/overlay.wgsl`): blended before the glass, casts nothing.
    Contact = 2,
    Glass = 3,
}

/// The rows the kinds are drawn with (`wgsl/surface.wgsl`, `wgsl/overlay.wgsl`).
const ROWS: [&str; 4] = ["object", "object_cutout", "contact_shadow", "glass"];
/// The views: the main view and the sun map.
const MAIN: usize = 0;
const SUN: usize = 1;

/// A material slot: its maps (by name: what `Lot::new` is given the files of) and scalars.
#[derive(Clone, Debug, PartialEq)]
pub struct Surface {
    pub albedo: Option<String>,
    pub normal: Option<String>,
    /// Repeats a unit of UV (the manifest's `uvScale`).
    pub uv_scale: f32,
    pub roughness: f32,
    pub metal: f32,
    pub normal_strength: f32,
}

impl Surface {
    /// A plain finish: no maps.
    pub fn plain(roughness: f64, metal: f64) -> Surface {
        Surface {
            albedo: None,
            normal: None,
            uv_scale: 1.0,
            roughness: roughness as f32,
            metal: metal as f32,
            normal_strength: 0.0,
        }
    }

    /// A manifest material (`materials.ts` `create`): its albedo and normal map, tiling, roughness and metalness.
    /// Its packed ARM map is not bound (the scene layout has no array for it): roughness is the entry's or 0.8,
    /// metalness the entry's or 0. Map names are the entry's texture URLs as given (make them absolute first).
    pub fn of(entry: &MaterialEntry) -> Surface {
        let textures = client_base::assets_registry::material_textures(entry);
        Surface {
            albedo: textures.as_ref().map(|t| t.texture.clone()),
            normal: textures.and_then(|t| t.normal).filter(|n| !n.is_empty()),
            uv_scale: entry.uv_scale.unwrap_or(1.0) as f32,
            roughness: entry.roughness.unwrap_or(0.8) as f32,
            metal: entry.metallic.unwrap_or(0.0) as f32,
            normal_strength: entry.normal_strength.unwrap_or(1.0) as f32,
        }
    }
}

/// One mesh of a template, drawn by one kind.
pub struct Part {
    pub kind: Kind,
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// What the lot is made of, before the GPU: material slots, templates, placements.
#[derive(Default)]
pub struct Scene {
    pub surfaces: Vec<Surface>,
    pub templates: Vec<Vec<Part>>,
    /// (template, transform rows, instance flags).
    pub placed: Vec<(usize, [[f32; 4]; 3], u32)>,
}

/// A triangle list wound so each front's edges cross against its normal (fronts counter-clockwise on screen in the
/// game's left-handed space, as the pipelines take them), whatever the source's winding.
pub(crate) fn wound(vertices: &[Vertex], indices: &mut [u32]) {
    for t in indices.as_chunks_mut::<3>().0 {
        let p = |i: u32| vertices[i as usize].position;
        let (a, b, c) = (p(t[0]), p(t[1]), p(t[2]));
        let edge = cross(
            [b[0] - a[0], b[1] - a[1], b[2] - a[2]],
            [c[0] - a[0], c[1] - a[1], c[2] - a[2]],
        );
        let n: [f32; 3] = std::array::from_fn(|k| {
            t.iter()
                .map(|&i| f32::from(vertices[i as usize].normal[k]))
                .sum()
        });
        if dot(edge, n) > 0.0 {
            t.swap(1, 2);
        }
    }
}

/// sRGB from linear 0..1 (glTF base colours and the files' baked shading are linear; vertex colours are sRGB).
fn srgb(linear: f64) -> f64 {
    linear.max(0.0).powf(1.0 / 2.2)
}

/// A model file's shown pieces as a build has them: each (its index in the file, its override, its data and its
/// grown-in full data) in the build's model space, and that space (the file's vertices times it: the entry's
/// `scale`, `rotationY` and `offset`, then `fit`).
pub struct Pieces {
    pub list: Vec<(usize, Option<MaterialOverride>, VData, Option<VData>)>,
    pub space: [f64; 16],
}

/// The shown pieces of `file` for `entry` (`buildFromFile`'s first steps): hidden ones left out, moved into the
/// entry's space, fitted.
pub fn pieces(
    entry: &ModelEntryX,
    file: &LoadedFile,
    finish: &dyn Fn(&str) -> Option<MaterialEntry>,
) -> Pieces {
    let overrides = entry.extras.materials.as_ref();
    let has = |key: &str| finish(key).is_some();
    let override_for = |name: &str| -> Option<MaterialOverride> {
        overrides
            .and_then(|o| o.get(name).cloned())
            .or_else(|| named_finish(name, Some(&has)))
            .or_else(|| overrides.and_then(|o| o.get("*").cloned()))
    };
    let mut space = [0.0; 16];
    entry_space(entry, &mut space);
    let moved = |data: &VData| {
        let mut data = copy_data(data);
        transform_data(&mut data, &space);
        data
    };
    let mut list: Vec<(usize, Option<MaterialOverride>, VData, Option<VData>)> = Vec::new();
    for (i, p) in file.pieces.iter().enumerate() {
        let ov = override_for(&p.material_name);
        if ov.as_ref().is_none_or(|o| o.hide != Some(true)) {
            list.push((i, ov, moved(&p.data), p.full.as_ref().map(moved)));
        }
    }
    if let (Some(fit), false) = (entry.extras.fit, list.is_empty()) {
        let mut datas: Vec<VData> = list.iter().map(|p| p.2.clone()).collect();
        let align = entry.extras.align.unwrap_or(Align::Centre);
        let fitted = fit_into(
            &mut datas,
            fit,
            align,
            entry.entry.offset.unwrap_or([0.0; 3]),
        );
        for (p, d) in list.iter_mut().zip(datas) {
            p.2 = d;
            if let Some(full) = &mut p.3 {
                transform_data(full, &fitted);
            }
        }
        let before = space;
        client_scene::math::multiply(&before, &fitted, &mut space);
    }
    Pieces { list, space }
}

impl Scene {
    /// The slot of `surface` (one slot for equal surfaces).
    pub fn surface(&mut self, surface: Surface) -> u16 {
        let at = self
            .surfaces
            .iter()
            .position(|s| *s == surface)
            .unwrap_or_else(|| {
                self.surfaces.push(surface);
                self.surfaces.len() - 1
            });
        at as u16
    }

    /// Every map the slots name, each once.
    pub fn maps(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for m in self
            .surfaces
            .iter()
            .flat_map(|s| [&s.albedo, &s.normal])
            .flatten()
        {
            if !out.contains(m) {
                out.push(m.clone());
            }
        }
        out
    }

    fn single(&mut self, kind: Kind, vertices: Vec<Vertex>, mut indices: Vec<u32>) -> usize {
        wound(&vertices, &mut indices);
        self.templates.push(vec![Part {
            kind,
            vertices,
            indices,
        }]);
        self.templates.len() - 1
    }

    /// A template of one of the simulation's lot meshes in slot `surface` tinted `colour` (sRGB); None if empty.
    pub fn sim_mesh(&mut self, mesh: &MeshArrays, surface: u16, colour: [u8; 4]) -> Option<usize> {
        if mesh.indices.is_empty() {
            return None;
        }
        let snorm = |x: f32| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
        let vertices = (0..mesh.positions.len() / 3)
            .map(|i| Vertex {
                position: [0, 1, 2].map(|k| mesh.positions[i * 3 + k]),
                normal: [0, 1, 2]
                    .map(|k| snorm(mesh.normals.get(i * 3 + k).copied().unwrap_or(0.0))),
                slot: surface,
                colour,
                uv: [0, 1].map(|k| mesh.uvs.get(i * 2 + k).copied().unwrap_or(0.0)),
            })
            .collect();
        Some(self.single(Kind::Opaque, vertices, mesh.indices.clone()))
    }

    /// A flat square `half` metres either side of (x, z) at height `y`, its UVs in metres.
    pub fn ground(
        &mut self,
        [x, y, z]: [f32; 3],
        half: f32,
        surface: u16,
        colour: [u8; 4],
    ) -> usize {
        let corner = |dx: f32, dz: f32| Vertex {
            position: [x + dx, y, z + dz],
            normal: [0, 32767, 0],
            slot: surface,
            colour,
            uv: [x + dx, z + dz],
        };
        let vertices = vec![
            corner(-half, -half),
            corner(half, -half),
            corner(half, half),
            corner(-half, half),
        ];
        self.single(Kind::Opaque, vertices, vec![0, 1, 2, 0, 2, 3])
    }

    /// A template of a model file's `pieces` as `buildFromFile` (`pc/models.ts`) builds it at rest (only those of
    /// moving part `part` with `Some`; -1: the still body): each piece in its override's finish (`finish(key)`, a
    /// manifest material) or in its file material (base colour, roughness, metalness; blended or cut out as the file
    /// says), merged into one mesh a kind. Not here yet (S-12): the entry's primitive `parts`, a player's resizing and
    /// colours, glows, mirrors, far versions.
    pub fn template_of(
        &mut self,
        file: &LoadedFile,
        pieces: &Pieces,
        part: Option<i32>,
        finish: &dyn Fn(&str) -> Option<MaterialEntry>,
    ) -> usize {
        let pieces = pieces
            .list
            .iter()
            .filter(|p| part.is_none_or(|k| file.pieces[p.0].part == k))
            .cloned();
        let mut by_kind: Vec<Part> = Vec::new();
        for (i, ov, data, full) in pieces {
            let source = &file.pieces[i];
            let material = source.material.and_then(|m| file.materials.get(m));
            let pbr = material.and_then(|m| m.pbr_metallic_roughness.as_ref());
            let factor = pbr.and_then(|p| p.base_color_factor).unwrap_or([1.0; 4]);
            let base = [0, 1, 2].map(|k| srgb(factor[k]));
            let finished = ov
                .as_ref()
                .and_then(|o| Some((o, finish(o.finish.as_deref()?)?)));
            let (surface, kind, data) = match finished {
                Some((ov, entry)) => {
                    let mut surface = Surface::of(&entry);
                    let textured = surface.albedo.is_some();
                    surface.roughness = ov.roughness.map_or(surface.roughness, |r| r as f32);
                    surface.metal = ov.metallic.map_or(surface.metal, |m| m as f32);
                    let alpha = entry.alpha.unwrap_or(1.0);
                    let data = restyled_data(&data, base, ov, alpha, full.as_ref(), textured);
                    let kind = if alpha < 1.0 {
                        Kind::Glass
                    } else {
                        Kind::Opaque
                    };
                    (surface, kind, data)
                }
                None => {
                    let ov = ov.unwrap_or_default();
                    // (glTF's defaults: fully rough and metal.)
                    let roughness = ov
                        .roughness
                        .or(pbr.and_then(|p| p.roughness_factor))
                        .unwrap_or(1.0);
                    let metal = ov
                        .metallic
                        .or(pbr.and_then(|p| p.metallic_factor))
                        .unwrap_or(1.0);
                    let tint = ov.color.as_deref().map_or([1.0; 3], hex_color);
                    let kind = match material.and_then(|m| m.alpha_mode.as_deref()) {
                        Some("BLEND") => Kind::Glass,
                        Some("MASK") => Kind::Cutout,
                        _ => Kind::Opaque,
                    };
                    // The file's vertex colour is its baked shading, linear: as sRGB, times the base colour.
                    let count = data.positions.len() / 3;
                    let shade = data.colors.as_ref().filter(|c| c.len() >= count * 4);
                    let colours = (0..count * 4)
                        .map(|j| {
                            let (k, baked) = (j % 4, shade.map_or(1.0, |c| c.get(j)));
                            (if k == 3 {
                                baked * factor[3]
                            } else {
                                srgb(baked) * base[k] * tint[k]
                            }) as f32
                        })
                        .collect();
                    let mut own = data;
                    own.colors = Some(Floats::F32(colours));
                    // (As the TS: the triangles turned back after `transformData` turned them with the bake.)
                    flip_faces(&mut own.indices);
                    (Surface::plain(roughness, metal), kind, own)
                }
            };
            let slot = self.surface(surface);
            let at = by_kind
                .iter()
                .position(|p| p.kind == kind)
                .unwrap_or_else(|| {
                    by_kind.push(Part {
                        kind,
                        vertices: Vec::new(),
                        indices: Vec::new(),
                    });
                    by_kind.len() - 1
                });
            let part = &mut by_kind[at];
            let first = part.vertices.len() as u32;
            part.vertices.extend(model::vertices(&data, slot));
            part.indices.extend(data.indices.iter().map(|i| first + i));
        }
        self.templates.push(by_kind);
        self.templates.len() - 1
    }

    /// A copy of `template` at `m` (column-major, `client_scene::math`'s layout).
    pub fn place(&mut self, template: usize, m: &[f64; 16], flags: u32) {
        self.placed
            .push((template, InstanceRow::rows_of(&m.map(|x| x as f32)), flags));
    }
}

/// A material's row (`Material` in `lib/bind.wgsl`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct MaterialRow {
    layers: [u32; 4],
    uv: [f32; 4],
    rough_metal: [f32; 4],
    emissive: [f32; 4],
}

/// A BC7 block of opaque white (mode 6, every endpoint 127 with its p-bit 1): layer 0 of each array.
const WHITE_BLOCK: [u8; 16] = [
    0xC0, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0x01, 0, 0, 0, 0, 0, 0, 0,
];

fn levels(size: u32) -> u32 {
    32 - size.leading_zeros()
}

/// Blocks a side of level `level` of a `MAP_SIZE`² map.
fn blocks(level: u32) -> u32 {
    (MAP_SIZE >> level).max(1).div_ceil(4)
}

fn put_level(gpu: &Gpu, texture: &wgpu::Texture, level: u32, layer: u32, data: &[u8]) {
    let b = blocks(level);
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: level,
            origin: wgpu::Origin3d {
                x: 0,
                y: 0,
                z: layer,
            },
            aspect: wgpu::TextureAspect::All,
        },
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(b * 16),
            rows_per_image: Some(b),
        },
        wgpu::Extent3d {
            width: b * 4,
            height: b * 4,
            depth_or_array_layers: 1,
        },
    );
}

/// A `MAP_SIZE`² BC7 array of `layers` layers and its view, layer 0 white.
fn map_array(gpu: &Gpu, layers: u32, label: &str) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: MAP_SIZE,
            height: MAP_SIZE,
            depth_or_array_layers: layers,
        },
        mip_level_count: levels(MAP_SIZE),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Bc7RgbaUnorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for level in 0..levels(MAP_SIZE) {
        let data: Vec<u8> = (0..blocks(level).pow(2))
            .flat_map(|_| WHITE_BLOCK)
            .collect();
        put_level(gpu, &texture, level, 0, &data);
    }
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    (texture, view)
}

/// A square BC7 file into `layer` from its level that is `MAP_SIZE`²; false where it has none.
fn put_map(gpu: &Gpu, texture: &wgpu::Texture, layer: u32, file: &Ktx2) -> bool {
    if file.format != wgpu::TextureFormat::Bc7RgbaUnorm
        || file.width != file.height
        || file.width < MAP_SIZE
        || !file.width.is_power_of_two()
    {
        return false;
    }
    let skip = (file.width / MAP_SIZE).ilog2() as usize;
    if file.levels.len() < skip + levels(MAP_SIZE) as usize {
        return false;
    }
    for level in 0..levels(MAP_SIZE) {
        put_level(
            gpu,
            texture,
            level,
            layer,
            &file.levels[skip + level as usize],
        );
    }
    true
}

/// a · b (column-major).
pub fn mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut m = [[0.0; 4]; 4];
    for (c, col) in m.iter_mut().enumerate() {
        for (r, x) in col.iter_mut().enumerate() {
            *x = (0..4).map(|k| a[k][r] * b[c][k]).sum();
        }
    }
    m
}

fn unit(a: [f32; 3]) -> [f32; 3] {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|x| x / l)
}

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// The game's left-handed view: x right, y up, z forward.
pub fn look_at(eye: [f32; 3], target: [f32; 3]) -> Mat4 {
    let f = unit([target[0] - eye[0], target[1] - eye[1], target[2] - eye[2]]);
    let up = if f[1].abs() > 0.999 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let r = unit(cross(up, f));
    let u = cross(f, r);
    [
        [r[0], u[0], f[0], 0.0],
        [r[1], u[1], f[1], 0.0],
        [r[2], u[2], f[2], 0.0],
        [-dot(r, eye), -dot(u, eye), -dot(f, eye), 1.0],
    ]
}

/// Reversed-Z: 1 at `near`, 0 at `far`.
pub fn perspective(fov: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
    let f = 1.0 / (fov * 0.5).tan();
    [
        [f / aspect, 0.0, 0.0, 0.0],
        [0.0, f, 0.0, 0.0],
        [0.0, 0.0, -near / (far - near), 1.0],
        [0.0, 0.0, near * far / (far - near), 0.0],
    ]
}

/// Reversed-Z parallel projection of a square `half` metres either side.
fn ortho(half: f32, near: f32, far: f32) -> Mat4 {
    [
        [1.0 / half, 0.0, 0.0, 0.0],
        [0.0, 1.0 / half, 0.0, 0.0],
        [0.0, 0.0, -1.0 / (far - near), 0.0],
        [0.0, 0.0, far / (far - near), 1.0],
    ]
}

fn flat(m: &Mat4) -> [f32; 16] {
    std::array::from_fn(|i| m[i / 4][i % 4])
}

/// The camera a frame is drawn from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub eye: [f32; 3],
    pub target: [f32; 3],
    /// Vertical field of view (radians), near and far (m).
    pub fov: f32,
    pub near: f32,
    pub far: f32,
}

/// What a frame is lit and shown with besides the camera.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// The game's minute of the day.
    pub minute: f64,
    pub shading: Shading,
    pub diag: Diag,
    /// The haze's density and where it begins (m from the eye): the camera's (`client_scene::camera::CameraFrame`,
    /// the town view thins it and moves it out). None: the look's, from the eye.
    pub fog: Option<[f32; 2]>,
}

/// The bind groups a view's bundles take.
struct Groups {
    frame: wgpu::BindGroup,
    maps: wgpu::BindGroup,
    /// The same with a stand-in sun map, for the pass that draws it.
    caster_maps: wgpu::BindGroup,
    /// Made again when the core's buffers are (`Core::generation`).
    data: Option<(u32, wgpu::BindGroup)>,
}

/// The scene's targets at the render size.
struct Targets {
    size: (u32, u32),
    /// Multisampled (or, with one sample, the resolved picture itself).
    colour: wgpu::TextureView,
    resolved: Option<wgpu::TextureView>,
    depth: wgpu::TextureView,
    post: wgpu::BindGroup,
}

/// What a bundle is recorded with.
struct Rec<'a> {
    pipes: &'a [[Option<wgpu::RenderPipeline>; 4]; 2],
    groups: &'a Groups,
    data: &'a wgpu::BindGroup,
    key: Key,
}

impl Recorder for Rec<'_> {
    fn target(&self, view: usize) -> Target {
        let main = view == MAIN;
        Target {
            colour: main.then_some(self.key.scene),
            depth: Some(DEPTH),
            samples: if main { self.key.samples } else { 1 },
        }
    }

    fn pipeline(
        &self,
        view: usize,
        phase: usize,
        pipeline: u32,
        path: Path,
    ) -> Option<&wgpu::RenderPipeline> {
        // Phase 0: opaque and cut-out; phase 1: contact shadows, then glass (the main view only).
        let blended = pipeline >= Kind::Contact as u32;
        if path != Path::Indexed || blended != (phase == 1) {
            return None;
        }
        self.pipes.get(view)?.get(pipeline as usize)?.as_ref()
    }

    fn bind<'a>(&'a self, view: usize, _path: Path, bundle: &mut wgpu::RenderBundleEncoder<'a>) {
        bundle.set_bind_group(0, &self.groups.frame, &[]);
        bundle.set_bind_group(1, self.data, &[]);
        let maps = if view == SUN {
            &self.groups.caster_maps
        } else {
            &self.groups.maps
        };
        bundle.set_bind_group(2, maps, &[]);
    }
}

/// The lot on the GPU.
pub struct Lot {
    core: Core,
    key: Key,
    pipes: [[Option<wgpu::RenderPipeline>; 4]; 2],
    present: wgpu::RenderPipeline,
    post_layout: wgpu::BindGroupLayout,
    data_layout: wgpu::BindGroupLayout,
    groups: Groups,
    /// The data group's buffers that are the lot's own: materials, rooms, lamps, arena.
    own: [wgpu::Buffer; 4],
    frame_buffer: wgpu::Buffer,
    post_buffer: wgpu::Buffer,
    sun_view: wgpu::TextureView,
    sun_texels: u32,
    clamp: wgpu::Sampler,
    targets: Option<Targets>,
    block: FrameBlock,
    post: PostBlock,
    /// The sphere the lot is in: what the sun map covers.
    centre: [f32; 3],
    reach: f32,
    /// What was last drawn: an equal frame needs no drawing.
    drawn: Option<(Camera, Light, (u32, u32))>,
    /// GPU bytes: geometry, maps, the rest.
    pub bytes: (u64, u64, u64),
    /// Draw commands of the last frame: main view, sun map.
    pub draws: (u32, u32),
    /// Maps that could not be used (no file given, not square, under `MAP_SIZE`): drawn without.
    pub missing: Vec<String>,
    /// Per template its meshes and kinds; the lot's region; per placement its instances (empty: removed).
    meshes: Vec<Vec<(u32, Kind)>>,
    region: u32,
    placed: Vec<Vec<u32>>,
}

/// The instances of a copy of a template (`meshes`) at `rows` in `region`. (Glass and contact shadows cast no sun
/// shadow.)
fn place(
    core: &mut Core,
    region: u32,
    meshes: &[(u32, Kind)],
    rows: [[f32; 4]; 3],
    f: u32,
) -> Vec<u32> {
    meshes
        .iter()
        .map(|&(mesh, kind)| {
            let f = if kind >= Kind::Contact {
                f & !flags::CASTS_SUN
            } else {
                f
            };
            let id = core.instances.add(InstanceRow::new(rows, mesh, f));
            core.draws.place(region, kind as u32, id);
            id
        })
        .collect()
}

impl Lot {
    /// The lot of `scene` on `gpu`, drawn with the session's `set` (best made: `Set::ready`), its maps from `maps` (a
    /// name `Scene::maps` gives and its file). `centre`, `reach`: the sphere the lot is in; `sun_texels`: the sun
    /// map's side.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        scene: &Scene,
        maps: &[(String, Ktx2)],
        centre: [f32; 3],
        reach: f32,
        sun_texels: u32,
    ) -> Result<Lot, String> {
        if !gpu
            .features
            .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE)
        {
            // shortcut: the core's fallback binds its own group 1, the scene layout's data group; the surfaces need
            // a first-row read to draw without `indirect-first-instance` (R-02's open point).
            return Err(
                "the lot is drawn with indirect-first-instance, which this GPU lacks".into(),
            );
        }
        if !gpu
            .features
            .contains(wgpu::Features::TEXTURE_COMPRESSION_BC)
        {
            return Err(
                "the lot's maps are BC7, and this GPU has no texture-compression-bc".into(),
            );
        }
        let key = set.key;
        let steps = cull::STEPS
            .map(|(name, ..)| set.compute(pipelines::find_compute(name).expect("the cull's rows")));
        let parts = || scene.templates.iter().flatten();
        let mut core = Core::with(
            gpu,
            &Config {
                views: 2,
                phases: 2,
                cluster_tris: CLUSTER_TRIS,
                vertices: parts()
                    .map(|p| p.vertices.len() as u32)
                    .sum::<u32>()
                    .max(1024),
                indices: parts()
                    .map(|p| p.indices.len() as u32)
                    .sum::<u32>()
                    .max(4096),
                instances: (scene.placed.len() as u32 * 2).max(64),
                first_instance: None,
            },
            cull::Cull::with(&gpu.device, 2, steps),
        );
        // A template's parts, each its mesh and kind (every one an indexed batch: no surface row pulls clusters).
        let mut meshes: Vec<Vec<(u32, Kind)>> = Vec::with_capacity(scene.templates.len());
        for parts in &scene.templates {
            let mut ids = Vec::with_capacity(parts.len());
            for part in parts.iter().filter(|p| !p.indices.is_empty()) {
                let id = core
                    .meshes
                    .add(gpu, None, &part.vertices, &part.indices, false, true)
                    .ok_or("the mesh buffers are full")?;
                ids.push((id, part.kind));
            }
            meshes.push(ids);
        }
        // The region's sphere holds every member (the ground reaches past the lot).
        let mut radius = reach;
        for (template, rows, _) in &scene.placed {
            let row = InstanceRow::new(*rows, 0, 0);
            for &(mesh, _) in &meshes[*template] {
                let s = core.meshes.row(mesh).sphere;
                let p = row.point([s[0], s[1], s[2]]);
                let d = (0..3)
                    .map(|k| (p[k] - centre[k]).powi(2))
                    .sum::<f32>()
                    .sqrt();
                radius = radius.max(d + s[3] * row.scale2().sqrt());
            }
        }
        let region = core
            .draws
            .add_region([centre[0], centre[1], centre[2], radius]);
        let placed = scene
            .placed
            .iter()
            .map(|(template, rows, f)| place(&mut core, region, &meshes[*template], *rows, *f))
            .collect();

        // The maps: one albedo and one normal array, layer 0 white; each slot's maps at their layers.
        let list = |pick: fn(&Surface) -> &Option<String>| {
            let mut names: Vec<&String> = Vec::new();
            for n in scene.surfaces.iter().filter_map(|s| pick(s).as_ref()) {
                if !names.contains(&n) {
                    names.push(n);
                }
            }
            names
        };
        let (albedo_names, normal_names) = (list(|s| &s.albedo), list(|s| &s.normal));
        let (albedo, albedo_view) = map_array(gpu, albedo_names.len() as u32 + 1, "lot albedo");
        let (normal, normal_view) = map_array(gpu, normal_names.len() as u32 + 1, "lot normal");
        let mut missing = Vec::new();
        let mut fill = |texture: &wgpu::Texture, names: &[&String]| -> Vec<u32> {
            let mut layers = Vec::with_capacity(names.len());
            for (at, name) in names.iter().enumerate() {
                let layer = at as u32 + 1;
                match maps.iter().find(|(n, _)| n == *name) {
                    Some((_, file)) if put_map(gpu, texture, layer, file) => layers.push(layer),
                    _ => {
                        missing.push((*name).clone());
                        layers.push(0);
                    }
                }
            }
            layers
        };
        let (albedo_layers, normal_layers) =
            (fill(&albedo, &albedo_names), fill(&normal, &normal_names));
        let layer = |names: &[&String], layers: &[u32], name: &Option<String>| {
            name.as_ref()
                .and_then(|n| names.iter().position(|m| *m == n))
                .map_or(0, |at| layers[at])
        };
        let rows: Vec<MaterialRow> = scene
            .surfaces
            .iter()
            .map(|s| {
                let a = layer(&albedo_names, &albedo_layers, &s.albedo);
                let n = layer(&normal_names, &normal_layers, &s.normal);
                MaterialRow {
                    layers: [a, n, 0, 0],
                    uv: [s.uv_scale, s.uv_scale, 0.0, 0.0],
                    rough_metal: [
                        s.roughness,
                        s.metal,
                        if n == 0 { 0.0 } else { s.normal_strength },
                        0.0,
                    ],
                    emissive: [0.0; 4],
                }
            })
            .collect();
        let per_layer: u64 = (0..levels(MAP_SIZE))
            .map(|l| u64::from(blocks(l)).pow(2) * 16)
            .sum();
        let maps_bytes = per_layer * (albedo_names.len() + normal_names.len() + 2) as u64;

        let storage = |label: &str, bytes: &[u8]| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (bytes.len() as u64).max(64).next_multiple_of(16),
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, bytes);
            buffer
        };
        // (One room without lamps, a lamp never read, an empty arena: no lamps or residents at M0.)
        let own = [
            storage("lot materials", bytemuck::cast_slice(&rows)),
            storage("lot rooms", &[0; 48]),
            storage("lot lamps", &[0; 48]),
            storage("lot arena", &[0; 16]),
        ];
        let uniform = |label: &str, size: usize| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let frame_buffer = uniform("frame block", size_of::<FrameBlock>());
        let post_buffer = uniform("post block", size_of::<PostBlock>());

        let texture = |format, side, label| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let sun_view = texture(DEPTH, sun_texels, "sun map").create_view(&Default::default());
        // What the sun pass binds in the sun map's place (it cannot be read while it is drawn).
        let no_sun = texture(DEPTH, 1, "no sun map").create_view(&Default::default());
        let lamp_maps = texture(DEPTH, 1, "lamp maps").create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let room_mask =
            texture(wgpu::TextureFormat::R16Uint, 1, "room mask").create_view(&Default::default());
        let contact = texture(wgpu::TextureFormat::R8Unorm, 1, "contact");
        gpu.queue.write_texture(
            contact.as_image_copy(),
            &[255],
            wgpu::TexelCopyBufferLayout::default(),
            wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
        );
        let contact = contact.create_view(&Default::default());
        let smp = crate::assets::textures::sampler(&gpu.device, 8);
        let clamp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        // The sun map's compare as `lit.wgsl` reads it: reversed-Z, lit where the surface is no farther.
        let cmp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::GreaterEqual),
            ..Default::default()
        });
        let maps_with = |sun: &wgpu::TextureView| {
            group(
                gpu,
                &layouts.scene[2],
                &[
                    wgpu::BindingResource::TextureView(&albedo_view),
                    wgpu::BindingResource::TextureView(&normal_view),
                    wgpu::BindingResource::Sampler(&smp),
                    wgpu::BindingResource::TextureView(sun),
                    wgpu::BindingResource::TextureView(&lamp_maps),
                    wgpu::BindingResource::Sampler(&cmp),
                    wgpu::BindingResource::TextureView(&room_mask),
                    wgpu::BindingResource::TextureView(&contact),
                ],
            )
        };
        let groups = Groups {
            frame: group(gpu, &layouts.scene[0], &[frame_buffer.as_entire_binding()]),
            maps: maps_with(&sun_view),
            caster_maps: maps_with(&no_sun),
            data: None,
        };
        let row = |name: &str, pass: Pass| pipelines::find(name, pass).map(|r| set.render(r));
        let pipes = [
            ROWS.map(|name| row(name, Pass::Main)),
            [row(ROWS[0], Pass::Sun), row(ROWS[1], Pass::Sun), None, None],
        ];
        let present = row("present", Pass::Post).ok_or("no present row")?;
        let (geometry, rest) = core.bytes();
        Ok(Lot {
            core,
            key,
            pipes,
            present,
            post_layout: layouts.post.clone(),
            data_layout: layouts.scene[1].clone(),
            groups,
            own,
            frame_buffer,
            post_buffer,
            sun_view,
            sun_texels,
            clamp,
            targets: None,
            block: FrameBlock::default(),
            post: PostBlock::new(&LOOK, 1, 1),
            centre,
            reach,
            drawn: None,
            bytes: (geometry, maps_bytes, rest),
            draws: (0, 0),
            missing,
            meshes,
            region,
            placed,
        })
    }

    /// Moves placement `placement` (of `Scene::placed`, or `add`) to `m` (column-major); the next frame draws it.
    pub fn set_placement(&mut self, placement: usize, m: &[f32; 16]) {
        let rows = InstanceRow::rows_of(m);
        for &id in &self.placed[placement] {
            self.core.instances.set_transform(id, rows);
        }
        self.drawn = None;
    }

    /// A new copy of `scene`'s template `template` at `m` with `flags`; its placement.
    pub fn add_placement(&mut self, template: usize, m: &[f32; 16], flags: u32) -> usize {
        let ids = place(
            &mut self.core,
            self.region,
            &self.meshes[template],
            InstanceRow::rows_of(m),
            flags,
        );
        self.placed.push(ids);
        self.drawn = None;
        self.placed.len() - 1
    }

    /// Placement `placement` goes (its number is not used again).
    pub fn remove_placement(&mut self, placement: usize) {
        for id in std::mem::take(&mut self.placed[placement]) {
            self.core.draws.unplace(self.region, id);
            self.core.instances.remove(id);
        }
        self.drawn = None;
    }

    /// Whether a frame from `camera` with `light` at `size` would draw what was drawn last (nothing to draw).
    pub fn same(&self, camera: &Camera, light: &Light, size: (u32, u32)) -> bool {
        self.drawn == Some((*camera, *light, size))
    }

    /// The scene targets at `size`, made when it changes.
    fn targets(&mut self, gpu: &Gpu, size: (u32, u32)) {
        if self.targets.as_ref().is_some_and(|t| t.size == size) {
            return;
        }
        let make = |format, samples| {
            gpu.device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("scene"),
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
        let picture = make(self.key.scene, 1);
        let post = group(
            gpu,
            &self.post_layout,
            &[
                wgpu::BindingResource::TextureView(&picture),
                wgpu::BindingResource::Sampler(&self.clamp),
                self.post_buffer.as_entire_binding(),
            ],
        );
        // (With one sample the scene is drawn straight into the picture `present` reads.)
        let (colour, resolved) = if self.key.samples > 1 {
            (make(self.key.scene, self.key.samples), Some(picture))
        } else {
            (picture, None)
        };
        self.targets = Some(Targets {
            size,
            colour,
            resolved,
            depth: make(DEPTH, self.key.samples),
            post,
        });
    }

    /// The frame: the lot from `camera` lit as `light` says, the scene at `size` (the render size), shown on the
    /// canvas. Passes `compute` (the cull), `sun` (the map), `main` (opaque, then glass) and `present`.
    pub fn draw(&mut self, frame: &mut Frame, camera: &Camera, light: &Light, size: (u32, u32)) {
        let gpu = frame.gpu;
        let canvas = frame.view;
        let mut lit = Lighting::default();
        lighting_at(light.minute, &LOOK, &mut lit);
        let b = &mut self.block;
        let aspect = size.0 as f32 / size.1.max(1) as f32;
        b.view_proj = mul(
            &perspective(camera.fov, aspect, camera.near, camera.far),
            &look_at(camera.eye, camera.target),
        );
        let [x, y, z] = camera.eye;
        b.eye = [x, y, z, (frame.shown_ms / 1000.0) as f32];
        b.set_light(&lit, &LOOK, None);
        if let Some([density, from]) = light.fog {
            b.fog[3] = density;
            b.haze[0] = from;
        }
        b.set_sky(&SKY_SH);
        b.set_size(size.0, size.1);
        b.set_shading(light.shading);
        b.set_diag(light.diag);
        // The sun map: a square over the lot's sphere, looking down the light.
        let sun = [b.sun_dir[0], b.sun_dir[1], b.sun_dir[2]];
        let c = self.centre;
        let depth = self.reach * 4.0;
        let from = [0, 1, 2].map(|k| c[k] + sun[k] * depth * 0.5);
        let sun_proj = mul(&ortho(self.reach, 0.0, depth), &look_at(from, c));
        b.set_sun_map(sun_proj, self.sun_texels, self.reach, 1.0);
        self.post.set_size(&LOOK, size.0, size.1);
        self.post.set_light(&lit, &LOOK, 1.0);
        self.post.set_diag(light.diag);
        frame.write(&self.frame_buffer, 0, bytemuck::bytes_of(&self.block));
        frame.write(&self.post_buffer, 0, bytemuck::bytes_of(&self.post));

        let views = [
            View::new(
                &flat(&self.block.view_proj),
                camera.eye,
                flags::SHOWN,
                flags::HIDDEN,
                0,
            ),
            View::new(
                &flat(&sun_proj),
                sun.map(|s| -s),
                flags::CASTS_SUN,
                flags::HIDDEN,
                cull::view::ORTHO,
            ),
        ];
        self.core.compute(frame, &views, |_| {});
        let generation = self.core.generation();
        if self.groups.data.as_ref().map(|d| d.0) != Some(generation) {
            let visible = self
                .core
                .cull
                .visible
                .as_ref()
                .expect("made by the cull's upload");
            let entries = [
                self.core.instances.table.buffer.as_entire_binding(),
                visible.as_entire_binding(),
                self.own[0].as_entire_binding(),
                self.own[1].as_entire_binding(),
                self.own[2].as_entire_binding(),
                self.own[3].as_entire_binding(),
            ];
            self.groups.data = Some((generation, group(gpu, &self.data_layout, &entries)));
        }
        self.targets(gpu, size);
        let Lot {
            core,
            pipes,
            groups,
            targets,
            present,
            key,
            sun_view,
            ..
        } = self;
        let targets = targets.as_ref().expect("made");
        let rec = Rec {
            pipes,
            groups,
            data: &groups.data.as_ref().expect("made").1,
            key: *key,
        };
        let mut rerecorded = 0;
        let sun_draws = {
            let mut pass = frame.pass(
                "sun",
                wgpu::RenderPassDescriptor {
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: sun_view,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            let issued = core.draw(&gpu.device, &mut pass, SUN, 0, &rec);
            rerecorded += issued.rerecorded;
            issued.draws
        };
        let clear = crate::units::clear_colour(&lit);
        let main_draws = {
            let mut pass = frame.pass(
                "main",
                wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &targets.colour,
                        depth_slice: None,
                        resolve_target: targets.resolved.as_ref(),
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: clear[0],
                                g: clear[1],
                                b: clear[2],
                                a: 1.0,
                            }),
                            store: if targets.resolved.is_some() {
                                wgpu::StoreOp::Discard
                            } else {
                                wgpu::StoreOp::Store
                            },
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &targets.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Discard,
                        }),
                        stencil_ops: None,
                    }),
                    ..Default::default()
                },
            );
            let mut draws = 0;
            for phase in 0..2 {
                let issued = core.draw(&gpu.device, &mut pass, MAIN, phase, &rec);
                rerecorded += issued.rerecorded;
                draws += issued.draws;
            }
            draws
        };
        {
            let mut pass = frame.pass(
                "present",
                wgpu::RenderPassDescriptor {
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: canvas,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                },
            );
            pass.set_pipeline(present);
            pass.set_bind_group(0, &targets.post, &[]);
            pass.draw(0..3, 0..1);
        }
        frame.drew(main_draws + sun_draws + 1);
        for _ in 0..rerecorded {
            frame.rerecorded();
        }
        self.draws = (main_draws, sun_draws);
        self.drawn = Some((*camera, *light, size));
    }
}

/// A bind group of `resources` in binding order.
fn group(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    resources: &[wgpu::BindingResource],
) -> wgpu::BindGroup {
    let entries: Vec<_> = resources
        .iter()
        .enumerate()
        .map(|(i, r)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: r.clone(),
        })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::measure::tests::{ball, renderer};
    use crate::pipelines::How;

    /// A ball on the ground, a wall that only casts and a low wall that is only shown, drawn twice through the
    /// renderer: both views draw, the sun map's casters are what cast, an equal frame is known as equal, and nothing
    /// is made in play or reported by the device (the test renderer panics on an error).
    #[test]
    fn a_lot_draws_its_views() {
        let Some(mut renderer) = renderer(320, 180) else {
            return;
        };
        let layouts = Layouts::new(&renderer.gpu.device);
        let key = Key::new(&renderer.gpu, &renderer.quality.settings);
        let (set, fill) = Set::start(&renderer.gpu, &layouts, key, How::default());
        pollster::block_on(fill);
        let mut scene = Scene::default();
        let plain = scene.surface(Surface::plain(0.8, 0.0));
        let lawn = scene.ground([0.0; 3], 20.0, plain, [90, 140, 60, 255]);
        let (v, i) = ball(12, 1.0, [255; 4]);
        scene.templates.push(vec![Part {
            kind: Kind::Opaque,
            vertices: v,
            indices: i,
        }]);
        let at = |x: f64, y: f64| {
            let mut m = [0.0; 16];
            (m[0], m[5], m[10], m[15], m[12], m[13]) = (1.0, 1.0, 1.0, 1.0, x, y);
            m
        };
        scene.place(lawn, &at(0.0, 0.0), flags::SHOWN);
        scene.place(1, &at(0.0, 0.5), flags::SHOWN | flags::CASTS_SUN);
        scene.place(1, &at(3.0, 0.5), flags::CASTS_SUN);
        scene.place(1, &at(-3.0, 0.5), flags::SHOWN);
        assert_eq!(scene.maps(), Vec::<String>::new());
        let gpu = &renderer.gpu;
        let mut lot =
            Lot::new(gpu, &layouts, &set, &scene, &[], [0.0; 3], 10.0, 1024).expect("made");
        let camera = Camera {
            eye: [-8.0, 6.0, -8.0],
            target: [0.0; 3],
            fov: 0.7,
            near: 0.3,
            far: 400.0,
        };
        let light = Light {
            minute: 10.0 * 60.0,
            shading: Shading::Soft,
            diag: Diag::default(),
            fog: None,
        };
        for now in [16.0, 33.0] {
            renderer.gate.scene_changed();
            renderer.frame(now, 0.0, |frame| {
                lot.draw(frame, &camera, &light, (320, 180))
            });
        }
        // Main view: the ground and two balls' batches; the sun map: the casting ones.
        assert_eq!(
            lot.draws,
            (2, 1),
            "one batch a (pipeline, mesh) in each view"
        );
        assert!(lot.same(&camera, &light, (320, 180)));
        assert_eq!(pipelines::made_in_play(), 0);
    }
}
