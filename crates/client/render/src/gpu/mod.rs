//! The GPU-driven core (RUST-PLAN.md 2.2, R-02): mega buffers with reserved regions (`mega`, `alloc`), the mesh
//! table with merged template meshes and clusters (`meshes`), the instance buffer with merged dirty ranges
//! (`instances`, `table`), the cull as one ordered compute pass over all views (`cull`, `wgsl/cull.wgsl`), the
//! indirect arguments, the batches drawn as indexed draws or by cluster vertex pulling, and the render bundles a
//! region (`draws`). `measure` is the bench's scene on a real mesh set, which the choice between the two draw
//! paths was made from (`render-plan/notes/R-02.md`).
//!
//! A frame: `Core::compute` uploads what changed and runs the frame's one compute pass (the skin's dispatch first,
//! then the cull's five, each over every view); then each view's pass calls `Core::draw` a phase at a time, which
//! executes the bundles of the regions touching the view. Nothing is read back; the CPU never walks draws.

pub mod alloc;
pub mod cull;
pub mod draws;
pub mod instances;
pub mod measure;
pub mod mega;
pub mod meshes;
pub mod table;

use crate::device::Gpu;
use crate::frame::Frame;
use cull::{Cull, Inputs, View};
use draws::{Draws, Issued, Recorder};
use instances::Instances;
use meshes::Meshes;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

/// What the core is made with.
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// Views culled a frame at most (`cull::MAX_VIEWS` at most).
    pub views: u32,
    /// Phases a view's pass draws one after another (`draws`: the opaque draws, then each kind of blended draw).
    pub phases: u32,
    /// Triangles a cluster: 64 or 128.
    pub cluster_tris: u32,
    /// Room to start with (the buffers grow by doubling when asked, behind a cover).
    pub vertices: u32,
    pub indices: u32,
    pub instances: u32,
    /// Draws read their place in the visible list from the indirect arguments' first instance (None: where the
    /// device has `indirect-first-instance`; false: from a uniform at a dynamic offset, the fallback).
    pub first_instance: Option<bool>,
}

pub struct Core {
    pub meshes: Meshes,
    pub instances: Instances,
    pub draws: Draws,
    pub cull: Cull,
    /// The views of the last `compute`.
    views: Vec<View>,
    /// The device has (and the draws use) `indirect-first-instance`.
    pub first_instance: bool,
    /// Bumped by `stale`.
    outside: u32,
}

/// What the cull reads of the other parts.
fn inputs<'a>(meshes: &'a Meshes, instances: &'a Instances, draws: &'a Draws) -> Inputs<'a> {
    let (batch_count, slot_count) = draws.counts();
    Inputs {
        instances: &instances.table.buffer,
        flags: &instances.flags.buffer,
        meshes: &meshes.table.buffer,
        clusters: &meshes.clusters.buffer,
        slots: &draws.slots.buffer,
        batches: &draws.batches.buffer,
        indirect: &draws.indirect.buffer,
        slot_count,
        slot_capacity: draws.slots.capacity(),
        batch_count,
        batch_capacity: draws.batches.capacity(),
        generation: meshes.generation()
            + instances.table.generation
            + instances.flags.generation
            + draws.generation(),
    }
}

impl Core {
    /// The core with a cull of its own pipelines, made here and now (tests, the bench's measure).
    pub fn new(gpu: &Gpu, config: &Config) -> Core {
        Core::with(gpu, config, Cull::new(&gpu.device, config.views))
    }

    /// The core on `cull` (`Cull::with`: the pipelines of the session's set).
    pub fn with(gpu: &Gpu, config: &Config, cull: Cull) -> Core {
        let first_instance = config.first_instance.unwrap_or(true)
            && gpu
                .features
                .contains(wgpu::Features::INDIRECT_FIRST_INSTANCE);
        let mut draws = Draws::new(&gpu.device, config.views, config.phases, first_instance);
        draws.direct = !gpu.indexed_bundles;
        Core {
            meshes: Meshes::new(gpu, config.vertices, config.indices, config.cluster_tris),
            instances: Instances::new(&gpu.device, config.instances),
            draws,
            cull,
            views: Vec::new(),
            first_instance,
            outside: 0,
        }
    }

    /// A buffer the caller's bind groups hold beside the core's own was replaced (the residents' arena, R-06): the
    /// generation moves on, so the bind groups are made and the bundles recorded again.
    pub fn stale(&mut self) {
        self.outside += 1;
    }

    /// Bumped when a buffer is replaced by a larger one: the caller's bind groups are made again, and the bundles
    /// are recorded again by the next `draw`.
    pub fn generation(&self) -> u32 {
        self.meshes.generation()
            + self.instances.table.generation
            + self.draws.generation()
            + self.cull.generation
            + self.outside
    }

    /// GPU bytes held: geometry, and everything else.
    pub fn bytes(&self) -> (u64, u64) {
        (
            self.meshes.bytes(),
            self.meshes.table.bytes()
                + self.meshes.clusters.bytes()
                + self.instances.table.bytes()
                + self.instances.flags.bytes()
                + self.draws.bytes()
                + self.cull.bytes(),
        )
    }

    /// Uploads what changed since the last time (rows of the tables, merged ranges; the slots and batches of the
    /// regions that changed) through `write`, and the views' rows.
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        views: &[View],
        mut write: impl FnMut(&wgpu::Buffer, u64, &[u8]),
    ) {
        for id in self.instances.flips.drain(..) {
            self.draws.shown_changed(id);
        }
        self.draws.wrote(
            self.instances.table.dirty(),
            self.meshes.table.dirty(),
            &self.instances,
        );
        self.draws.rebuild(&self.meshes, &self.instances);
        self.meshes.table.flush(device, &mut write);
        self.meshes.clusters.flush(device, &mut write);
        self.instances.mirror();
        self.instances.flags.flush(device, &mut write);
        self.instances.table.flush(device, &mut write);
        self.draws.flush(device, &mut write);
        self.views.clear();
        self.views.extend_from_slice(views);
        let inputs = inputs(&self.meshes, &self.instances, &self.draws);
        self.cull.prepare(device, &inputs, views, &mut write);
    }

    /// The cull's dispatches into the frame's compute pass (after the skin's).
    pub fn dispatch(&self, pass: &mut wgpu::ComputePass) {
        let inputs = inputs(&self.meshes, &self.instances, &self.draws);
        self.cull.dispatch(pass, &inputs, self.views.len() as u32);
    }

    /// Passes 2 and 3 of the frame: the uploads, then one compute pass with `skin`'s dispatch (the residents'
    /// skinning, R-06) and the cull's dispatches over `views`.
    pub fn compute(
        &mut self,
        frame: &mut Frame,
        views: &[View],
        skin: impl FnOnce(&mut wgpu::ComputePass),
    ) {
        let gpu: &Gpu = frame.gpu;
        self.upload(&gpu.device, views, |buffer, offset, data| {
            frame.write(buffer, offset, data)
        });
        let mut pass = frame.compute("compute");
        skin(&mut pass);
        self.dispatch(&mut pass);
    }

    /// Draws `phase` of view `v` (its place in the last `compute`'s views) into `pass`.
    pub fn draw<R: Recorder>(
        &mut self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass,
        v: usize,
        phase: usize,
        rec: &R,
    ) -> Issued {
        let generation = self.generation();
        let view = self.views[v];
        self.draws
            .draw(device, pass, v, phase, &view, rec, &self.meshes, generation)
    }

    /// The bench's census of view `v` (its place in the last `compute`'s views): `Draws::census`.
    pub fn census(&self, v: usize) -> Vec<[u32; 5]> {
        self.views
            .get(v)
            .map_or_else(Vec::new, |view| self.draws.census(v, view))
    }

    /// Copies of the indirect arguments (and with `lists` the visible lists) as the commands submitted so far
    /// leave them: the bench's counters and the check against the CPU's cull. Not in a player's frame.
    pub fn read(&self, gpu: &Gpu, lists: bool) -> Readback {
        let staging = |source: &wgpu::Buffer| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("readback"),
                size: source.size(),
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let mut encoder = gpu.device.create_command_encoder(&Default::default());
            encoder.copy_buffer_to_buffer(source, 0, &buffer, 0, source.size());
            gpu.queue.submit([encoder.finish()]);
            buffer
        };
        let mut buffers = vec![staging(&self.draws.indirect.buffer)];
        if let (true, Some(visible)) = (lists, &self.cull.visible) {
            buffers.push(staging(visible));
        }
        let ready = Arc::new(AtomicU32::new(0));
        for buffer in &buffers {
            let ready = ready.clone();
            buffer
                .slice(..)
                .map_async(wgpu::MapMode::Read, move |result| {
                    if result.is_ok() {
                        ready.fetch_add(1, Ordering::Release);
                    }
                });
        }
        Readback { buffers, ready }
    }
}

/// Buffers on their way back from the GPU.
pub struct Readback {
    buffers: Vec<wgpu::Buffer>,
    ready: Arc<AtomicU32>,
}

impl Readback {
    /// The indirect arguments and the visible lists (empty when not asked for), once they are back.
    pub fn take(&self) -> Option<(Vec<u32>, Vec<u32>)> {
        if self.ready.load(Ordering::Acquire) as usize != self.buffers.len() {
            return None;
        }
        let words = |buffer: &wgpu::Buffer| {
            let words = buffer
                .slice(..)
                .get_mapped_range()
                .map(|bytes| bytemuck::pod_collect_to_vec(&bytes))
                .unwrap_or_default();
            buffer.unmap();
            words
        };
        let indirect = words(&self.buffers[0]);
        Some((indirect, self.buffers.get(1).map(words).unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::measure::tests::{ball, renderer};
    use super::*;

    /// `bytes` bytes of `buffer` from `offset`, read back.
    fn read(gpu: &Gpu, buffer: &wgpu::Buffer, offset: u64, bytes: u64) -> Vec<u8> {
        let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(buffer, offset, &staging, 0, bytes);
        gpu.queue.submit([encoder.finish()]);
        staging.slice(..).map_async(wgpu::MapMode::Read, |_| {});
        let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
        staging
            .slice(..)
            .get_mapped_range()
            .expect("mapped")
            .to_vec()
    }

    /// The cull run once for `views` outside a frame, and its lists read back.
    fn culled(gpu: &Gpu, core: &mut Core, views: &[View]) -> (Vec<u32>, Vec<u32>) {
        core.upload(&gpu.device, views, |buffer, offset, data| {
            gpu.queue.write_buffer(buffer, offset, data)
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            core.dispatch(&mut pass);
        }
        gpu.queue.submit([encoder.finish()]);
        let read = core.read(gpu, true);
        loop {
            let _ = gpu.device.poll(wgpu::PollType::wait_indefinitely());
            if let Some(back) = read.take() {
                return back;
            }
        }
    }

    #[test]
    fn distance_chooses_the_mesh_of_the_chain_in_each_view() {
        let Some(renderer) = renderer(64, 64) else {
            return;
        };
        let gpu = &renderer.gpu;
        let mut core = Core::new(
            gpu,
            &Config {
                views: 2,
                phases: 1,
                cluster_tris: 64,
                vertices: 4096,
                indices: 16_384,
                instances: 64,
                first_instance: None,
            },
        );
        // Near, far and card: the near one has clusters.
        let mesh = |core: &mut Core, rings, clustered| {
            let (v, i) = ball(rings, 1.0, [255; 4]);
            core.meshes
                .add(gpu, None, &v, &i, clustered, false)
                .expect("room")
        };
        let (near, far, card) = (
            mesh(&mut core, 12, true),
            mesh(&mut core, 6, false),
            mesh(&mut core, 2, false),
        );
        core.meshes.link(near, far, 51.0);
        core.meshes.link(far, card, 121.0);
        // Twenty in a row, 10 m apart, from 5 m on.
        let region = core.draws.add_region([0.0, 0.0, 100.0, 200.0]);
        for k in 0..20 {
            let z = 5.0 + k as f32 * 10.0;
            let rows = [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, z],
            ];
            let id = core.instances.add(instances::InstanceRow::new(
                rows,
                near,
                instances::flags::SHOWN,
            ));
            core.draws.place(region, 0, id);
        }
        // Everything is inside both views; the first measures from the origin and draws indexed batches, the
        // second from 100 m along the row at twice the distances and pulls clusters.
        let mut all = [0f32; 16];
        (all[0], all[5], all[10], all[15]) = (1e-3, 1e-3, 1e-3, 1.0);
        all[14] = 0.5;
        let mut second = View::new(&all, [0.0, 0.0, 100.0], 0, 0, cull::view::CLUSTERS);
        second.lod[3] = 2.0;
        let views = [View::new(&all, [0.0; 3], 0, 0, 0), second];
        let (indirect, visible) = culled(gpu, &mut core, &views);
        // The GPU's lists are the CPU's.
        let reference = cull::reference(
            &views,
            &core.draws.slots.rows,
            &core.draws.batches.rows,
            &core.instances.table.rows,
            &core.meshes.table.rows,
            &core.meshes.clusters.rows,
        );
        let (slots, batches) = (core.draws.slots.capacity(), core.draws.batches.capacity());
        let equal = cull::compare(
            &reference,
            &core.draws.batches.rows,
            &visible,
            &indirect,
            slots,
            batches,
        );
        assert_eq!(equal, Ok(0));
        // What each batch of each view holds.
        let list = core.draws.batch_list();
        let seen = |v: usize, mesh: u32| -> Vec<u32> {
            let b = list
                .iter()
                .position(|b| b.is_some_and(|b| b.mesh == mesh))
                .expect("a batch");
            let count = indirect[(v * batches as usize + b) * 5 + 1] as usize;
            let first = v * slots as usize + core.draws.batches.rows[b].first_slot as usize;
            visible[first..first + count].to_vec()
        };
        // From the origin: 5 to 45 m near, 55 to 115 m far, the rest cards, each in order.
        assert_eq!(seen(0, near), [0, 1, 2, 3, 4]);
        assert_eq!(seen(0, far), [5, 6, 7, 8, 9, 10, 11]);
        assert_eq!(seen(0, card), (12..20).collect::<Vec<_>>());
        // From the middle at twice the distances: near within 25.5 m (as clusters, so no indexed near batch), far
        // within 60.5 m, cards beyond.
        assert_eq!(seen(1, near), [] as [u32; 0]);
        assert_eq!(seen(1, far), [4, 5, 6, 13, 14, 15]);
        assert_eq!(seen(1, card), [0, 1, 2, 3, 16, 17, 18, 19]);
        let pulled = seen(1, meshes::NONE);
        let clusters = core.meshes.row(near).cluster_count as usize;
        assert_eq!(
            pulled.len(),
            6 * clusters,
            "instances 7 to 12, every cluster"
        );
        let slot = |s: u32| core.draws.slots.rows[s as usize];
        assert!(pulled.iter().all(|s| (7..=12).contains(&slot(*s).instance)));
        assert!(pulled.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn a_region_keeps_its_room_and_the_buffers_grow_only_when_asked() {
        let Some(renderer) = renderer(64, 64) else {
            return;
        };
        let gpu = &renderer.gpu;
        let mut meshes = Meshes::new(gpu, 4000, 12_000, 64);
        // 81 vertices, 128 triangles.
        let (v, i) = ball(8, 1.0, [255; 4]);
        let mut lot = meshes.reserve(1000, 4000).expect("room for the lot");
        let a = meshes
            .add(gpu, Some(&mut lot), &v, &i, true, false)
            .expect("in the lot's room");
        let b = meshes
            .add(gpu, None, &v, &i, false, false)
            .expect("in the shared room");
        assert!(meshes.row(a).base_vertex < 1000 && meshes.row(a).first_index < 4000);
        assert!(meshes.row(b).base_vertex >= 1000 && meshes.row(b).first_index >= 4000);
        assert_eq!(
            (meshes.row(a).cluster_count, meshes.row(b).cluster_count),
            (2, 0)
        );
        // A mesh taken out of the lot leaves its room to the lot's next one.
        let at = meshes.row(a).base_vertex;
        meshes.remove(a, Some(&mut lot));
        let c = meshes
            .add(gpu, Some(&mut lot), &v, &i, true, false)
            .expect("in the lot's room");
        assert_eq!((c, meshes.row(c).base_vertex), (a, at));
        // No room: nothing is added and nothing is lost, unless the buffers may grow (behind a cover).
        let (big_v, big_i) = ball(40, 1.0, [9; 4]);
        let used = (meshes.vertices.used(), meshes.indices.used());
        assert_eq!(meshes.add(gpu, None, &big_v, &big_i, false, false), None);
        assert_eq!((meshes.vertices.used(), meshes.indices.used()), used);
        let generation = meshes.generation();
        let d = meshes
            .add(gpu, None, &big_v, &big_i, false, true)
            .expect("grown");
        assert!(
            meshes.generation() > generation,
            "bind groups and bundles are stale"
        );
        assert!(meshes.indices.size() >= 24_000 && meshes.row(d).index_count == 9600);
        // What was there is in the new buffer too.
        let row = *meshes.row(b);
        let first = u64::from(row.first_index) * 4;
        let back = read(gpu, &meshes.indices.buffer, first, i.len() as u64 * 4);
        assert_eq!(back, bytemuck::cast_slice::<u32, u8>(&i));
        let back = read(
            gpu,
            &meshes.vertices.buffer,
            u64::from(row.base_vertex) * 32,
            v.len() as u64 * 32,
        );
        assert_eq!(back, bytemuck::cast_slice::<meshes::Vertex, u8>(&v));
    }
}
