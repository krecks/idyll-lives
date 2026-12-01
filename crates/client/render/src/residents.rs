//! The residents on the GPU (RUST-PLAN.md 2.1 pass 2, 2.2 "Residents"; R-06; today's `pc/characters.ts`,
//! `characterMaterial.ts`, `poseTexture.ts`, `residentProps.ts`).
//!
//! Two halves:
//! - `View`, the renderer's side of `client_scene`'s residents (`ResidentView`): it lives inside their `Characters`
//!   and only records what they say (the part meshes with their vertices at rest, each part's resident rows, the pose
//!   rows that changed, the props' holders), touching no GPU.
//! - `Residents`, a lot's GPU side (`Lot::residents`): after each `Characters::update`, `sync` brings it up to the
//!   view. The lot's frame runs its skin pass before the cull and draws its instances with every other.
//!
//! The arena is one storage buffer (the scene layout's binding 5, `wgsl/skin.wgsl` has its layout): the pose rows
//! (130 `vec4f` each: only the bands of rows that changed are written), then every part mesh's fields and tone at
//! rest (two `vec4f` a vertex) and a slot of skinned vertices (one `vec4f` each: the position, the normal packed)
//! for each (resident, part mesh) drawn.
//! The skin pass is one dispatch over the jobs of the frame: a slot is skinned again only when its resident's row
//! changed. A part is one mesh of the core without vertices of its own (`Meshes::add_pulled`), drawn instanced for
//! everyone wearing it: an instance has the resident's row in `colour`, the slot's place in `extra`, and as its
//! transform the resident's bounds (a sphere round where its pelvis is posed), which every view's cull tests. Which
//! parts a resident wears near and far (the LOD, with its hysteresis) is `Characters`' choice on the CPU: the part
//! lists it gives. The shadow-only copies (the low-detail body and shells) cast into the sun's and the lamps' maps as
//! movers and are drawn by no camera.
//!
//! Also here: the contact shadows under the residents and the selection ring (meshes of the lot's contact and film
//! kinds), the quilts (a mesh a body, drawn by the `blanket` row), and what residents hold (`PropDraw::show`: one
//! copy of a lot's template for each holder).
//!
//! The skin pass was measured against skinning in the vertex stage of every pass at 60 and 300 residents
//! (`tests::measure`, render-plan/notes/R-06.md) and kept.

use crate::device::Gpu;
use crate::gpu::Core;
use crate::gpu::alloc::Alloc;
use crate::gpu::draws::Path;
use crate::gpu::instances::{InstanceRow, flags};
use crate::gpu::meshes::{NONE, Vertex};
use crate::lot::{Kind, Lot};
use crate::pipelines::{self, Pass, Set};
use crate::policy::mirrors;
use bytemuck::{Pod, Zeroable};
use client_scene::char_layout::{APPEARANCE_TEXELS, BONE_TEXELS, MORPH_TEXELS};
use client_scene::characters::blanket::QuiltGeometry;
use client_scene::characters::data::{BodyData, CharacterSet, MeshPart, MorphSet};
use client_scene::characters::parts::{CharacterSurface, surface_of};
use client_scene::characters::residents::Characters;
use client_scene::characters::rig::MAX_CHARACTERS;
use client_scene::characters::view::{ResidentProp, ResidentView, RowChange};
use std::future::Future;
use std::pin::Pin;

/// The residents' first pipeline key in the core's batches (the lot's kinds are below it): `KEY + i` is `ROWS[i]`.
pub const KEY: u32 = 32;
/// The rows of `wgsl/resident.wgsl` and `blanket.wgsl` the residents are drawn with.
pub const ROWS: [&str; 12] = [
    "resident_body",
    "resident_cloth",
    "resident_shell",
    "resident_hair",
    "resident_wisps",
    "resident_brow",
    "resident_lash",
    "resident_eye",
    "resident_mouth",
    "resident_depth",
    "resident_depth_cutout",
    "blanket",
];
const WISPS: u32 = 4;
const DEPTH: u32 = 9;
const DEPTH_CUT: u32 = 10;
const BLANKET: u32 = 11;

/// In a part instance's `colour` beside its row: the low-detail body (`lib/skinned.wgsl` `FAR_BIT`).
const FAR_BIT: u32 = 1 << 16;

/// A skin job's flags (`wgsl/skin.wgsl`): what a part's vertices go through.
pub mod job {
    pub const BODY: u32 = 1;
    pub const CLOTH: u32 = 2;
    pub const CUT: u32 = 4;
    pub const HAIR: u32 = 8;
    /// The low-detail body: painted whatever shell is worn near the camera.
    pub const FAR: u32 = 16;
    pub const MORPH: u32 = 32;
    /// A shadow-only copy: drawn in along its normals, no ease, no morphs.
    pub const CASTER: u32 = 64;
}

/// The row of `ROWS` and the job flags of `part` (`characterMaterial`'s defines).
fn kind_of(part: &str, shadow: bool, morph: bool) -> (u32, u32) {
    use CharacterSurface::*;
    let (row, mut f) = match surface_of(part) {
        Body => (0, job::BODY),
        Cloth => (1, job::CLOTH),
        Cut => (2, job::CLOTH | job::CUT),
        Hair => (3, job::HAIR),
        Wisp => (WISPS, job::HAIR),
        Brow => (5, 0),
        Lash => (6, 0),
        Eye => (7, 0),
        Mouth => (8, 0),
    };
    if shadow {
        let row = if f & job::CUT != 0 { DEPTH_CUT } else { DEPTH };
        return (row, f | job::CASTER);
    }
    if part == "lod.body" {
        f |= job::FAR;
    }
    if morph {
        f |= job::MORPH;
    }
    (row, f)
}

/// A part's vertex at rest as the skin pass reads it (48 bytes; `Source` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Source {
    pos: [f32; 3],
    joints: u32,
    normal: [f32; 3],
    weights: u32,
    morph: [f32; 4],
}

/// A skin job (`Job` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Job {
    first: u32,
    count: u32,
    src: u32,
    dst: u32,
    rest: u32,
    row: u32,
    flags: u32,
    pad: u32,
}

/// The skin pass's block (`Params` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
struct Params {
    jobs: u32,
    total: u32,
    span: u32,
    pose0: u32,
    width: u32,
    off: u32,
    units0: u32,
    morph_header: u32,
}

/// The arena's header: two `vec4f`.
const POSE0: u32 = 2;
/// Workgroups a row of the skin dispatch (64 vertices each).
const SPAN_GROUPS: u32 = 1024;

// ---------------------------------------------------------------------------------------------------------------
// The view: what the residents' code tells the renderer.

/// A part mesh as the residents gave it.
struct PartRec {
    name: String,
    enabled: bool,
    /// Its row of `ROWS` and its job flags.
    row: u32,
    flags: u32,
    /// At rest: what the skin pass reads, the fields and tone (8 floats a vertex), the triangles. Kept: a new lot's
    /// GPU side is filled from them.
    source: Vec<Source>,
    rest: Vec<f32>,
    indices: Vec<u32>,
    /// The resident rows it draws now.
    rows: Vec<u16>,
    changed: bool,
}

/// A quilt mesh as the residents gave it.
struct QuiltRec {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
    enabled: bool,
    count: usize,
    changed: bool,
}

/// A prop's draws: its holders' matrices, packed into its first copies.
#[derive(Default)]
pub struct PropDraw {
    /// The lot's template it is a copy of.
    pub template: usize,
    /// Drawn (someone holds it).
    pub enabled: bool,
    /// The copies drawn, their matrices (16 floats each) in `packed`.
    pub count: usize,
    pub packed: Vec<f32>,
    /// Times its copies were written.
    pub uploads: u32,
    changed: bool,
}

impl PropDraw {
    /// `ResidentProps.show`: draws the prop for those of the first `count` rows of `matrices` that hold it (a matrix
    /// set), packed into its first copies; nobody: not drawn, nothing written.
    pub fn show(&mut self, matrices: &[f32], count: usize) {
        let mut n = 0;
        for m in matrices.as_chunks::<16>().0.iter().take(count) {
            if m[15] != 0.0 {
                if self.packed.len() < (n + 1) * 16 {
                    self.packed.resize((n + 1) * 16, 0.0);
                }
                self.packed[n * 16..n * 16 + 16].copy_from_slice(m);
                n += 1;
            }
        }
        let used = n > 0;
        self.changed |= used || self.enabled;
        self.enabled = used;
        if !used {
            return;
        }
        self.count = n;
        self.uploads += 1;
    }
}

/// A prop as the view built it (`ResidentProp`): its matrices are the residents' to write.
pub struct Prop {
    /// Its draws in the view (`View::props`).
    pub id: usize,
    matrices: Vec<f32>,
    top: [f64; 3],
    failed: Vec<String>,
    pivot: Option<Vec<f32>>,
}

impl ResidentProp for Prop {
    fn matrices(&mut self) -> &mut [f32] {
        &mut self.matrices
    }
    fn top(&self) -> [f64; 3] {
        self.top
    }
    fn failed(&self) -> &[String] {
        &self.failed
    }
    fn pivot(&self) -> Option<&[f32]> {
        self.pivot.as_deref()
    }
}

/// A prop's model as the owner built it into the lot: the template its copies are placed from.
pub struct BuiltProp {
    pub template: usize,
    pub top: [f64; 3],
    pub failed: Vec<String>,
    pub pivot: Option<Vec<f32>>,
}

/// Builds prop `key` (`ResidentView::build_prop`'s keys); None: no such model or part.
pub type PropBuilder = Box<dyn FnMut(&str) -> Pin<Box<dyn Future<Output = Option<BuiltProp>>>>>;

/// Fetches model `key`'s file and gives the colour of its material `name` (`ResidentView::file_colour`).
pub type ColourFinder = Box<dyn FnMut(&str, &str) -> Pin<Box<dyn Future<Output = Option<String>>>>>;

/// A `.glb` file's material `name`'s base colour as sRGB `#RRGGBB` (PlayCanvas's `diffuse`: the glTF factor gamma'd,
/// `models.ts` `fileColour`); None without the material.
pub fn file_colour(bytes: &[u8], name: &str) -> Option<String> {
    let glb = crate::assets::glb::read(bytes).ok()?;
    let m = glb
        .gltf
        .materials
        .iter()
        .find(|m| m.name.as_deref() == Some(name))?;
    let c = m
        .pbr_metallic_roughness
        .as_ref()
        .and_then(|p| p.base_color_factor)
        .unwrap_or([1.0; 4]);
    let byte = |v: f64| (v.max(0.0).powf(1.0 / 2.2) * 255.0).round().min(255.0) as u8;
    Some(format!(
        "#{:02X}{:02X}{:02X}",
        byte(c[0]),
        byte(c[1]),
        byte(c[2])
    ))
}

/// The renderer's side of the residents (`ResidentView`): a record of what they said since the last `sync`.
#[derive(Default)]
pub struct View {
    parts: Vec<PartRec>,
    quilts: Vec<QuiltRec>,
    pub props: Vec<PropDraw>,
    /// Texels a pose row, and the set's bones (0: no set yet); its pelvis.
    width: usize,
    bones: usize,
    pelvis: usize,
    /// Bands of pose rows that changed (first, count), or all of them.
    bands: Vec<(u32, u32)>,
    all_rows: bool,
    /// The face morphs (four floats a texel), a part's header texels, and how often they were replaced.
    morphs: Vec<f32>,
    morph_header: u32,
    morph_version: u32,
    ring_moved: bool,
    /// The camera the residents are drawn by: its eye, the render height (px), its vertical field of view (rad). The
    /// owner sets it before each `Characters::update`.
    pub camera: Option<[f32; 5]>,
    /// The quilts' stretch range (local z of the toes and of the foot end).
    pub quilt_range: [f32; 2],
    /// Builds a prop's model into the lot (None: nothing is held).
    pub builder: Option<PropBuilder>,
    /// Reads a bed's bedding colour off its model file (None: the quilts keep `QUILT_COLOUR`).
    pub colours: Option<ColourFinder>,
}

impl View {
    /// A view whose beds' quilts take their bedding's colour off the files (`colours`).
    pub fn with_colours(colours: ColourFinder) -> View {
        View {
            colours: Some(colours),
            ..View::default()
        }
    }

    fn take_morphs(&mut self, m: &MorphSet) {
        self.morphs.clear();
        self.morphs.extend(m.data.iter().map(|&h| half(h)));
        self.morph_header = m.header_texels as u32;
        self.morph_version += 1;
    }

    /// The part meshes made so far: (name, shadow-only copy, the rows it draws now).
    pub fn parts(&self) -> impl Iterator<Item = (&str, bool, &[u16])> {
        self.parts
            .iter()
            .map(|p| (&p.name[..], p.flags & job::CASTER != 0, &p.rows[..]))
    }
}

/// A half float as a float (the morph texture's texels: the skin pass reads them as `vec4f`).
fn half(h: u16) -> f32 {
    let (sign, e, m) = (
        if h & 0x8000 != 0 { -1.0 } else { 1.0 },
        i32::from(h >> 10 & 31),
        f32::from(h & 1023),
    );
    sign * match e {
        0 => m * 2f32.powi(-24),
        31 => {
            if m == 0.0 {
                f32::INFINITY
            } else {
                f32::NAN
            }
        }
        _ => (1.0 + m / 1024.0) * 2f32.powi(e - 15),
    }
}

/// A part at rest in the skin pass's and the arena's formats.
fn rest_of(data: &MeshPart) -> (Vec<Source>, Vec<f32>) {
    let n = data.positions.len() / 3;
    let byte = |v: f32| v.clamp(0.0, 255.0) as u32;
    let unorm = |w: f32| (w.clamp(0.0, 1.0) * 255.0).round() as u32;
    let mut source = Vec::with_capacity(n);
    let mut rest = Vec::with_capacity(n * 8);
    for v in 0..n {
        let (j, w) = (
            &data.joints[v * 4..v * 4 + 4],
            &data.weights[v * 4..v * 4 + 4],
        );
        source.push(Source {
            pos: [
                data.positions[v * 3],
                data.positions[v * 3 + 1],
                data.positions[v * 3 + 2],
            ],
            joints: byte(j[0]) | byte(j[1]) << 8 | byte(j[2]) << 16 | byte(j[3]) << 24,
            normal: [
                data.normals[v * 3],
                data.normals[v * 3 + 1],
                data.normals[v * 3 + 2],
            ],
            weights: unorm(w[0]) | unorm(w[1]) << 8 | unorm(w[2]) << 16 | unorm(w[3]) << 24,
            morph: match &data.morph {
                Some(m) => [m[v * 4], m[v * 4 + 1], m[v * 4 + 2], m[v * 4 + 3]],
                None => [-1.0, 0.0, 0.0, 0.0],
            },
        });
        rest.extend_from_slice(&data.fields[v * 4..v * 4 + 4]);
        rest.extend_from_slice(&data.tone[v * 4..v * 4 + 4]);
    }
    (source, rest)
}

/// Static vertices with smooth normals (averaged over the faces round each vertex) from positions and triangles.
fn smooth(
    positions: &[f32],
    uvs: &[f32],
    indices: &[u32],
    slot: u16,
    colour: [u8; 4],
) -> Vec<Vertex> {
    let n = positions.len() / 3;
    let at = |i: u32| -> [f32; 3] { std::array::from_fn(|k| positions[i as usize * 3 + k]) };
    let mut normals = vec![[0f32; 3]; n];
    for t in indices.as_chunks::<3>().0 {
        let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
        let (u, v): ([f32; 3], [f32; 3]) = (
            std::array::from_fn(|k| b[k] - a[k]),
            std::array::from_fn(|k| c[k] - a[k]),
        );
        let face = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        for &i in t {
            for k in 0..3 {
                normals[i as usize][k] += face[k];
            }
        }
    }
    (0..n)
        .map(|i| {
            let m = normals[i];
            let len = (m[0] * m[0] + m[1] * m[1] + m[2] * m[2]).sqrt().max(1e-12);
            Vertex {
                position: at(i as u32),
                normal: m.map(|x| (x / len * 32767.0) as i16),
                slot,
                colour,
                uv: [
                    uvs.get(i * 2).copied().unwrap_or(0.0),
                    uvs.get(i * 2 + 1).copied().unwrap_or(0.0),
                ],
            }
        })
        .collect()
}

impl ResidentView for View {
    type Mesh = usize;
    type Quilt = usize;
    type Prop = Prop;

    fn init(&mut self, set: &CharacterSet, _data: &mut [f32], width: usize, _rows: usize) {
        self.width = width;
        self.bones = set.bones.len();
        self.pelvis = set.bone.get("pelvis").copied().unwrap_or(0);
        debug_assert_eq!(
            width,
            self.bones * BONE_TEXELS + APPEARANCE_TEXELS + MORPH_TEXELS
        );
        if let Some(m) = &set.morphs {
            self.take_morphs(m);
        }
        self.all_rows = true;
    }

    fn set_morphs(&mut self, morphs: &MorphSet) {
        self.take_morphs(morphs);
    }

    fn upload_poses(&mut self) {
        self.all_rows = true;
    }

    fn upload_pose_rows(&mut self, from: usize, count: usize) {
        // (A band outside the rows is a caller's mistake: nothing sent.)
        if count > 0 && from + count <= MAX_CHARACTERS {
            self.bands.push((from as u32, count as u32));
        }
    }

    fn create_part(&mut self, body: &BodyData, part: &str, shadow: bool) -> usize {
        let data = body.parts.get(part).expect("a part of the body");
        let (row, flags) = kind_of(part, shadow, data.morph.is_some());
        let (source, rest) = rest_of(data);
        self.parts.push(PartRec {
            name: format!("{}:{part}", body.name),
            // (Enabled, drawing nothing until its rows come.)
            enabled: true,
            row,
            flags,
            source,
            rest,
            indices: data.indices.iter().map(|&i| u32::from(i)).collect(),
            rows: Vec::new(),
            changed: true,
        });
        self.parts.len() - 1
    }

    fn part_enabled(&mut self, mesh: &mut usize, on: bool) {
        let p = &mut self.parts[*mesh];
        p.changed |= p.enabled != on;
        p.enabled = on;
    }

    fn set_part_rows(&mut self, mesh: &mut usize, rows: &[f32], _per_frame: bool) {
        self.part_rows(mesh, rows, rows.len() / 4, RowChange::New);
    }

    fn part_rows(&mut self, mesh: &mut usize, rows: &[f32], count: usize, _change: RowChange) {
        let p = &mut self.parts[*mesh];
        let mut same = p.rows.len() == count;
        for j in 0..count {
            let row = rows[j * 4] as u16;
            if j < p.rows.len() {
                same = same && p.rows[j] == row;
                p.rows[j] = row;
            } else {
                p.rows.push(row);
            }
        }
        p.rows.truncate(count);
        p.changed |= !same;
    }

    fn quilt_material(&mut self, toe_z: f64, foot_z: f64) {
        self.quilt_range = [toe_z as f32, foot_z as f32];
    }

    fn create_quilt(
        &mut self,
        _name: &str,
        geometry: &QuiltGeometry,
        _matrices: &[f32],
        _ext: &[f32],
        _tint: &[f32],
    ) -> usize {
        // (The cover's grey, `blanket::COVER`: each copy's bedding colour goes over it.)
        let grey = client_scene::characters::blanket::COVER as u8;
        self.quilts.push(QuiltRec {
            vertices: smooth(
                &geometry.positions,
                &geometry.uvs,
                &geometry.indices,
                0,
                [grey, grey, grey, 255],
            ),
            indices: geometry.indices.clone(),
            enabled: false,
            count: 0,
            changed: false,
        });
        self.quilts.len() - 1
    }

    fn quilt_rows(&mut self, quilt: &mut usize, count: usize, upload: bool) {
        let q = &mut self.quilts[*quilt];
        q.changed |= upload || q.count != count;
        q.count = count;
    }

    fn quilt_enabled(&mut self, quilt: &mut usize, on: bool) {
        let q = &mut self.quilts[*quilt];
        q.changed |= q.enabled != on;
        q.enabled = on;
    }

    fn create_ring(&mut self, _matrix: &[f32]) {}

    fn ring_moved(&mut self) {
        self.ring_moved = true;
    }

    async fn build_prop(&mut self, key: &str) -> Option<Prop> {
        let built = (self.builder.as_mut()?)(key).await?;
        self.props.push(PropDraw {
            template: built.template,
            ..PropDraw::default()
        });
        Some(Prop {
            id: self.props.len() - 1,
            matrices: vec![0.0; MAX_CHARACTERS * 16],
            top: built.top,
            failed: built.failed,
            pivot: built.pivot,
        })
    }

    fn show_prop(&mut self, prop: &mut Prop, count: usize) {
        self.props[prop.id].show(&prop.matrices, count);
    }

    fn on_model_file(&mut self, _listener: Box<dyn FnMut(&str)>) -> usize {
        // (The owner tells `Characters::model_file_arrived` itself.)
        0
    }

    fn stop_model_file(&mut self, _id: usize) {}

    async fn file_colour(&mut self, entry: Option<&str>, name: &str) -> Option<String> {
        (self.colours.as_mut()?)(entry?, name).await
    }

    fn camera(&mut self, out: &mut [f32]) -> bool {
        match self.camera {
            Some(c) => {
                out[..5].copy_from_slice(&c);
                true
            }
            None => false,
        }
    }
}

// ---------------------------------------------------------------------------------------------------------------
// The GPU side.

/// Instances of one mesh in the residents' region: the first `shown` are drawn, the others hidden.
#[derive(Default)]
struct Pool {
    ids: Vec<u32>,
    shown: usize,
}

impl Pool {
    /// The first `n` shown: more made when short (`pipeline`: the batch's key).
    fn show(&mut self, core: &mut Core, region: u32, pipeline: u32, mesh: u32, f: u32, n: usize) {
        while self.ids.len() < n {
            let mut row = InstanceRow::new(UNIT, mesh, f);
            row.flags |= flags::HIDDEN;
            let id = core.instances.add(row);
            core.draws.place(region, pipeline, id);
            self.ids.push(id);
        }
        let changed = n.min(self.shown)..n.max(self.shown);
        for (j, &id) in self
            .ids
            .iter()
            .enumerate()
            .take(changed.end)
            .skip(changed.start)
        {
            core.instances.set_hidden(id, j >= n);
        }
        // (A batch all of whose instances are hidden is left out of its bundles: recorded again when that changes.)
        if (n == 0) != (self.shown == 0) {
            core.draws.touch(region);
        }
        self.shown = n;
    }
}

const UNIT: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
];

/// A part mesh on the GPU.
struct PartGpu {
    mesh: u32,
    /// Its first vertex at rest (two `vec4f` each from the arena's first unit), its first source vertex, its
    /// vertices.
    rest: u32,
    src: u32,
    vertices: u32,
    pool: Pool,
    /// Each resident row's slot (its first unit), `NONE` without; whether it holds the row's pose as last written.
    slots: Vec<u32>,
    skinned: Vec<bool>,
    /// The rows drawn, as its pool's instances are.
    drawn: Vec<u16>,
}

struct QuiltGpu {
    mesh: u32,
    pool: Pool,
}

/// What a frame's sync did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    /// Skin jobs and their vertices in the last dispatch made.
    pub jobs: u32,
    pub skinned: u32,
    /// (Resident, part) instances drawn, and the `vec4f` their slots and the parts at rest take.
    pub drawn: u32,
    pub units: u32,
    /// Buffer writes of the last sync.
    pub writes: u32,
}

/// A lot's residents on the GPU.
pub struct Residents {
    /// `ROWS`' pipelines by pass: main, sun, pre-pass, mirror, lamp (`lot.rs`' order).
    pipes: Vec<[Option<wgpu::RenderPipeline>; 5]>,
    skin: wgpu::ComputePipeline,
    params: wgpu::Buffer,
    block: Params,
    arena: Option<wgpu::Buffer>,
    units: Alloc,
    source: wgpu::Buffer,
    sources: Alloc,
    morphs: wgpu::Buffer,
    morph_version: u32,
    jobs: wgpu::Buffer,
    job_rows: Vec<Job>,
    group: Option<wgpu::BindGroup>,
    /// The dispatch the next frame makes (workgroups along x and y).
    pending: Option<[u32; 2]>,
    parts: Vec<PartGpu>,
    region: u32,
    /// Rows whose pose changed since they were last skinned; each row's bounds. `last`: the pose rows as last
    /// written (a band of rows that "changed" holds up to 8 in a row that did not: only those that did are skinned).
    dirty: Vec<bool>,
    last: Vec<f32>,
    bounds: Vec<[f32; 4]>,
    mark: Vec<u32>,
    epoch: u32,
    full: bool,
    blob: (u32, Pool),
    blob_last: Vec<f32>,
    blob_any: bool,
    ring: (u32, Pool),
    ring_last: [f32; 16],
    quilts: Vec<QuiltGpu>,
    props: Vec<Vec<usize>>,
    plain: u16,
    /// What the mirrors' policy asks: the head tops and who is drawn, as last posed.
    heads: Vec<f32>,
    visible: Vec<u8>,
    posed: bool,
    /// The quilts' stretch range as last written to the arena's header (`blanket.wgsl` reads it there).
    quilt_range: [f32; 2],
    pub stats: Stats,
}

fn buffer(gpu: &Gpu, label: &str, bytes: u64, usage: wgpu::BufferUsages) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: bytes.max(16),
        usage,
        mapped_at_creation: false,
    })
}

const STORAGE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE
    .union(wgpu::BufferUsages::COPY_DST)
    .union(wgpu::BufferUsages::COPY_SRC);

/// `old` in a new buffer of `bytes`.
fn grown(gpu: &Gpu, old: &wgpu::Buffer, label: &str, bytes: u64) -> wgpu::Buffer {
    let new = buffer(gpu, label, bytes, STORAGE);
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(old, 0, &new, 0, old.size());
    gpu.queue.submit([encoder.finish()]);
    new
}

/// Rings round the middle on the floor, `stops`: (radius, alpha) outward (a disc when the first radius is 0).
/// Facing up, the game's winding.
fn rings(
    stops: &[(f32, f32)],
    colour: [u8; 3],
    slot: u16,
    segments: u32,
) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for &(r, a) in stops {
        for s in 0..segments {
            let t = s as f32 / segments as f32 * std::f32::consts::TAU;
            vertices.push(Vertex {
                position: [r * t.cos(), 0.0, r * t.sin()],
                normal: [0, 32767, 0],
                slot,
                colour: [colour[0], colour[1], colour[2], (a * 255.0).round() as u8],
                uv: [0.0; 2],
            });
        }
    }
    for k in 0..stops.len() as u32 - 1 {
        for s in 0..segments {
            let (a, b) = (k * segments + s, k * segments + (s + 1) % segments);
            let (c, d) = (a + segments, b + segments);
            indices.extend([a, c, b, b, c, d]);
        }
    }
    (vertices, indices)
}

impl Residents {
    /// The residents of a lot drawn with the session's `set`, in `core`. `plain`: a material slot without maps
    /// (the blobs and the ring are static meshes).
    pub fn new(gpu: &Gpu, set: &Set, core: &mut Core, plain: u16) -> Residents {
        let key = set.key;
        let pipes = ROWS
            .iter()
            .map(|name| {
                let row = |pass| pipelines::find(name, pass).map(|r| set.render(r));
                [
                    row(Pass::Main),
                    row(Pass::Sun),
                    if key.prepass {
                        row(Pass::Prepass)
                    } else {
                        None
                    },
                    row(Pass::Mirror),
                    if key.lamp_shadows {
                        row(Pass::Lamp)
                    } else {
                        None
                    },
                ]
            })
            .collect();
        let skin = set.compute(pipelines::find_compute("skin").expect("the skin pass's row"));
        Residents::with(gpu, skin, pipes, core, plain)
    }

    /// The same on pipelines made by the caller (tests, the measure).
    pub fn with(
        gpu: &Gpu,
        skin: wgpu::ComputePipeline,
        pipes: Vec<[Option<wgpu::RenderPipeline>; 5]>,
        core: &mut Core,
        plain: u16,
    ) -> Residents {
        let region = core.draws.add_region([0.0, 0.0, 0.0, f32::INFINITY]);
        // The contact shadow (`contactBlob`'s radial gradient over a 1 m square) and the selection ring (its
        // gradient from 0.3 to 0.5 of the square, `#7BE38A`).
        let mut mesh = |(v, i): (Vec<Vertex>, Vec<u32>)| {
            core.meshes
                .add(gpu, None, &v, &i, false, true)
                .expect("room for a small mesh")
        };
        let blob = mesh(rings(
            &[(0.0, 0.55), (0.275, 0.3), (0.5, 0.0)],
            [0; 3],
            plain,
            32,
        ));
        let ring = mesh(rings(
            &[(0.41, 0.0), (0.444, 0.85), (0.46, 0.55), (0.5, 0.0)],
            [0x7B, 0xE3, 0x8A],
            plain,
            64,
        ));
        Residents {
            pipes,
            skin,
            params: buffer(
                gpu,
                "skin params",
                size_of::<Params>() as u64,
                wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            ),
            block: Params::default(),
            arena: None,
            units: Alloc::new(0),
            source: buffer(
                gpu,
                "residents at rest",
                (1 << 15) * size_of::<Source>() as u64,
                STORAGE,
            ),
            sources: Alloc::new(1 << 15),
            morphs: buffer(gpu, "face morphs", 16, STORAGE),
            morph_version: 0,
            jobs: buffer(gpu, "skin jobs", 256 * size_of::<Job>() as u64, STORAGE),
            job_rows: Vec::new(),
            group: None,
            pending: None,
            parts: Vec::new(),
            region,
            dirty: vec![false; MAX_CHARACTERS],
            last: Vec::new(),
            bounds: vec![[0.0; 4]; MAX_CHARACTERS],
            mark: vec![0; MAX_CHARACTERS],
            epoch: 0,
            full: false,
            blob: (blob, Pool::default()),
            blob_last: vec![0.0; MAX_CHARACTERS * 16],
            blob_any: false,
            ring: (ring, Pool::default()),
            ring_last: [0.0; 16],
            quilts: Vec::new(),
            props: Vec::new(),
            plain,
            heads: Vec::new(),
            visible: Vec::new(),
            posed: false,
            quilt_range: [0.0; 2],
            stats: Stats::default(),
        }
    }

    /// The pipeline batches with key `key` (`KEY` and up) are drawn by in a pass (`lot.rs`' index: main, sun,
    /// pre-pass, mirror, lamp) and phase: the wisps with the blended things, the rest with the opaque.
    pub fn pipeline(
        &self,
        pass: usize,
        phase: usize,
        key: u32,
        path: Path,
    ) -> Option<&wgpu::RenderPipeline> {
        let row = key.checked_sub(KEY)?;
        if path != Path::Indexed || (row == WISPS) != (phase == 1) {
            return None;
        }
        self.pipes.get(row as usize)?[pass].as_ref()
    }

    /// The arena, once there is one (the scene layout's binding 5).
    pub fn arena(&self) -> Option<&wgpu::Buffer> {
        self.arena.as_ref()
    }

    /// The skin pass into the frame's compute pass, before the cull.
    pub fn dispatch(&self, pass: &mut wgpu::ComputePass) {
        if let (Some([x, y]), Some(group)) = (self.pending, &self.group) {
            pass.set_pipeline(&self.skin);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
    }

    /// The frame's commands hold the dispatch.
    pub fn dispatched(&mut self) {
        self.pending = None;
    }

    /// The residents as last posed, for the mirrors' policy.
    pub fn mirror(&self) -> mirrors::Residents<'_> {
        mirrors::Residents {
            heads: &self.heads,
            visible: &self.visible,
            posed: self.posed,
        }
    }

    /// GPU bytes held.
    pub fn bytes(&self) -> u64 {
        self.arena.as_ref().map_or(0, wgpu::Buffer::size)
            + self.source.size()
            + self.morphs.size()
            + self.jobs.size()
    }

    /// `n` `vec4f` in a row after the pose rows, the arena made larger when short (None at the device's limit).
    fn alloc(&mut self, gpu: &Gpu, core: &mut Core, n: u32) -> Option<u32> {
        if let Some(at) = self.units.alloc(n) {
            return Some(at);
        }
        let old = self.arena.as_ref()?;
        let head = u64::from(self.block.units0) * 16;
        let limit = gpu
            .limits
            .max_buffer_size
            .min(gpu.limits.max_storage_buffer_binding_size);
        let most = ((limit - head) / 16).min(u64::from(u32::MAX)) as u32;
        let was = self.units.size();
        let size = was.saturating_mul(2).max(was.saturating_add(n)).min(most);
        if size < was.saturating_add(n) {
            if !std::mem::replace(&mut self.full, true) {
                eprintln!("[render] the residents' arena is full: some are not drawn");
            }
            return None;
        }
        self.arena = Some(grown(
            gpu,
            old,
            "residents arena",
            head + u64::from(size) * 16,
        ));
        self.units.grow(size);
        self.group = None;
        // (The lot's data group and its bundles hold the old buffer.)
        core.stale();
        self.units.alloc(n)
    }

    /// Brings the GPU side up to `view` and `chars` (`sync` without the props, which are the lot's templates).
    /// `shadows`: the contact shadows' matrices `Characters::update` wrote, `count` of them. Whether anything drawn
    /// changed.
    pub fn apply<V: ResidentView<Quilt = usize>>(
        &mut self,
        gpu: &Gpu,
        core: &mut Core,
        view: &mut View,
        chars: &Characters<V>,
        shadows: &[f32],
        count: usize,
    ) -> bool {
        if view.width == 0 {
            return false;
        }
        let writes = std::cell::Cell::new(0);
        let mut changed = false;
        let write = |buffer: &wgpu::Buffer, at: u64, data: &[u8]| {
            gpu.queue.write_buffer(buffer, at, data);
            writes.set(writes.get() + 1);
        };
        let fresh = self.arena.is_none();
        if fresh {
            let width = view.width as u32;
            self.block = Params {
                pose0: POSE0,
                width,
                off: (view.bones * BONE_TEXELS) as u32,
                units0: POSE0 + MAX_CHARACTERS as u32 * width,
                ..Params::default()
            };
            let units = 1 << 17;
            let arena = buffer(
                gpu,
                "residents arena",
                (u64::from(self.block.units0) + u64::from(units)) * 16,
                STORAGE,
            );
            let b = &self.block;
            let header = [
                b.pose0 as f32,
                b.width as f32,
                b.off as f32,
                b.units0 as f32,
                0.0,
                0.0,
                0.0,
                0.0,
            ];
            write(&arena, 0, bytemuck::cast_slice(&header));
            self.arena = Some(arena);
            self.units = Alloc::new(units);
            core.stale();
        }
        // The quilts' stretch range (local z: the toes, the foot edge), the header's second `vec4f`.
        if self.quilt_range != view.quilt_range
            && let Some(arena) = &self.arena
        {
            self.quilt_range = view.quilt_range;
            write(arena, 16, bytemuck::cast_slice(&self.quilt_range));
        }
        // The face morphs.
        if self.morph_version != view.morph_version {
            self.morph_version = view.morph_version;
            self.block.morph_header = view.morph_header;
            self.morphs = buffer(gpu, "face morphs", view.morphs.len() as u64 * 4, STORAGE);
            write(&self.morphs, 0, bytemuck::cast_slice(&view.morphs));
            self.group = None;
            self.dirty.fill(true);
        }
        // New part meshes: at rest into the arena and the skin pass's buffer, their triangles into the core.
        for i in self.parts.len()..view.parts.len() {
            let p = &view.parts[i];
            let n = p.source.len() as u32;
            let src = match self.sources.alloc(n) {
                Some(at) => at,
                None => {
                    let size = (self.sources.size() * 2).max(self.sources.size() + n);
                    self.source = grown(
                        gpu,
                        &self.source,
                        "residents at rest",
                        u64::from(size) * size_of::<Source>() as u64,
                    );
                    self.sources.grow(size);
                    self.group = None;
                    self.sources.alloc(n).expect("grown")
                }
            };
            // Two `vec4f` a vertex from an even place, so a vertex's are at twice its number. (A part that finds no
            // room draws nothing: `mesh` stays `NONE`.)
            let rest = self.alloc(gpu, core, n * 2 + 1).map(|at| at.div_ceil(2));
            let arena = self.arena.as_ref().expect("made");
            write(
                &self.source,
                u64::from(src) * size_of::<Source>() as u64,
                bytemuck::cast_slice(&p.source),
            );
            let mut mesh = NONE;
            if let Some(rest) = rest {
                write(
                    arena,
                    (u64::from(self.block.units0) + u64::from(rest) * 2) * 16,
                    bytemuck::cast_slice(&p.rest),
                );
                // (Culled by the instance's own sphere: its transform is the resident's bounds.)
                mesh = core
                    .meshes
                    .add_pulled(gpu, &p.indices, rest, [0.0, 0.0, 0.0, 1.0], true)
                    .unwrap_or(NONE);
            }
            self.parts.push(PartGpu {
                mesh,
                rest: rest.unwrap_or(0),
                src,
                vertices: n,
                pool: Pool::default(),
                slots: vec![NONE; MAX_CHARACTERS],
                skinned: vec![false; MAX_CHARACTERS],
                drawn: Vec::new(),
            });
            view.parts[i].changed = true;
        }
        // The pose rows that changed. (Jobs that were never dispatched: their rows are skinned again.)
        let row_bytes = u64::from(self.block.width) * 16;
        let floats = view.width * 4;
        let data = chars.data();
        if self.pending.take().is_some() {
            self.dirty.fill(true);
        }
        {
            let arena = self.arena.as_ref().expect("made");
            if fresh || std::mem::take(&mut view.all_rows) {
                write(arena, u64::from(POSE0) * 16, bytemuck::cast_slice(data));
                self.dirty.fill(true);
                self.last.clear();
                self.last.extend_from_slice(data);
                view.bands.clear();
            }
            for (from, n) in view.bands.drain(..) {
                let (from, n) = (from as usize, n as usize);
                write(
                    arena,
                    u64::from(POSE0) * 16 + from as u64 * row_bytes,
                    bytemuck::cast_slice(&data[from * floats..(from + n) * floats]),
                );
                for row in from..from + n {
                    let at = row * floats..(row + 1) * floats;
                    if self.last[at.clone()] != data[at.clone()] {
                        self.last[at.clone()].copy_from_slice(&data[at]);
                        self.dirty[row] = true;
                    }
                }
            }
        }
        for row in 0..MAX_CHARACTERS {
            if self.dirty[row] {
                self.bounds[row] = bounds(data, floats, view.pelvis, row);
            }
        }
        self.posed = chars.posed;
        let seen = count.min(MAX_CHARACTERS);
        self.heads.clear();
        self.heads.extend_from_slice(&chars.heads[..seen * 3]);
        self.visible.clear();
        self.visible.extend_from_slice(&chars.visible[..seen]);

        // The parts: who wears each now (slots, instances), and the jobs of those whose row changed.
        self.job_rows.clear();
        let mut total = 0u32;
        let (mut drawn, region) = (0, self.region);
        for i in 0..self.parts.len() {
            let p = &mut view.parts[i];
            let rows: &[u16] = if p.enabled && self.parts[i].mesh != NONE {
                &p.rows
            } else {
                &[]
            };
            if std::mem::take(&mut p.changed) {
                changed = true;
                self.epoch += 1;
                for &row in rows {
                    self.mark[row as usize] = self.epoch;
                    if self.parts[i].slots[row as usize] == NONE {
                        let n = self.parts[i].vertices;
                        let slot = self.alloc(gpu, core, n).unwrap_or(NONE);
                        let g = &mut self.parts[i];
                        g.slots[row as usize] = slot;
                        g.skinned[row as usize] = false;
                    }
                }
                let Residents {
                    parts,
                    units,
                    mark,
                    epoch,
                    bounds,
                    ..
                } = self;
                let g = &mut parts[i];
                for &row in &g.drawn {
                    let slot = &mut g.slots[row as usize];
                    if mark[row as usize] != *epoch && *slot != NONE {
                        units.free(*slot, g.vertices);
                        *slot = NONE;
                    }
                }
                // (A row without a slot, the arena full, is not drawn.)
                let PartGpu {
                    drawn: list, slots, ..
                } = g;
                list.clear();
                list.extend(rows.iter().filter(|r| slots[**r as usize] != NONE));
                let shadow = p.flags & job::CASTER != 0;
                let f = if shadow {
                    flags::CASTS_SUN | flags::CASTS_LAMP | flags::MOVER | flags::BOTH_FACES
                } else {
                    flags::SHOWN | flags::BOTH_FACES
                };
                g.pool
                    .show(core, region, KEY + p.row, g.mesh, f, g.drawn.len());
                for (j, &row) in g.drawn.iter().enumerate() {
                    let id = g.pool.ids[j];
                    let far = if p.flags & job::FAR != 0 { FAR_BIT } else { 0 };
                    core.instances.set_colour(id, u32::from(row) | far);
                    core.instances
                        .set_extra(id, g.slots[row as usize].wrapping_sub(g.rest));
                    core.instances
                        .set_transform(id, sphere_rows(bounds[row as usize]));
                }
            }
            let g = &mut self.parts[i];
            drawn += g.drawn.len() as u32;
            for (j, &row) in g.drawn.iter().enumerate() {
                let r = row as usize;
                if !self.dirty[r] && g.skinned[r] {
                    continue;
                }
                g.skinned[r] = true;
                core.instances
                    .set_transform(g.pool.ids[j], sphere_rows(self.bounds[r]));
                self.job_rows.push(Job {
                    first: total,
                    count: g.vertices,
                    src: g.src,
                    dst: g.slots[r],
                    rest: g.rest,
                    row: u32::from(row),
                    flags: p.flags,
                    pad: 0,
                });
                total += g.vertices;
            }
        }
        self.dirty.fill(false);
        if !self.job_rows.is_empty() {
            changed = true;
            let bytes = (self.job_rows.len() * size_of::<Job>()) as u64;
            if self.jobs.size() < bytes {
                self.jobs = buffer(gpu, "skin jobs", bytes.next_power_of_two(), STORAGE);
                self.group = None;
            }
            write(&self.jobs, 0, bytemuck::cast_slice(&self.job_rows));
            let groups = total.div_ceil(64);
            let x = groups.min(SPAN_GROUPS);
            self.block.jobs = self.job_rows.len() as u32;
            self.block.total = total;
            self.block.span = x * 64;
            write(&self.params, 0, bytemuck::bytes_of(&self.block));
            self.pending = Some([x, groups.div_ceil(x)]);
            self.stats.jobs = self.block.jobs;
            self.stats.skinned = total;
        }
        if self.group.is_none() {
            let arena = self.arena.as_ref().expect("made");
            let entries = [&self.params, &self.jobs, &self.source, &self.morphs, arena];
            let entries: Vec<_> = entries
                .iter()
                .enumerate()
                .map(|(i, b)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: b.as_entire_binding(),
                })
                .collect();
            self.group = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("skin"),
                layout: &self.skin.get_bind_group_layout(0),
                entries: &entries,
            }));
        }

        // The contact shadows: a blob a resident row with one.
        let count = seen.min(shadows.len() / 16);
        let (mesh, pool) = (self.blob.0, &mut self.blob.1);
        if pool.ids.len() < count {
            pool.show(
                core,
                region,
                Kind::Contact as u32,
                mesh,
                flags::SHOWN,
                count,
            );
            self.blob_last[..count * 16].fill(f32::NAN);
        }
        let mut any = false;
        for i in 0..pool.ids.len() {
            let zero = [0.0; 16];
            let m: &[f32] = if i < count {
                &shadows[i * 16..i * 16 + 16]
            } else {
                &zero
            };
            any |= m[15] != 0.0;
            let last = &mut self.blob_last[i * 16..i * 16 + 16];
            if m != last {
                last.copy_from_slice(m);
                let id = pool.ids[i];
                core.instances.set_hidden(id, m[15] == 0.0);
                if m[15] != 0.0 {
                    core.instances
                        .set_transform(id, InstanceRow::rows_of(m.try_into().expect("16")));
                }
                changed = true;
            }
        }
        if std::mem::replace(&mut self.blob_any, any) != any {
            core.draws.touch(region);
        }
        // The selection ring (all zeros: hidden).
        if std::mem::take(&mut view.ring_moved) || fresh {
            let m: [f32; 16] = chars.ring().try_into().unwrap_or([0.0; 16]);
            if m != self.ring_last {
                self.ring_last = m;
                let (mesh, pool) = (self.ring.0, &mut self.ring.1);
                let on = m[15] != 0.0;
                pool.show(
                    core,
                    region,
                    Kind::Film as u32,
                    mesh,
                    flags::SHOWN,
                    usize::from(on),
                );
                if on {
                    core.instances
                        .set_transform(pool.ids[0], InstanceRow::rows_of(&m));
                }
                changed = true;
            }
        }
        // The quilts: a copy a sleeper, its bedding's colour and its stretch and fold with it.
        for (quilt, matrices, ext, tint, _) in chars.quilts() {
            let Some(q) = view.quilts.get_mut(*quilt) else {
                continue;
            };
            if self.quilts.len() <= *quilt {
                self.quilts.resize_with(*quilt + 1, || QuiltGpu {
                    mesh: NONE,
                    pool: Pool::default(),
                });
            }
            let g = &mut self.quilts[*quilt];
            if g.mesh == NONE {
                // (Drawn with the lot's plain slot.)
                for v in &mut q.vertices {
                    v.slot = self.plain;
                }
                g.mesh = core
                    .meshes
                    .add(gpu, None, &q.vertices, &q.indices, false, true)
                    .unwrap_or(NONE);
                q.changed = true;
            }
            if !std::mem::take(&mut q.changed) || g.mesh == NONE {
                continue;
            }
            changed = true;
            let n = if q.enabled { q.count } else { 0 };
            g.pool.show(
                core,
                region,
                KEY + BLANKET,
                g.mesh,
                flags::SHOWN | flags::BOTH_FACES,
                n,
            );
            for j in 0..n {
                let id = g.pool.ids[j];
                let m: &[f32; 16] = matrices[j * 16..j * 16 + 16].try_into().expect("16");
                core.instances.set_transform(id, InstanceRow::rows_of(m));
                // The bedding's colour (linear) as bytes the surfaces decode by pow 2.2; the stretch and the pull
                // in millimetres over -2.048 m, 12 bits each from bit 8 (the low byte is an instance's material
                // offset): both go below 0 (a stretch down to -0.3 m, a quilt pulled all the way up -9 m: past its
                // top either way).
                let byte = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u32;
                let t = &tint[j * 3..j * 3 + 3];
                core.instances.set_colour(
                    id,
                    byte(t[0]) | byte(t[1]) << 8 | byte(t[2]) << 16 | 255 << 24,
                );
                let mm = |v: f32| ((v + 2.048) * 1000.0).round().clamp(0.0, 4095.0) as u32;
                core.instances
                    .set_extra(id, mm(ext[j * 2]) << 8 | mm(ext[j * 2 + 1]) << 20);
            }
        }
        self.stats.drawn = drawn;
        self.stats.units = self.units.used();
        self.stats.writes = writes.get();
        changed
    }
}

/// An instance's transform whose unit sphere is `s` (centre, radius).
fn sphere_rows(s: [f32; 4]) -> [[f32; 4]; 3] {
    [
        [s[3], 0.0, 0.0, s[0]],
        [0.0, s[3], 0.0, s[1]],
        [0.0, 0.0, s[3], s[2]],
    ]
}

/// How far from the pelvis a resident reaches (m): the head, the feet, a hand held out.
const REACH: f32 = 1.35;
/// A point of every body at rest that its pelvis carries (m up its middle).
const PELVIS_AT_REST: f32 = 0.95;

/// Resident `row`'s bounds from its pose row (`data`, `floats` a row): a sphere round where its pelvis' matrix
/// (`pelvis`: the bone) carries that point, standing, sitting or lying.
fn bounds(data: &[f32], floats: usize, pelvis: usize, row: usize) -> [f32; 4] {
    let m = &data[row * floats + pelvis * BONE_TEXELS * 4..][..12];
    [
        m[1] * PELVIS_AT_REST + m[3],
        m[5] * PELVIS_AT_REST + m[7],
        m[9] * PELVIS_AT_REST + m[11],
        REACH,
    ]
}

/// Gives `lot` its residents' GPU side, drawn with the session's `set` (`Residents::new`).
pub fn attach(lot: &mut Lot, gpu: &Gpu, set: &Set, plain: u16) {
    lot.residents = Some(Residents::new(gpu, set, &mut lot.core, plain));
}

/// After `Characters::update`: `lot`'s residents brought up to what `chars` are now (`Residents::apply`), and
/// what they hold placed. `shadows`: the contact shadows' matrices the update wrote, `count` rows. Whether anything
/// drawn changed (the lot draws again then).
pub fn sync(
    lot: &mut Lot,
    gpu: &Gpu,
    chars: &mut Characters<View>,
    shadows: &[f32],
    count: usize,
) -> bool {
    let Some(mut r) = lot.residents.take() else {
        return false;
    };
    // (The view's record out of the residents while their numbers are read.)
    let mut view = std::mem::take(chars.view_mut());
    let mut changed = r.apply(gpu, &mut lot.core, &mut view, chars, shadows, count);
    // What residents hold: a copy of the prop's template a holder.
    r.props.resize_with(view.props.len(), Vec::new);
    for (p, placed) in view.props.iter_mut().zip(&mut r.props) {
        if !std::mem::take(&mut p.changed) {
            continue;
        }
        changed = true;
        let n = if p.enabled { p.count } else { 0 };
        for j in 0..n.max(placed.len()) {
            if j >= placed.len() {
                placed.push(lot.add_placement(p.template, &[0.0; 16], flags::SHOWN));
            }
            // (A hidden copy keeps its matrix.)
            let ids = lot.placed(placed[j]).to_vec();
            lot.set_hidden(&ids, j >= n);
            if j < n {
                lot.set_matrix(&ids, p.packed[j * 16..j * 16 + 16].try_into().expect("16"));
            }
        }
    }
    *chars.view_mut() = view;
    if chars.shadow_posed {
        lot.sun.posed();
    }
    lot.residents = Some(r);
    if changed {
        lot.touch();
    }
    changed
}

#[cfg(test)]
mod tests;
