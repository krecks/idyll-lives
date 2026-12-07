//! A model file as the game reads it (`importFile` of `web/src/render/pc/models.ts`): every primitive baked into
//! the file's model space at rest (the node hierarchy flattened, under the `__root__` that takes glTF into the
//! game's left-handed space), its moving parts (the nodes its clips move, each with everything below it), its
//! clips sampled (`model_clips`), every named node's rest matrix, and its materials. Every build of it copies the
//! geometry; the file is kept by `client_scene::model_files` as it was fetched (`HeldFile`), the CPU copy every
//! reader takes vertices from.
//!
//! Matrices and vertex arrays are rounded to 32 bits where the TS keeps them in `Float32Array`s.

use super::glb::{self, Glb, Gltf, Material};
use crate::gpu::meshes::Vertex;
use client_base::js::fround;
use client_scene::gltf_accessors::{read_accessor, read_indices};
use client_scene::math::{Mat4, Quat, compose, invert, multiply};
use client_scene::model_clips::{CLIP_RATE, ClipTrack, ModelClip};
use client_scene::model_parts_a::{Floats, VData, compute_normals, determinant, transform_data};
use client_scene::model_parts_b::rest_normals;

/// The frame rate the clips are keyed at.
const FPS: f64 = 60.0;

/// A primitive of the file, baked into model space.
#[derive(Debug, Clone)]
pub struct FilePiece {
    /// Builds copy it, never change it.
    pub data: VData,
    /// The file's material (an index into `LoadedFile::materials`), and its name in the file.
    pub material: Option<usize>,
    pub material_name: String,
    /// The moving part it belongs to, or -1.
    pub part: i32,
    /// The names of its node and the nodes above it, nearest first (`BuildOptions.parts`).
    pub nodes: Vec<String>,
    /// For a part scaled to nothing at rest: the shape where its clip grows it (its normals and UVs come from it).
    pub full: Option<VData>,
}

/// A moving part: the node a clip moves, its pivot (its origin at rest, model space) and its whole place then.
#[derive(Debug, Clone)]
pub struct Part {
    pub name: String,
    pub pivot: [f64; 3],
    pub rest: Mat4,
}

#[derive(Debug, Clone)]
pub struct LoadedFile {
    pub pieces: Vec<FilePiece>,
    pub parts: Vec<Part>,
    /// By name, in the file's order.
    pub clips: Vec<(String, ModelClip)>,
    /// Every named node's place at rest in model space (the first node of a name).
    pub named: Vec<(String, Mat4)>,
    pub materials: Vec<Material>,
}

impl LoadedFile {
    /// Bytes of its decoded pieces and clips (`modelFileCensus`).
    pub fn bytes(&self) -> usize {
        let data = |d: &VData| {
            let f = |x: &Option<Floats>| x.as_ref().map_or(0, |v| v.len() * 4);
            d.positions.len() * 4
                + f(&d.normals)
                + f(&d.uvs)
                + f(&d.colors)
                + f(&d.tangents)
                + d.indices.len() * 4
        };
        let pieces: usize = self
            .pieces
            .iter()
            .map(|p| data(&p.data) + p.full.as_ref().map_or(0, data))
            .sum();
        let clips: usize = self
            .clips
            .iter()
            .flat_map(|(_, c)| c.tracks.iter())
            .map(|t| t.poses.len() * 4)
            .sum();
        pieces + clips
    }
}

/// A file read in a job worker (`read`, then `to_bytes`), for the client to take with a copy (`from_bytes`).
pub fn read_job(input: &[u8]) -> Result<Vec<u8>, String> {
    Ok(read(input)?.to_bytes())
}

impl LoadedFile {
    /// The file as bytes, for another thread (`from_bytes` takes it back as it was).
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut w = Out(Vec::new());
        w.n(self.pieces.len());
        for p in &self.pieces {
            w.data(&p.data);
            w.opt(p.material.map(|m| m as f64));
            w.str(&p.material_name);
            w.f(p.part as f64);
            w.n(p.nodes.len());
            p.nodes.iter().for_each(|n| w.str(n));
            w.b(p.full.is_some());
            if let Some(full) = &p.full {
                w.data(full);
            }
        }
        w.n(self.parts.len());
        for p in &self.parts {
            w.str(&p.name);
            w.fs(&p.pivot);
            w.fs(&p.rest);
        }
        w.n(self.clips.len());
        for (name, clip) in &self.clips {
            w.str(name);
            w.f(clip.duration);
            w.n(clip.tracks.len());
            for t in &clip.tracks {
                w.f(t.part);
                w.f32s(&t.poses);
                w.f(t.depth);
            }
        }
        w.n(self.named.len());
        for (name, m) in &self.named {
            w.str(name);
            w.fs(m);
        }
        w.n(self.materials.len());
        for m in &self.materials {
            w.opt_str(m.name.as_deref());
            w.b(m.pbr_metallic_roughness.is_some());
            if let Some(p) = &m.pbr_metallic_roughness {
                w.b(p.base_color_factor.is_some());
                w.fs(&p.base_color_factor.unwrap_or_default());
                w.opt(p.metallic_factor);
                w.opt(p.roughness_factor);
            }
            w.b(m.emissive_factor.is_some());
            w.fs(&m.emissive_factor.unwrap_or_default());
            w.opt_str(m.alpha_mode.as_deref());
            w.opt(m.alpha_cutoff);
            w.b(m.double_sided);
        }
        w.0
    }

    /// The file `to_bytes` wrote.
    pub fn from_bytes(bytes: &[u8]) -> Result<LoadedFile, String> {
        let mut r = In(bytes);
        let pieces = (0..r.n()?)
            .map(|_| {
                Ok(FilePiece {
                    data: r.data()?,
                    material: r.opt()?.map(|m| m as usize),
                    material_name: r.str()?,
                    part: r.f()? as i32,
                    nodes: (0..r.n()?).map(|_| r.str()).collect::<Result<_, _>>()?,
                    full: if r.b()? { Some(r.data()?) } else { None },
                })
            })
            .collect::<Result<_, String>>()?;
        let parts = (0..r.n()?)
            .map(|_| {
                Ok(Part {
                    name: r.str()?,
                    pivot: r.fs()?,
                    rest: r.fs()?,
                })
            })
            .collect::<Result<_, String>>()?;
        let clips = (0..r.n()?)
            .map(|_| {
                let name = r.str()?;
                let duration = r.f()?;
                let tracks = (0..r.n()?)
                    .map(|_| {
                        Ok(ClipTrack {
                            part: r.f()?,
                            poses: r.f32s()?,
                            depth: r.f()?,
                        })
                    })
                    .collect::<Result<_, String>>()?;
                Ok((name, ModelClip { duration, tracks }))
            })
            .collect::<Result<_, String>>()?;
        let named = (0..r.n()?)
            .map(|_| Ok((r.str()?, r.fs()?)))
            .collect::<Result<_, String>>()?;
        let materials = (0..r.n()?)
            .map(|_| {
                let name = r.opt_str()?;
                let pbr = if r.b()? {
                    let has = r.b()?;
                    let base: [f64; 4] = r.fs()?;
                    Some(glb::Pbr {
                        base_color_factor: has.then_some(base),
                        metallic_factor: r.opt()?,
                        roughness_factor: r.opt()?,
                    })
                } else {
                    None
                };
                let has = r.b()?;
                let emissive: [f64; 3] = r.fs()?;
                Ok(Material {
                    name,
                    pbr_metallic_roughness: pbr,
                    emissive_factor: has.then_some(emissive),
                    alpha_mode: r.opt_str()?,
                    alpha_cutoff: r.opt()?,
                    double_sided: r.b()?,
                })
            })
            .collect::<Result<_, String>>()?;
        if !r.0.is_empty() {
            return Err("a read model file with bytes left over".into());
        }
        Ok(LoadedFile {
            pieces,
            parts,
            clips,
            named,
            materials,
        })
    }
}

/// `LoadedFile::to_bytes`' writer (little-endian).
struct Out(Vec<u8>);

impl Out {
    fn f(&mut self, x: f64) {
        self.0.extend_from_slice(&x.to_le_bytes());
    }
    fn n(&mut self, n: usize) {
        self.0.extend_from_slice(&(n as u32).to_le_bytes());
    }
    fn b(&mut self, b: bool) {
        self.0.push(b as u8);
    }
    fn fs(&mut self, xs: &[f64]) {
        xs.iter().for_each(|&x| self.f(x));
    }
    fn f32s(&mut self, xs: &[f32]) {
        self.n(xs.len());
        xs.iter()
            .for_each(|x| self.0.extend_from_slice(&x.to_le_bytes()));
    }
    fn str(&mut self, s: &str) {
        self.n(s.len());
        self.0.extend_from_slice(s.as_bytes());
    }
    fn opt(&mut self, x: Option<f64>) {
        self.b(x.is_some());
        self.f(x.unwrap_or(0.0));
    }
    fn opt_str(&mut self, s: Option<&str>) {
        self.b(s.is_some());
        self.str(s.unwrap_or(""));
    }
    fn floats(&mut self, x: Option<&Floats>) {
        match x {
            None => self.0.push(0),
            Some(Floats::F32(v)) => {
                self.0.push(1);
                self.f32s(v);
            }
            Some(Floats::F64(v)) => {
                self.0.push(2);
                self.n(v.len());
                self.fs(v);
            }
        }
    }
    fn data(&mut self, d: &VData) {
        self.floats(Some(&d.positions));
        self.floats(d.normals.as_ref());
        self.floats(d.uvs.as_ref());
        self.floats(d.colors.as_ref());
        self.floats(d.tangents.as_ref());
        self.n(d.indices.len());
        d.indices
            .iter()
            .for_each(|i| self.0.extend_from_slice(&i.to_le_bytes()));
    }
}

/// `LoadedFile::from_bytes`' reader.
struct In<'a>(&'a [u8]);

impl In<'_> {
    fn take(&mut self, n: usize) -> Result<&[u8], String> {
        if n > self.0.len() {
            return Err("a read model file cut short".into());
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn words<const N: usize>(
        &mut self,
        count: usize,
    ) -> Result<impl Iterator<Item = [u8; N]> + '_, String> {
        let bytes = self.take(
            count
                .checked_mul(N)
                .ok_or("a read model file's count too big")?,
        )?;
        Ok(bytes.as_chunks::<N>().0.iter().copied())
    }
    fn f(&mut self) -> Result<f64, String> {
        Ok(f64::from_le_bytes(
            self.take(8)?.try_into().expect("8 bytes"),
        ))
    }
    fn n(&mut self) -> Result<usize, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().expect("4 bytes")) as usize)
    }
    fn b(&mut self) -> Result<bool, String> {
        Ok(self.take(1)?[0] != 0)
    }
    fn fs<const N: usize>(&mut self) -> Result<[f64; N], String> {
        let mut out = [0.0; N];
        for x in &mut out {
            *x = self.f()?;
        }
        Ok(out)
    }
    fn f32s(&mut self) -> Result<Vec<f32>, String> {
        let n = self.n()?;
        Ok(self.words::<4>(n)?.map(f32::from_le_bytes).collect())
    }
    fn str(&mut self) -> Result<String, String> {
        let n = self.n()?;
        String::from_utf8(self.take(n)?.to_vec()).map_err(|e| e.to_string())
    }
    fn opt(&mut self) -> Result<Option<f64>, String> {
        let has = self.b()?;
        let x = self.f()?;
        Ok(has.then_some(x))
    }
    fn opt_str(&mut self) -> Result<Option<String>, String> {
        let has = self.b()?;
        let s = self.str()?;
        Ok(has.then_some(s))
    }
    fn floats(&mut self) -> Result<Option<Floats>, String> {
        Ok(match self.take(1)?[0] {
            0 => None,
            1 => Some(Floats::F32(self.f32s()?)),
            _ => {
                let n = self.n()?;
                Some(Floats::F64(
                    self.words::<8>(n)?.map(f64::from_le_bytes).collect(),
                ))
            }
        })
    }
    fn data(&mut self) -> Result<VData, String> {
        let positions = self
            .floats()?
            .ok_or("a read model file's piece without positions")?;
        let (normals, uvs, colors, tangents) = (
            self.floats()?,
            self.floats()?,
            self.floats()?,
            self.floats()?,
        );
        let n = self.n()?;
        let indices = self.words::<4>(n)?.map(u32::from_le_bytes).collect();
        Ok(VData {
            positions,
            normals,
            uvs,
            colors,
            tangents,
            indices,
        })
    }
}

/// A model file as `client_scene::model_files` keeps it: its bytes as fetched (the compressed copy, about a third of
/// what they read to; the TS keeps them read), read again by each build or reader. The mesh buffers keep no copy
/// of a model's vertices (`cpu_copy`): this is the one.
#[derive(Debug, Clone)]
pub struct HeldFile(Vec<u8>);

impl HeldFile {
    /// The file to hold and what it reads to (for the build waiting for it), or why it does not read.
    pub fn new(bytes: Vec<u8>) -> Result<(HeldFile, LoadedFile), String> {
        let file = read(&bytes)?;
        Ok((HeldFile(bytes), file))
    }

    /// The file read again: every view decoded afresh, nothing kept between reads.
    pub fn read(&self) -> LoadedFile {
        read(&self.0).expect("a held file has read once: the same bytes read the same")
    }

    /// Bytes held (`__memCensus`' `modelFiles`).
    pub fn bytes(&self) -> usize {
        self.0.len()
    }
}

#[derive(Debug, Clone)]
struct FileNode {
    name: String,
    parent: i64,
    t: [f64; 3],
    r: Quat,
    s: [f64; 3],
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Prop {
    T,
    R,
    S,
}

#[derive(Debug, Clone)]
struct Track {
    node: usize,
    prop: Prop,
    frames: Vec<f64>,
    values: Vec<Vec<f64>>,
    step: bool,
}

#[derive(Debug, Clone)]
struct Group {
    name: String,
    tracks: Vec<Track>,
    to: f64,
}

fn round32(m: &mut [f64]) {
    for x in m.iter_mut() {
        *x = fround(*x);
    }
}

/// The `__root__` above a file's scene: scaled -1 in z and turned half round y.
fn root() -> Mat4 {
    let mut m = [0.0; 16];
    compose(1.0, 1.0, -1.0, &[0.0, 1.0, 0.0, 0.0], 0.0, 0.0, 0.0, &mut m);
    round32(&mut m);
    m
}

struct Nodes {
    nodes: Vec<FileNode>,
    root: Mat4,
}

impl Nodes {
    /// A node's world matrix (model space), its parents' worked out first.
    fn world(&self, i: usize) -> Mat4 {
        let n = &self.nodes[i];
        let parent = if n.parent < 0 {
            self.root
        } else {
            self.world(n.parent as usize)
        };
        let mut local = [0.0; 16];
        compose(
            n.s[0], n.s[1], n.s[2], &n.r, n.t[0], n.t[1], n.t[2], &mut local,
        );
        round32(&mut local);
        let mut out = [0.0; 16];
        multiply(&local, &parent, &mut out);
        round32(&mut out);
        out
    }

    fn set(&mut self, track: &Track, frame: f64) {
        let v = evaluate(track, frame);
        let n = &mut self.nodes[track.node];
        match track.prop {
            Prop::T => n.t = [v[0], v[1], v[2]],
            Prop::S => n.s = [v[0], v[1], v[2]],
            Prop::R => n.r = [v[0], v[1], v[2], v[3]],
        }
    }

    fn at(&mut self, group: &Group, frame: f64) {
        for track in &group.tracks {
            self.set(track, frame);
        }
    }
}

/// Reads a `.glb` file's bytes (`glb::read`, then `read_file`).
pub fn read(bytes: &[u8]) -> Result<LoadedFile, String> {
    read_file(glb::read(bytes)?)
}

/// The file as the game reads it (`importFile`).
pub fn read_file(file: Glb) -> Result<LoadedFile, String> {
    let gltf = &file.gltf;
    let mut nodes = Nodes {
        nodes: gltf
            .nodes
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let (mut t, mut r, mut s) = (
                    n.translation.unwrap_or([0.0; 3]),
                    n.rotation.unwrap_or([0.0, 0.0, 0.0, 1.0]),
                    n.scale.unwrap_or([1.0; 3]),
                );
                if let Some(m) = &n.matrix {
                    (t, r, s) = decompose(m);
                }
                FileNode {
                    name: n.name.clone().unwrap_or_else(|| format!("node{i}")),
                    parent: -1,
                    t,
                    r,
                    s,
                }
            })
            .collect(),
        root: root(),
    };
    // The scene's nodes, in the file's order, each with its parent.
    let mut in_scene = vec![false; gltf.nodes.len()];
    fn visit(
        g: &Gltf,
        nodes: &mut Nodes,
        seen: &mut [bool],
        i: usize,
        parent: i64,
    ) -> Result<(), String> {
        if *seen.get(i).ok_or("a node that isn't there")? {
            return Err("a node twice in the scene".into());
        }
        seen[i] = true;
        nodes.nodes[i].parent = parent;
        for &c in &g.nodes[i].children {
            visit(g, nodes, seen, c, i as i64)?;
        }
        Ok(())
    }
    if let Some(scene) = gltf.scenes.get(gltf.scene.unwrap_or(0)) {
        for &i in &scene.nodes {
            visit(gltf, &mut nodes, &mut in_scene, i, -1)?;
        }
    }

    let groups = read_groups(&file, nodes.nodes.len())?;
    // The nodes the clips move: each, with all below it, is a moving part (first moved first).
    let mut moved: Vec<usize> = Vec::new();
    for t in groups.iter().flat_map(|g| g.tracks.iter()) {
        if !moved.contains(&t.node) {
            moved.push(t.node);
        }
    }
    // At rest: where each clip starts.
    for g in &groups {
        nodes.at(g, 0.0);
    }
    let rest: Vec<Mat4> = moved.iter().map(|&i| nodes.world(i)).collect();
    let part_of = |nodes: &Nodes, node: usize| -> i32 {
        let mut n = node as i64;
        while n >= 0 {
            if let Some(i) = moved.iter().position(|&m| m as i64 == n) {
                return i as i32;
            }
            n = nodes.nodes[n as usize].parent;
        }
        -1
    };
    // A part grown from nothing (water, flames: scaled to almost 0 at rest) bakes flat, so its normals and the
    // finishes' UVs come from where a clip ends with it largest (`FilePiece::full`).
    let mut grown_by: Vec<Option<usize>> = vec![None; moved.len()];
    let mut largest: Vec<f64> = rest.iter().map(|m| determinant(m).abs()).collect();
    for (gi, group) in groups.iter().enumerate() {
        nodes.at(group, group.to);
        for (i, &node) in moved.iter().enumerate() {
            let size = determinant(&nodes.world(node)).abs();
            if size > largest[i] {
                largest[i] = size;
                grown_by[i] = Some(gi);
            }
        }
        nodes.at(group, 0.0);
    }
    for i in 0..moved.len() {
        if grown_by[i].is_some() && determinant(&rest[i]).abs() > largest[i] * 0.01 {
            grown_by[i] = None;
        }
    }

    let mut pieces = Vec::new();
    let mut named: Vec<(String, Mat4)> = Vec::new();
    for (index, gn) in gltf.nodes.iter().enumerate() {
        if !in_scene[index] {
            continue;
        }
        let name = nodes.nodes[index].name.clone();
        if !named.iter().any(|(n, _)| *n == name) {
            named.push((name.clone(), nodes.world(index)));
        }
        let Some(mesh) = gn.mesh else { continue };
        let primitives = gltf.meshes.get(mesh).map_or(&[][..], |m| &m.primitives[..]);
        for (p, primitive) in primitives.iter().enumerate() {
            let Some(&position) = primitive.attributes.get("POSITION") else {
                continue;
            };
            if primitive.mode.unwrap_or(4) != 4 {
                continue;
            }
            let raw = read_primitive(&file, primitive, position)?;
            if raw.positions.is_empty() {
                continue;
            }
            let part = part_of(&nodes, index);
            // The names of its mesh and the nodes above it (a node's second and later primitives' meshes are
            // named apart, `_primitive<p>`).
            let mut names = Vec::new();
            if primitives.len() > 1 {
                names.push(format!("{name}_primitive{p}"));
            }
            let mut n = index as i64;
            while n >= 0 {
                names.push(nodes.nodes[n as usize].name.clone());
                n = nodes.nodes[n as usize].parent;
            }
            names.push("__root__".into());
            let group = if part >= 0 {
                grown_by[part as usize]
            } else {
                None
            };
            let as_read = group.map(|_| raw.clone());
            let world = nodes.world(index);
            let mut data = raw;
            transform_data(&mut data, &world);
            let mut piece = FilePiece {
                data,
                material: primitive.material,
                material_name: match primitive.material {
                    None => "__GLTFLoader._default".into(),
                    Some(m) => gltf
                        .materials
                        .get(m)
                        .and_then(|m| m.name.clone())
                        .unwrap_or_else(|| format!("material{m}")),
                },
                part,
                nodes: names,
                full: None,
            };
            if let (Some(g), Some(mut as_read)) = (group, as_read) {
                // Its normals at rest by the inverse transpose of its matrix (flattened, they lean towards the
                // grow axis): the instance's pose turns them back into the grown shape's.
                let local = as_read.normals.as_ref().map(|n| n.to_vec());
                rest_normals(&mut piece.data, local.as_deref(), &world);
                nodes.at(&groups[g], groups[g].to);
                transform_data(&mut as_read, &nodes.world(index));
                piece.full = Some(as_read);
                nodes.at(&groups[g], 0.0);
            }
            pieces.push(piece);
        }
    }
    let parts = moved
        .iter()
        .enumerate()
        .map(|(i, &node)| Part {
            name: nodes.nodes[node].name.clone(),
            pivot: [rest[i][12], rest[i][13], rest[i][14]],
            rest: rest[i],
        })
        .collect();
    // (Each read with the others at rest: a part inside another is read with it closed.)
    let mut clips = Vec::new();
    for group in &groups {
        let clip = read_clip(group, &mut nodes, &moved, &rest);
        nodes.at(group, 0.0);
        clips.push((group.name.clone(), clip));
    }
    Ok(LoadedFile {
        pieces,
        parts,
        clips,
        named,
        materials: gltf.materials.clone(),
    })
}

/// A primitive's vertex arrays as the file has them (`readPrimitive`): normals computed when it has none, a
/// colour of three made four, its triangles (or its vertices in order).
fn read_primitive(
    file: &Glb,
    primitive: &glb::Primitive,
    position: usize,
) -> Result<VData, String> {
    let accessor = |i: usize| read_accessor(&file.accessors, i);
    let at = &primitive.attributes;
    let positions = accessor(position)?.0;
    let count = positions.len() / 3;
    let indices = match primitive.indices {
        Some(i) => read_indices(&file.accessors, i)?,
        None => (0..count as u32).collect(),
    };
    let normals = match at.get("NORMAL") {
        Some(&n) => accessor(n)?.0,
        None => {
            let p: Vec<f64> = positions.iter().map(|&x| x as f64).collect();
            let mut n = vec![0.0; p.len()];
            compute_normals(&p, &indices, &mut n);
            n.iter().map(|&x| x as f32).collect()
        }
    };
    let colors = match at.get("COLOR_0") {
        None => None,
        Some(&c) => {
            let (values, components) = accessor(c)?;
            Some(if components == 4 {
                values
            } else {
                (0..count * 4)
                    .map(|i| {
                        if i % 4 == 3 {
                            1.0
                        } else {
                            values[(i >> 2) * 3 + (i % 4)]
                        }
                    })
                    .collect()
            })
        }
    };
    let optional = |name: &str| -> Result<Option<Floats>, String> {
        at.get(name)
            .map(|&i| accessor(i).map(|v| Floats::F32(v.0)))
            .transpose()
    };
    Ok(VData {
        positions: Floats::F32(positions),
        normals: Some(Floats::F32(normals)),
        uvs: optional("TEXCOORD_0")?,
        colors: colors.map(Floats::F32),
        tangents: optional("TANGENT")?,
        indices,
    })
}

/// The file's animations as tracks (translation, rotation and scale; empty ones left out), each held at its
/// first and last values from frame 0 to the last key of any of its group's.
fn read_groups(file: &Glb, nodes: usize) -> Result<Vec<Group>, String> {
    let mut groups = Vec::new();
    for (index, animation) in file.gltf.animations.iter().enumerate() {
        let mut tracks = Vec::new();
        for channel in &animation.channels {
            let prop = match channel.target.path.as_str() {
                "translation" => Prop::T,
                "rotation" => Prop::R,
                "scale" => Prop::S,
                _ => continue,
            };
            let Some(node) = channel.target.node.filter(|&n| n < nodes) else {
                continue;
            };
            let sampler = animation
                .samplers
                .get(channel.sampler)
                .ok_or("a channel without its sampler")?;
            let input = read_accessor(&file.accessors, sampler.input)?.0;
            let (output, components) = read_accessor(&file.accessors, sampler.output)?;
            let cubic = sampler.interpolation.as_deref() == Some("CUBICSPLINE");
            // (A cubic spline's keys are read at their values, played as straight lines between them.)
            let stride = if cubic { components * 3 } else { components };
            let at = if cubic { components } else { 0 };
            let values = (0..input.len())
                .map(|k| {
                    let from = k * stride + at;
                    output
                        .get(from..from + components)
                        .map(|v| v.iter().map(|&x| x as f64).collect())
                        .ok_or("a sampler with fewer values than keys")
                })
                .collect::<Result<Vec<Vec<f64>>, _>>()?;
            if values.is_empty() {
                continue;
            }
            tracks.push(Track {
                node,
                prop,
                frames: input.iter().map(|&t| t as f64 * FPS).collect(),
                values,
                step: sampler.interpolation.as_deref() == Some("STEP"),
            });
        }
        if tracks.is_empty() {
            continue;
        }
        let to = tracks
            .iter()
            .map(|t| *t.frames.last().unwrap())
            .fold(f64::NEG_INFINITY, f64::max);
        for t in &mut tracks {
            if t.frames[0] > 0.0 {
                t.frames.insert(0, 0.0);
                let first = t.values[0].clone();
                t.values.insert(0, first);
            }
            if *t.frames.last().unwrap() < to {
                t.frames.push(to);
                let last = t.values.last().unwrap().clone();
                t.values.push(last);
            }
        }
        groups.push(Group {
            name: animation
                .name
                .clone()
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| format!("animation{index}")),
            tracks,
            to,
        });
    }
    Ok(groups)
}

/// A track's value at `frame`: linear (a rotation spherically), or stepped.
fn evaluate(track: &Track, frame: f64) -> Vec<f64> {
    let (frames, values) = (&track.frames, &track.values);
    let last = frames.len() as i64 - 1;
    let mut key: i64 = 0;
    while key >= 0 && frame < frames[key as usize] {
        key -= 1;
    }
    while key < last && frame >= frames[key as usize + 1] {
        key += 1;
    }
    if key < 0 {
        return values[0].clone();
    }
    if key + 1 > last {
        return values[last as usize].clone();
    }
    let (k, a, b) = (
        key as usize,
        &values[key as usize],
        &values[key as usize + 1],
    );
    if track.step {
        return if frames[k + 1] > frame {
            a.clone()
        } else {
            b.clone()
        };
    }
    let gradient = (frame - frames[k]) / (frames[k + 1] - frames[k]);
    if track.prop == Prop::R {
        slerp(a, b, gradient)
    } else {
        a.iter()
            .zip(b)
            .map(|(v, w)| v + (w - v) * gradient)
            .collect()
    }
}

/// Spherical interpolation of two quaternions (`Quaternion.Slerp`).
fn slerp(left: &[f64], right: &[f64], amount: f64) -> Vec<f64> {
    let mut dot = left[0] * right[0] + left[1] * right[1] + left[2] * right[2] + left[3] * right[3];
    let flip = dot < 0.0;
    if flip {
        dot = -dot;
    }
    let (a, b) = if dot > 0.999999 {
        (1.0 - amount, if flip { -amount } else { amount })
    } else {
        let angle = dot.acos();
        let inv = 1.0 / angle.sin();
        let b = (amount * angle).sin() * inv;
        (
            ((1.0 - amount) * angle).sin() * inv,
            if flip { -b } else { b },
        )
    };
    (0..4).map(|k| a * left[k] + b * right[k]).collect()
}

/// A clip's poses of the parts it moves (`readClip`): each node's world matrix then, relative to its world
/// matrix at rest. The parts inside one it moves go with it.
fn read_clip(group: &Group, nodes: &mut Nodes, moved: &[usize], rest: &[Mat4]) -> ModelClip {
    let duration = (group.to / FPS).max(0.0);
    let samples = ((duration * CLIP_RATE).ceil() as usize + 1).max(2);
    let animated: Vec<usize> = group.tracks.iter().map(|t| t.node).collect();
    // Per moving part: the depth of the outermost node of it, or around it, that the clip moves (-1: none).
    // (The `__root__` node counts as a parent.)
    let depth_of = |nodes: &Nodes, node: usize| -> f64 {
        let mut depth = -1.0;
        let mut d = 1.0;
        let mut n = nodes.nodes[node].parent;
        while n >= 0 {
            d += 1.0;
            n = nodes.nodes[n as usize].parent;
        }
        let mut n = node as i64;
        while n >= 0 {
            if animated.contains(&(n as usize)) {
                depth = d;
            }
            n = nodes.nodes[n as usize].parent;
            d -= 1.0;
        }
        depth
    };
    let targets: Vec<usize> = moved
        .iter()
        .copied()
        .filter(|&n| depth_of(nodes, n) >= 0.0)
        .collect();
    let mut tracks: Vec<ClipTrack> = targets
        .iter()
        .map(|&node| ClipTrack {
            part: moved.iter().position(|&m| m == node).unwrap() as f64,
            poses: vec![0.0; samples * 16],
            depth: depth_of(nodes, node),
        })
        .collect();
    let inverse: Vec<Mat4> = targets
        .iter()
        .map(|&node| {
            let mut m = [0.0; 16];
            invert(
                &rest[moved.iter().position(|&n| n == node).unwrap()],
                &mut m,
            );
            round32(&mut m);
            m
        })
        .collect();
    for s in 0..samples {
        let frame = (s as f64 / CLIP_RATE).min(duration) * FPS;
        nodes.at(group, frame);
        for (i, &node) in targets.iter().enumerate() {
            // Vertices at rest, back into the node's own space, then out to where the node is now.
            let mut pose = [0.0; 16];
            multiply(&inverse[i], &nodes.world(node), &mut pose);
            for (k, v) in pose.iter().enumerate() {
                tracks[i].poses[s * 16 + k] = *v as f32;
            }
        }
    }
    ModelClip { duration, tracks }
}

/// A node's `matrix` as translation, rotation and scale (`Matrix.decompose`, without a mirror).
fn decompose(m: &[f64; 16]) -> ([f64; 3], Quat, [f64; 3]) {
    let hypot = |a: f64, b: f64, c: f64| (a * a + b * b + c * c).sqrt();
    let mut s = [
        hypot(m[0], m[1], m[2]),
        hypot(m[4], m[5], m[6]),
        hypot(m[8], m[9], m[10]),
    ];
    if determinant(m) <= 0.0 {
        s[1] *= -1.0;
    }
    let r = |i: usize, j: usize| {
        if s[i] != 0.0 {
            m[i * 4 + j] / s[i]
        } else {
            0.0
        }
    };
    let (m00, m01, m02) = (r(0, 0), r(0, 1), r(0, 2));
    let (m10, m11, m12) = (r(1, 0), r(1, 1), r(1, 2));
    let (m20, m21, m22) = (r(2, 0), r(2, 1), r(2, 2));
    let trace = m00 + m11 + m22;
    let q = if trace > 0.0 {
        let k = 0.5 / (trace + 1.0).sqrt();
        [(m12 - m21) * k, (m20 - m02) * k, (m01 - m10) * k, 0.25 / k]
    } else if m00 > m11 && m00 > m22 {
        let k = 2.0 * (1.0 + m00 - m11 - m22).sqrt();
        [0.25 * k, (m10 + m01) / k, (m20 + m02) / k, (m12 - m21) / k]
    } else if m11 > m22 {
        let k = 2.0 * (1.0 + m11 - m00 - m22).sqrt();
        [(m10 + m01) / k, 0.25 * k, (m21 + m12) / k, (m20 - m02) / k]
    } else {
        let k = 2.0 * (1.0 + m22 - m00 - m11).sqrt();
        [(m20 + m02) / k, (m21 + m12) / k, 0.25 * k, (m01 - m10) / k]
    };
    ([m[12], m[13], m[14]], q, s)
}

/// A piece's vertices in the static 32-byte format (`gpu::meshes::Vertex`), shaded by material `slot`: normals
/// to snorm16, colours to unorm8 (white without), UVs as they are (0 without).
pub fn vertices(data: &VData, slot: u16) -> Vec<Vertex> {
    let count = data.positions.len() / 3;
    let get = |f: &Option<Floats>, i: usize, or: f64| f.as_ref().map_or(or, |v| v.get(i));
    let snorm = |x: f64| (x.clamp(-1.0, 1.0) * 32767.0).round() as i16;
    let unorm = |x: f64| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    (0..count)
        .map(|i| Vertex {
            position: [0, 1, 2].map(|k| data.positions.get(i * 3 + k) as f32),
            normal: [0, 1, 2].map(|k| snorm(get(&data.normals, i * 3 + k, 0.0))),
            slot,
            colour: [0, 1, 2, 3].map(|k| unorm(get(&data.colors, i * 4 + k, 1.0))),
            uv: [0, 1].map(|k| get(&data.uvs, i * 2 + k, 0.0) as f32),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use meshoptimizer as mo;
    use serde_json::json;

    /// A `.glb` of one triangle (quantised positions: int16 normalised, as `cargo assets` writes them) under a
    /// node moved 1 m along x, its views compressed with meshopt, and a clip that moves the node 2 m up in a second.
    fn glb() -> Vec<u8> {
        let positions: [i16; 12] = [0, 0, 0, 0, 0, 32767, 0, 0, 0, 0, 32767, 0];
        let raw: Vec<u8> = positions.iter().flat_map(|v| v.to_le_bytes()).collect();
        let mut vertices = vec![0u8; mo::encode_vertex_buffer_bound(3, 8).unwrap()];
        let size = vertices.len();
        let n = mo::encode_vertex_buffer(&mut vertices, size, &raw, 3, 8).unwrap();
        vertices.truncate(n);
        let mut triangles = vec![0u8; mo::encode_index_buffer_bound(3, 3).unwrap()];
        let size = triangles.len();
        let n = mo::encode_index_buffer(&mut triangles, size, &[0u16, 1, 2], 3).unwrap();
        triangles.truncate(n);
        let keys: Vec<u8> = [0f32, 1.0].iter().flat_map(|v| v.to_le_bytes()).collect();
        let moves: Vec<u8> = [1f32, 0.0, 0.0, 1.0, 2.0, 0.0]
            .iter()
            .flat_map(|v| v.to_le_bytes())
            .collect();
        let mut bin = Vec::new();
        let mut put = |bytes: &[u8]| {
            let at = bin.len();
            bin.extend(bytes);
            while !bin.len().is_multiple_of(4) {
                bin.push(0);
            }
            (at, bytes.len())
        };
        let (v, vl) = put(&vertices);
        let (t, tl) = put(&triangles);
        let (k, kl) = put(&keys);
        let (m, ml) = put(&moves);
        let meshopt = |at: usize, len: usize, stride: usize, count: usize, mode: &str| {
            json!({ "buffer": 1, "byteLength": len, "byteStride": stride,
                "extensions": { "EXT_meshopt_compression": {
                    "buffer": 0, "byteOffset": at, "byteLength": len, "byteStride": stride, "count": count,
                    "mode": mode } } })
        };
        let gltf = json!({
            "asset": { "version": "2.0" },
            "scene": 0,
            "scenes": [{ "nodes": [0] }],
            "nodes": [{ "name": "door", "translation": [1, 0, 0], "mesh": 0 }],
            "meshes": [{ "primitives": [{ "attributes": { "POSITION": 0 }, "indices": 1, "material": 0 }] }],
            "materials": [{ "name": "wood", "pbrMetallicRoughness": { "baseColorFactor": [1, 0.5, 0.25, 1] } }],
            "accessors": [
                { "bufferView": 0, "componentType": 5122, "normalized": true, "count": 3, "type": "VEC3" },
                { "bufferView": 1, "componentType": 5123, "count": 3, "type": "SCALAR" },
                { "bufferView": 2, "componentType": 5126, "count": 2, "type": "SCALAR" },
                { "bufferView": 3, "componentType": 5126, "count": 2, "type": "VEC3" },
            ],
            "bufferViews": [
                meshopt(v, vl, 8, 3, "ATTRIBUTES"),
                meshopt(t, tl, 2, 3, "TRIANGLES"),
                { "buffer": 0, "byteOffset": k, "byteLength": kl },
                { "buffer": 0, "byteOffset": m, "byteLength": ml },
            ],
            "buffers": [{ "byteLength": bin.len() }, { "byteLength": 24, "extensions": { "EXT_meshopt_compression": { "fallback": true } } }],
            "animations": [{ "name": "open", "channels": [{ "sampler": 0, "target": { "node": 0, "path": "translation" } }],
                "samplers": [{ "input": 2, "output": 3 }] }],
        });
        let mut text = serde_json::to_vec(&gltf).unwrap();
        while !text.len().is_multiple_of(4) {
            text.push(b' ');
        }
        let mut out = Vec::new();
        out.extend(0x4654_6C67u32.to_le_bytes());
        out.extend(2u32.to_le_bytes());
        out.extend(((12 + 8 + text.len() + 8 + bin.len()) as u32).to_le_bytes());
        out.extend((text.len() as u32).to_le_bytes());
        out.extend(0x4E4F_534Au32.to_le_bytes());
        out.extend(text);
        out.extend((bin.len() as u32).to_le_bytes());
        out.extend(0x004E_4942u32.to_le_bytes());
        out.extend(bin);
        out
    }

    #[test]
    fn a_compressed_file_is_read_into_game_space_at_rest_with_its_clip() {
        let file = read(&glb()).unwrap();
        assert_eq!(file.pieces.len(), 1);
        let piece = &file.pieces[0];
        // glTF's +x is the game's -x (the `__root__`), the node's place baked in, and the triangle turned round
        // with the mirror.
        let p = piece.data.positions.to_vec();
        assert_eq!(p, [-1.0, 0.0, 0.0, -1.0, 1.0, 0.0, -1.0, 0.0, 1.0]);
        assert_eq!(piece.data.indices, [0, 2, 1]);
        assert_eq!(
            (piece.material, piece.material_name.as_str()),
            (Some(0), "wood")
        );
        assert_eq!(piece.nodes, ["door", "__root__"]);
        // Normals computed (the file has none): the triangle's, a unit long.
        let n = piece.data.normals.as_ref().unwrap().to_vec();
        assert!(
            (n[0].abs() - 1.0).abs() < 1e-6 && n[1] == 0.0 && n[2] == 0.0,
            "{n:?}"
        );
        // The node is a moving part; its clip lifts it 2 m in a second, sampled 60 times a second.
        assert_eq!(piece.part, 0);
        assert_eq!(file.parts[0].name, "door");
        assert_eq!(file.parts[0].pivot, [-1.0, 0.0, 0.0]);
        let (name, clip) = &file.clips[0];
        assert_eq!(
            (name.as_str(), clip.duration, clip.tracks.len()),
            ("open", 1.0, 1)
        );
        let poses = &clip.tracks[0].poses;
        assert_eq!(poses.len(), 61 * 16);
        assert_eq!(poses[60 * 16 + 13], 2.0);
        assert_eq!(poses[30 * 16 + 13], 1.0);
        assert_eq!(file.named[0].0, "door");
        // In the static format: snorm16 normal, white without colours.
        let v = vertices(&piece.data, 7);
        assert_eq!(
            (v[1].position, v[1].slot, v[1].colour),
            ([-1.0, 1.0, 0.0], 7, [255; 4])
        );
        assert_eq!(v[0].normal[0].unsigned_abs(), 32767);
    }

    /// `web/tests/containerReload.test.ts`: a file let go of (`ModelFiles`' idle files) and wanted again is
    /// imported and read again, every view with it, and nothing of it is kept anywhere once it is let go of.
    #[test]
    fn a_file_loaded_again_is_opened_again_every_view_with_it() {
        use client_scene::model_files::ModelFiles;
        let mut files = ModelFiles::<HeldFile>::new(0, 3);
        let mut opened = 0;
        let mut read_each = vec![];
        for _ in 0..2 {
            assert!(files.load("/assets/models/living/sofa.glb", true).is_none());
            let (url, _) = files.next_import().unwrap();
            opened += 1;
            let (held, file) = HeldFile::new(glb()).unwrap();
            read_each.push(file);
            files.done(&url, Ok(held));
            let again = files.get(&url).unwrap().read();
            assert_eq!(again.pieces[0].data, read_each[0].pieces[0].data);
            assert_eq!(
                again.clips[0].1.tracks[0].poses,
                read_each[0].clips[0].1.tracks[0].poses
            );
            // Nobody uses it: let go of at the next tick.
            assert_eq!(files.tick(0.0).len(), 1);
        }
        assert_eq!(opened, 2);
        assert_eq!(read_each[1].pieces[0].data, read_each[0].pieces[0].data);
    }

    #[test]
    fn leaves_nothing_in_the_loaders_cache() {
        use client_scene::model_files::ModelFiles;
        let mut files = ModelFiles::<HeldFile>::new(0, 3);
        files.load("/assets/models/kitchen/fridge.glb", true);
        let (url, _) = files.next_import().unwrap();
        let (held, _) = HeldFile::new(glb()).unwrap();
        assert_eq!(held.bytes(), glb().len());
        files.done(&url, Ok(held));
        files.tick(0.0);
        assert!(!files.has(&url) && files.each().count() == 0);
    }

    #[test]
    fn a_file_read_in_a_job_worker_comes_back_as_it_was_read() {
        let file = read(&glb()).unwrap();
        let bytes = read_job(&glb()).unwrap();
        assert_eq!(
            format!("{:?}", LoadedFile::from_bytes(&bytes).unwrap()),
            format!("{file:?}")
        );
        assert!(LoadedFile::from_bytes(&bytes[..bytes.len() - 1]).is_err());
    }

    #[test]
    fn a_file_that_is_not_glb_or_reads_past_its_buffer_is_refused() {
        assert!(read(b"not a model").is_err());
        let mut bytes = glb();
        let len = bytes.len();
        bytes.truncate(len - 8);
        assert!(read(&bytes).is_err());
    }
}
