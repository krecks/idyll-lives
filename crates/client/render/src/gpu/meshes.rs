//! The meshes (RUST-PLAN.md 2.2 "Mega buffers", "Mesh table", "Draws" 1 and 2): every static mesh's vertices in
//! one vertex buffer of the 32-byte format and its indices in one `u32` index buffer, a table row a mesh (bounds
//! sphere, index range, base vertex, the next mesh of its LOD chain), and for a mesh drawn by cluster pulling a
//! row a cluster (a run of `cluster_tris` triangles of its index range: bounds sphere and normal cone).
//!
//! A template's meshes are merged into one mesh with a material slot a vertex (`merge`): one batch a template a
//! pipeline.
//!
//! Winding: game space is left-handed, and a triangle's front is the side its vertices run counter-clockwise on
//! (as every mesh of the TS client has them): its front normal is `(c - a) × (b - a)`. Pipelines take
//! `FrontFace::Ccw`.

use super::alloc::Alloc;
use super::mega::{Mega, Reserved};
use super::table::Table;
use crate::device::Gpu;
use bytemuck::{Pod, Zeroable};

/// No mesh, no cluster, no instance.
pub const NONE: u32 = u32::MAX;

/// The triangles from which an opaque static mesh is given clusters (`Meshes::add`'s `clustered`), as measured on
/// the village's mesh set (`render-plan/notes/R-02.md`). A mesh this large is one of its kind (the set's 97 have
/// 124 copies between them): an indexed batch of it is a draw for one copy that draws all of it, while its
/// clusters are culled one by one. A smaller mesh is drawn many times by one instanced batch (40 copies on
/// average), and pulled it would cost three vertex shader runs a triangle with little culled.
pub const PULL_FROM: u32 = 4096;
/// Triangles a cluster, by the same measure (as fast as 64 with fewer slots; 256 draws more).
pub const CLUSTER_TRIS: u32 = 128;

/// The static vertex, 32 bytes: position, normal (snorm16) with the material slot, colour (unorm8), uv.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [i16; 3],
    /// The row of the material table this vertex is shaded by (a merged template's meshes keep theirs).
    pub slot: u16,
    pub colour: [u8; 4],
    pub uv: [f32; 2],
}

impl Vertex {
    /// The indexed path's vertex buffer layout: position, normal (xyz of four snorm16), the slot (w of the same
    /// four as uint16), colour, uv.
    pub const ATTRIBUTES: [wgpu::VertexAttribute; 5] = [
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Snorm16x4,
            offset: 12,
            shader_location: 1,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Uint16x4,
            offset: 12,
            shader_location: 2,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Unorm8x4,
            offset: 20,
            shader_location: 3,
        },
        wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x2,
            offset: 24,
            shader_location: 4,
        },
    ];
}

/// A mesh's row of the mesh table (48 bytes; `Mesh` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct MeshRow {
    /// Bounds: centre and radius, model space.
    pub sphere: [f32; 4],
    pub first_index: u32,
    pub index_count: u32,
    pub base_vertex: u32,
    pub vertex_count: u32,
    /// Its clusters' rows (none: `cluster_count` 0, drawn only as an indexed batch).
    pub first_cluster: u32,
    pub cluster_count: u32,
    /// The next mesh of the LOD chain (near → far → card), drawn from `far_at` metres on; `NONE`: the last.
    pub far: u32,
    pub far_at: f32,
}

/// A cluster's row (32 bytes): bounds sphere, and the cone its triangles' normals lie in (axis, and the cutoff
/// of the back-face test; 2: no cone, never culled by it).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct ClusterRow {
    pub sphere: [f32; 4],
    pub cone: [f32; 4],
}

/// A region's reserved room in the vertex and the index buffer.
pub struct Reservation {
    vertices: Reserved,
    indices: Reserved,
}

pub struct Meshes {
    pub vertices: Mega,
    /// The wall-cut stream (u8 × 4 a vertex, H-03's `cutaway.wgsl`): beside `vertices`, the same size and offsets,
    /// bound as the second vertex buffer; only house meshes write theirs (`set_cuts`).
    pub cuts: Mega,
    pub indices: Mega,
    pub table: Table<MeshRow>,
    pub clusters: Table<ClusterRow>,
    /// Triangles a cluster (64 or 128): the cluster path's one draw has three times as many vertices.
    pub cluster_tris: u32,
    cluster_rows: Alloc,
    free: Vec<u32>,
    /// The meshes that are a run of another's triangles (`add_run`): `remove` gives no room back for them.
    runs: std::collections::HashSet<u32>,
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

/// The sphere round `points`: the middle of their box, out to the farthest.
pub fn sphere(points: impl Iterator<Item = [f32; 3]> + Clone) -> [f32; 4] {
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for p in points.clone() {
        for k in 0..3 {
            lo[k] = lo[k].min(p[k]);
            hi[k] = hi[k].max(p[k]);
        }
    }
    if lo[0] > hi[0] {
        return [0.0; 4];
    }
    let c = [
        (lo[0] + hi[0]) * 0.5,
        (lo[1] + hi[1]) * 0.5,
        (lo[2] + hi[2]) * 0.5,
    ];
    let r2 = points.fold(0f32, |r2, p| r2.max(dot(sub(p, c), sub(p, c))));
    // (A hair more than the farthest point: rounding never leaves one outside.)
    [c[0], c[1], c[2], r2.sqrt() * 1.0001 + 1e-6]
}

/// The clusters of a mesh: its triangles in index order, `size` at a time.
// shortcut: the triangles are taken in the file's order (meshopt's cache order, near in space but not sorted),
// sort them by place before cutting if the cluster cull's hit rate matters (the indexed path shares the order).
pub fn clusters(vertices: &[Vertex], indices: &[u32], size: u32) -> Vec<ClusterRow> {
    indices
        .chunks(size as usize * 3)
        .map(|run| {
            let at = |i: u32| vertices[i as usize].position;
            let sphere = sphere(run.iter().map(|i| at(*i)));
            // The cone: the mean of the triangles' normals, and how far the farthest one leans from it.
            let normals: Vec<[f32; 3]> = run
                .as_chunks::<3>()
                .0
                .iter()
                .filter_map(|t| {
                    // (The front normal: see the winding note above.)
                    let n = cross(sub(at(t[2]), at(t[0])), sub(at(t[1]), at(t[0])));
                    let len = dot(n, n).sqrt();
                    (len > 0.0).then(|| [n[0] / len, n[1] / len, n[2] / len])
                })
                .collect();
            let sum = normals
                .iter()
                .fold([0f32; 3], |s, n| [s[0] + n[0], s[1] + n[1], s[2] + n[2]]);
            let len = dot(sum, sum).sqrt();
            let mut cone = [0.0, 0.0, 0.0, 2.0];
            if len > 1e-6 {
                let axis = [sum[0] / len, sum[1] / len, sum[2] / len];
                let least = normals.iter().fold(1f32, |m, n| m.min(dot(axis, *n)));
                // (A cone wider than about 84° either way culls nothing worth the test.)
                if least > 0.1 {
                    cone = [axis[0], axis[1], axis[2], (1.0 - least * least).sqrt()];
                }
            }
            ClusterRow { sphere, cone }
        })
        .collect()
}

/// A template's meshes as one: the parts' vertices one after another, each with its material slot, and their
/// indices moved to match.
pub fn merge(parts: &[(&[Vertex], &[u32], u16)]) -> (Vec<Vertex>, Vec<u32>) {
    let mut vertices = Vec::with_capacity(parts.iter().map(|p| p.0.len()).sum());
    let mut indices = Vec::with_capacity(parts.iter().map(|p| p.1.len()).sum());
    for (part, part_indices, slot) in parts {
        let base = vertices.len() as u32;
        vertices.extend(part.iter().map(|v| Vertex { slot: *slot, ..*v }));
        indices.extend(part_indices.iter().map(|i| base + i));
    }
    (vertices, indices)
}

impl Meshes {
    /// Room for `vertices` vertices and `indices` indices to start with; clusters of `cluster_tris` triangles.
    pub fn new(gpu: &Gpu, vertices: u32, indices: u32, cluster_tris: u32) -> Meshes {
        Meshes {
            vertices: Mega::new(
                gpu,
                "vertices",
                std::mem::size_of::<Vertex>() as u64,
                vertices,
                wgpu::BufferUsages::VERTEX,
            ),
            cuts: Mega::new(gpu, "wall cuts", 4, vertices, wgpu::BufferUsages::VERTEX),
            indices: Mega::new(gpu, "indices", 4, indices, wgpu::BufferUsages::INDEX),
            table: Table::new(&gpu.device, "meshes", 256, wgpu::BufferUsages::empty()),
            clusters: Table::new(&gpu.device, "clusters", 1024, wgpu::BufferUsages::empty()),
            cluster_tris: cluster_tris.max(1),
            cluster_rows: Alloc::new(0),
            free: Vec::new(),
            runs: std::collections::HashSet::new(),
        }
    }

    /// A region's room, kept for it: None when the buffers have not that much in a row (`grow` them first).
    pub fn reserve(&mut self, vertices: u32, indices: u32) -> Option<Reservation> {
        let v = self.vertices.reserve(vertices)?;
        match self.indices.reserve(indices) {
            Some(i) => Some(Reservation {
                vertices: v,
                indices: i,
            }),
            None => {
                self.vertices.release(v);
                None
            }
        }
    }

    /// A mesh added: in `region`'s room while it has some, else in the shared room; `clustered`: it can be drawn
    /// by cluster pulling too. None when there is no room and `grow` is off (in play: grow behind a cover).
    pub fn add(
        &mut self,
        gpu: &Gpu,
        region: Option<&mut Reservation>,
        vertices: &[Vertex],
        indices: &[u32],
        clustered: bool,
        grow: bool,
    ) -> Option<u32> {
        let (nv, ni) = (vertices.len() as u32, indices.len() as u32);
        let mut placed = None;
        if let Some(region) = region
            && let Some(v) = region.vertices.alloc(nv)
        {
            match region.indices.alloc(ni) {
                Some(i) => placed = Some((v, i)),
                None => region.vertices.free(v, nv),
            }
        }
        let (base_vertex, first_index) = match placed {
            Some(at) => at,
            None => {
                let v = match self.vertices.alloc(nv) {
                    Some(v) => v,
                    None if grow && self.vertices.grow(gpu, nv) => self.vertices.alloc(nv)?,
                    None => return None,
                };
                let i = match self.indices.alloc(ni) {
                    Some(i) => Some(i),
                    None if grow && self.indices.grow(gpu, ni) => self.indices.alloc(ni),
                    None => None,
                };
                let Some(i) = i else {
                    self.vertices.free(v, nv);
                    return None;
                };
                (v, i)
            }
        };
        self.vertices
            .write(&gpu.queue, base_vertex, bytemuck::cast_slice(vertices));
        self.fit_cuts(gpu);
        self.indices
            .write(&gpu.queue, first_index, bytemuck::cast_slice(indices));
        let (mut first_cluster, mut cluster_count) = (0, 0);
        if clustered && ni >= 3 {
            let rows = clusters(vertices, indices, self.cluster_tris);
            cluster_count = rows.len() as u32;
            first_cluster = match self.cluster_rows.alloc(cluster_count) {
                Some(at) => at,
                None => {
                    let size = (self.cluster_rows.size() + cluster_count).next_power_of_two();
                    self.cluster_rows.grow(size);
                    self.cluster_rows.alloc(cluster_count)?
                }
            };
            if self.clusters.len() < first_cluster + cluster_count {
                self.clusters.resize(first_cluster + cluster_count);
            }
            self.clusters.rows[first_cluster as usize..][..rows.len()].copy_from_slice(&rows);
            self.clusters
                .mark(first_cluster..first_cluster + cluster_count);
        }
        let row = MeshRow {
            sphere: sphere(indices.iter().map(|i| vertices[*i as usize].position)),
            first_index,
            index_count: ni,
            base_vertex,
            vertex_count: nv,
            first_cluster,
            cluster_count,
            far: NONE,
            far_at: 0.0,
        };
        Some(match self.free.pop() {
            Some(id) => {
                self.table.set(id, row);
                id
            }
            None => self.table.push(row),
        })
    }

    /// A mesh whose vertices are not in the vertex buffer (the residents' skinned arena, R-06): only its indices are
    /// added, drawn with `base_vertex` (what a `vertex=none` pipeline's `vertex_index` starts from) and culled by
    /// `sphere`. None when the index buffer is full and `grow` is off.
    pub fn add_pulled(
        &mut self,
        gpu: &Gpu,
        indices: &[u32],
        base_vertex: u32,
        sphere: [f32; 4],
        grow: bool,
    ) -> Option<u32> {
        let ni = indices.len() as u32;
        let first_index = match self.indices.alloc(ni) {
            Some(i) => i,
            None if grow && self.indices.grow(gpu, ni) => self.indices.alloc(ni)?,
            None => return None,
        };
        self.indices
            .write(&gpu.queue, first_index, bytemuck::cast_slice(indices));
        // (No vertices of its own: `remove` frees none.)
        let row = MeshRow {
            sphere,
            first_index,
            index_count: ni,
            base_vertex,
            far: NONE,
            ..MeshRow::default()
        };
        Some(match self.free.pop() {
            Some(id) => {
                self.table.set(id, row);
                id
            }
            None => self.table.push(row),
        })
    }

    /// A mesh that is a run of mesh `of`'s triangles (`count` of its indices from its `first` on), bounded by
    /// `sphere`: one square of a street group's mesh, culled on its own and drawn from `of`'s own vertices and
    /// indices, with no room of its own. It goes when `of` does, or before.
    pub fn add_run(&mut self, of: u32, first: u32, count: u32, sphere: [f32; 4]) -> u32 {
        let whole = self.table.rows[of as usize];
        assert!(first + count <= whole.index_count, "a run of the mesh");
        let row = MeshRow {
            sphere,
            first_index: whole.first_index + first,
            index_count: count,
            base_vertex: whole.base_vertex,
            far: NONE,
            ..MeshRow::default()
        };
        let id = match self.free.pop() {
            Some(id) => {
                self.table.set(id, row);
                id
            }
            None => self.table.push(row),
        };
        self.runs.insert(id);
        id
    }

    /// The mesh's room given back (`region`: the one it was added with, when its room came from there).
    pub fn remove(&mut self, id: u32, region: Option<&mut Reservation>) {
        let row = std::mem::take(self.table.edit(id));
        if self.runs.remove(&id) {
            self.free.push(id);
            return;
        }
        match region {
            Some(region) if region.vertices.contains(row.base_vertex) => {
                region.vertices.free(row.base_vertex, row.vertex_count);
                region.indices.free(row.first_index, row.index_count);
            }
            _ => {
                self.vertices.free(row.base_vertex, row.vertex_count);
                self.indices.free(row.first_index, row.index_count);
            }
        }
        self.cluster_rows.free(row.first_cluster, row.cluster_count);
        self.free.push(id);
    }

    /// From `far_at` metres on, `far` is drawn in `near`'s place (a far version, then a card: two links at most).
    pub fn link(&mut self, near: u32, far: u32, far_at: f32) {
        let row = self.table.edit(near);
        (row.far, row.far_at) = (far, far_at);
    }

    /// The cut stream as large as the vertices.
    fn fit_cuts(&mut self, gpu: &Gpu) {
        while self.cuts.size() < self.vertices.size()
            && self.cuts.grow(gpu, self.vertices.size() - self.cuts.size())
        {}
    }

    /// Mesh `id`'s wall-cut stream (one a vertex: mask A, kind, mask B, sink in mm).
    pub fn set_cuts(&mut self, gpu: &Gpu, id: u32, cuts: &[[u8; 4]]) {
        let row = self.table.rows[id as usize];
        assert_eq!(cuts.len() as u32, row.vertex_count, "a cut a vertex");
        self.fit_cuts(gpu);
        self.cuts
            .write(&gpu.queue, row.base_vertex, bytemuck::cast_slice(cuts));
    }

    /// Vertices written again in place, from vertex `at` of the buffer (a mesh's own range: `row`'s `base_vertex` on).
    pub fn write_vertices(&self, queue: &wgpu::Queue, at: u32, vertices: &[Vertex]) {
        self.vertices
            .write(queue, at, bytemuck::cast_slice(vertices));
    }

    pub fn row(&self, id: u32) -> &MeshRow {
        &self.table.rows[id as usize]
    }

    /// Bumped when one of the four buffers is replaced: bind groups and bundles are made again.
    pub fn generation(&self) -> u32 {
        self.vertices.generation
            + self.cuts.generation
            + self.indices.generation
            + self.table.generation
            + self.clusters.generation
    }

    /// Geometry bytes held on the GPU (`RenderStats.vram.geom`).
    pub fn bytes(&self) -> u64 {
        self.vertices.bytes() + self.cuts.bytes() + self.indices.bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vertex(x: f32, y: f32, z: f32) -> Vertex {
        Vertex {
            position: [x, y, z],
            normal: [0, 32767, 0],
            colour: [255; 4],
            ..Vertex::default()
        }
    }

    #[test]
    fn vertex_is_32_bytes_and_rows_match_the_wgsl() {
        assert_eq!(std::mem::size_of::<Vertex>(), 32);
        assert_eq!(std::mem::size_of::<MeshRow>(), 48);
        assert_eq!(std::mem::size_of::<ClusterRow>(), 32);
    }

    #[test]
    fn a_run_draws_its_meshs_own_triangles_and_frees_nothing() {
        let hooks = crate::device::Hooks {
            lost: |_| {},
            error: |e| panic!("{e}"),
            now: || 0.0,
        };
        let Ok(gpu) = pollster::block_on(Gpu::new(None, 64, 64, hooks)) else {
            eprintln!("no GPU here: skipped");
            return;
        };
        let mut meshes = Meshes::new(&gpu, 64, 64, 128);
        let v: Vec<Vertex> = (0..6).map(|i| vertex(i as f32, 0.0, 0.0)).collect();
        let whole = meshes
            .add(&gpu, None, &v, &[0, 1, 2, 3, 4, 5], false, false)
            .expect("room");
        let run = meshes.add_run(whole, 3, 3, [4.0, 0.0, 0.0, 1.0]);
        let (w, r) = (*meshes.row(whole), *meshes.row(run));
        assert_eq!(
            (r.first_index, r.index_count, r.base_vertex),
            (w.first_index + 3, 3, w.base_vertex)
        );
        // (Gone, its row is the next mesh's; the whole mesh's room is still its own.)
        meshes.remove(run, None);
        let next = meshes
            .add(&gpu, None, &v, &[0, 1, 2], false, false)
            .expect("room");
        assert_eq!(next, run);
        assert_ne!(meshes.row(next).first_index, w.first_index);
        assert_ne!(meshes.row(next).base_vertex, w.base_vertex);
    }

    #[test]
    fn merged_meshes_keep_their_slots_and_triangles() {
        let a = [vertex(0., 0., 0.), vertex(1., 0., 0.), vertex(0., 0., 1.)];
        let b = [vertex(5., 0., 0.), vertex(6., 0., 0.), vertex(5., 0., 1.)];
        let (v, i) = merge(&[(&a, &[0, 1, 2], 3), (&b, &[2, 1, 0], 9)]);
        assert_eq!(i, [0, 1, 2, 5, 4, 3]);
        assert_eq!(
            v.iter().map(|v| v.slot).collect::<Vec<_>>(),
            [3, 3, 3, 9, 9, 9]
        );
        assert_eq!(v[4].position, [6., 0., 0.]);
    }

    #[test]
    fn clusters_cut_the_index_order_and_bound_their_triangles() {
        // Five triangles on the ground with their fronts down, two a cluster.
        let mut vertices = vec![];
        let mut indices = vec![];
        for t in 0..5u32 {
            let x = t as f32 * 2.0;
            vertices.extend([vertex(x, 0., 0.), vertex(x, 0., 1.), vertex(x + 1., 0., 0.)]);
            indices.extend([t * 3, t * 3 + 1, t * 3 + 2]);
        }
        let rows = clusters(&vertices, &indices, 2);
        assert_eq!(rows.len(), 3);
        for (k, row) in rows.iter().enumerate() {
            let [x, y, z, r] = row.sphere;
            for i in indices.chunks(6).nth(k).unwrap() {
                let p = vertices[*i as usize].position;
                assert!(dot(sub(p, [x, y, z]), sub(p, [x, y, z])).sqrt() <= r);
            }
            // All front normals are -y: a cone of no width.
            assert!((row.cone[1] + 1.0).abs() < 1e-6 && row.cone[3].abs() < 1e-3);
        }
        // Two triangles facing opposite ways: no cone.
        let flat = [vertex(0., 0., 0.), vertex(0., 0., 1.), vertex(1., 0., 0.)];
        assert_eq!(clusters(&flat, &[0, 1, 2, 0, 2, 1], 2)[0].cone[3], 2.0);
    }
}
