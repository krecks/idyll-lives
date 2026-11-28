//! The CPU copy of a mesh (RUST-PLAN.md 2.2 "Mega buffers"; `MeshUse` and `gpuOnly` of `web/src/render/pc/meshes.ts`).
//!
//! The rule: a mesh's vertices go into the mega buffers and nothing keeps them, unless its use says so. `Static`
//! (drawn as made: no copy), `Dynamic` (its vertices change later: they are written into the copy and from it to the
//! GPU) or `Read` (as made, but read back: the viewed roof's ridge the birds land on). A model's readers (table tuck,
//! held parts, contact shapes, `objectPoints`, town ghosts) read its file instead, held compressed by
//! `client_scene::model_files` (`model::HeldFile`), so a model's meshes are `Static`.

use crate::device::Gpu;
use crate::gpu::meshes::{Meshes, Reservation, Vertex};
use std::collections::HashMap;

/// How a mesh is used after it is made (`MeshUse`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshUse {
    Static,
    Dynamic,
    Read,
}

/// The copies kept, by mesh id (a mesh of `Meshes`).
#[derive(Default)]
pub struct CpuCopies {
    kept: HashMap<u32, (MeshUse, Vec<Vertex>, Vec<u32>)>,
}

impl CpuCopies {
    /// The mesh added to `meshes` (as `Meshes::add`), its copy kept unless its use is `Static`.
    #[allow(clippy::too_many_arguments)]
    pub fn add(
        &mut self,
        meshes: &mut Meshes,
        gpu: &Gpu,
        region: Option<&mut Reservation>,
        vertices: Vec<Vertex>,
        indices: Vec<u32>,
        used: MeshUse,
        clustered: bool,
        grow: bool,
    ) -> Option<u32> {
        let id = meshes.add(gpu, region, &vertices, &indices, clustered, grow)?;
        if used != MeshUse::Static {
            self.kept.insert(id, (used, vertices, indices));
        }
        Some(id)
    }

    /// A kept mesh's vertices and indices (None for a static one: a reader finds nothing, never wrong ones).
    pub fn read(&self, id: u32) -> Option<(&[Vertex], &[u32])> {
        self.kept.get(&id).map(|(_, v, i)| (&v[..], &i[..]))
    }

    /// A dynamic mesh's vertices changed by `change` in its copy, then written to the GPU. False for any other mesh.
    pub fn write(
        &mut self,
        meshes: &Meshes,
        gpu: &Gpu,
        id: u32,
        change: impl FnOnce(&mut [Vertex]),
    ) -> bool {
        let Some((MeshUse::Dynamic, vertices, _)) = self.kept.get_mut(&id) else {
            return false;
        };
        change(vertices);
        meshes.vertices.write(
            &gpu.queue,
            meshes.row(id).base_vertex,
            bytemuck::cast_slice(vertices),
        );
        true
    }

    /// The mesh removed from `meshes` (as `Meshes::remove`), its copy with it.
    pub fn remove(&mut self, meshes: &mut Meshes, id: u32, region: Option<&mut Reservation>) {
        self.kept.remove(&id);
        meshes.remove(id, region);
    }

    /// Bytes of the copies kept (`__memCensus`' `storage`: the CPU copies of what is on the GPU), dynamic and read.
    pub fn bytes(&self) -> [usize; 2] {
        let mut out = [0; 2];
        for (used, v, i) in self.kept.values() {
            out[(*used == MeshUse::Read) as usize] +=
                std::mem::size_of_val(&v[..]) + std::mem::size_of_val(&i[..]);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    //! `web/tests/meshCpuCopy.test.ts`'s five cases on the mega buffers (the machine's GPU).
    use super::*;
    use crate::device::Hooks;

    fn gpu() -> Option<Gpu> {
        let hooks = Hooks {
            lost: |why| panic!("{why}"),
            error: |error| panic!("{error}"),
            now: || 0.0,
        };
        pollster::block_on(Gpu::new(None, 1, 1, hooks))
            .map_err(|why| eprintln!("skipped: {why}"))
            .ok()
    }

    /// Two triangles, a metre square, lifted 2 m.
    fn quad() -> (Vec<Vertex>, Vec<u32>) {
        let p = [[0., 2., 0.], [1., 2., 0.], [1., 2., 1.], [0., 2., 1.]];
        let v = p.map(|position| Vertex {
            position,
            normal: [0, 32767, 0],
            ..Vertex::default()
        });
        (v.to_vec(), vec![0, 1, 2, 0, 2, 3])
    }

    fn made(gpu: &Gpu, used: MeshUse) -> (Meshes, CpuCopies, u32) {
        let mut meshes = Meshes::new(gpu, 64, 64, 128);
        let mut copies = CpuCopies::default();
        let (v, i) = quad();
        let id = copies
            .add(&mut meshes, gpu, None, v, i, used, false, false)
            .unwrap();
        (meshes, copies, id)
    }

    /// The mesh's vertices as the GPU holds them.
    fn on_gpu(gpu: &Gpu, meshes: &Meshes, id: u32) -> Vec<Vertex> {
        let row = *meshes.row(id);
        let size = u64::from(row.vertex_count) * 32;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(
            &meshes.vertices.buffer,
            u64::from(row.base_vertex) * 32,
            &buffer,
            0,
            size,
        );
        gpu.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        bytemuck::cast_slice(&buffer.slice(..).get_mapped_range().unwrap()).to_vec()
    }

    #[test]
    fn a_static_mesh_lets_it_go_once_uploaded_keeping_its_bounds_and_room() {
        let Some(gpu) = gpu() else { return };
        let (mut meshes, mut copies, id) = made(&gpu, MeshUse::Static);
        assert!(copies.read(id).is_none());
        assert_eq!(copies.bytes(), [0, 0]);
        let row = *meshes.row(id);
        assert_eq!((row.vertex_count, row.index_count), (4, 6));
        // (Its bounds: the box's middle, out a little past the farthest corner.)
        let [x, y, z, r] = row.sphere;
        assert_eq!([x, y, z], [0.5, 2.0, 0.5]);
        assert!(
            r >= 0.5f32.hypot(0.5) && r < 0.5f32.hypot(0.5) * 1.001,
            "{r}"
        );
        assert_eq!(on_gpu(&gpu, &meshes, id), quad().0);
        // (Removed, its room comes back as it went.)
        let used = (meshes.vertices.used(), meshes.indices.used());
        copies.remove(&mut meshes, id, None);
        assert_eq!(
            (meshes.vertices.used(), meshes.indices.used()),
            (used.0 - 4, used.1 - 6)
        );
    }

    #[test]
    fn a_static_mesh_has_nothing_to_upload_again() {
        // (The TS: a device coming back. A lost device is the crash screen here: nothing is kept for it.)
        let Some(gpu) = gpu() else { return };
        let (_meshes, copies, _id) = made(&gpu, MeshUse::Static);
        assert!(copies.kept.is_empty());
    }

    #[test]
    fn a_dynamic_mesh_keeps_it_to_write_its_changed_vertices_into() {
        let Some(gpu) = gpu() else { return };
        let (meshes, mut copies, id) = made(&gpu, MeshUse::Dynamic);
        assert_eq!(copies.bytes(), [4 * 32 + 6 * 4, 0]);
        assert!(copies.write(&meshes, &gpu, id, |v| {
            for v in v {
                v.position[1] += 1.0;
            }
        }));
        assert_eq!(copies.read(id).unwrap().0[0].position[1], 3.0);
        assert_eq!(on_gpu(&gpu, &meshes, id)[0].position[1], 3.0);
    }

    #[test]
    fn a_mesh_read_back_keeps_it() {
        let Some(gpu) = gpu() else { return };
        let (meshes, mut copies, id) = made(&gpu, MeshUse::Read);
        let (v, i) = copies.read(id).unwrap();
        assert_eq!((v, i), (&quad().0[..], &quad().1[..]));
        assert_eq!(copies.bytes(), [0, 4 * 32 + 6 * 4]);
        // (Its vertices are not written again: only a dynamic mesh's are.)
        assert!(!copies.write(&meshes, &gpu, id, |_| {}));
    }

    #[test]
    fn a_mesh_without_room_keeps_nothing() {
        // (The TS: a buffer not uploaded yet keeps it. Here a mesh is on the GPU as it is added, or not added.)
        let Some(gpu) = gpu() else { return };
        let mut meshes = Meshes::new(&gpu, 2, 64, 128);
        let mut copies = CpuCopies::default();
        let (v, i) = quad();
        assert!(
            copies
                .add(&mut meshes, &gpu, None, v, i, MeshUse::Read, false, false)
                .is_none()
        );
        assert_eq!(copies.bytes(), [0, 0]);
    }
}
