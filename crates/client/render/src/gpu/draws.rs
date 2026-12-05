//! The draws (RUST-PLAN.md 2.2 "Culling", "Draws", "First instance"): which instance is drawn by which batch, the
//! indirect arguments of every view, and the render bundles.
//!
//! A **batch** is one (pipeline, mesh) pair of a region, drawn by one `drawIndexedIndirect`; or, for the meshes
//! that have clusters, one pipeline's clusters of the whole world, drawn by one `drawIndirect` whose vertex shader
//! pulls index and vertex from the storage buffers. A batch owns a row of **slots**: its instances (or its
//! (instance, cluster) pairs) in instance order. The cull writes the seen ones into the same slice of each view's
//! visible list and their count into the view's indirect arguments.
//!
//! A **region** (a lot, a street group, a land ring) has its batches and slots in ranges of its own with some room
//! to spare, so a thing added or taken away rewrites only its region's rows. A region's batches are recorded into
//! one render bundle a view and phase; the CPU executes the bundles of the regions that touch the view. A bundle is
//! recorded again only when its region's batch list changes (or a buffer it holds is replaced), or when what it draws
//! of the region is no longer what the view can see of it.
//!
//! A bundle holds only the batches whose **bounds** (the box and the sphere round their shown instances, kept on the
//! CPU) lie in the view or within `MARGIN` of it: the cull on the GPU can empty a batch but not take its command
//! away, and a region as wide as a street's group or the land has most of its batches outside any one view. The
//! bundle is recorded again when a batch outside it comes into the view, or once enough of its batches have left
//! (`Bundle::look`); it is looked at only once the view's planes have moved as far over its region as the nearest
//! batch left out lay outside them (`shift`). (A mesh's levels are a batch each, with a slot an instance: no mesh of
//! the game has levels, so their bounds are not told apart; FIX-P3-H's did, and cut nothing.)
//!
//! A **phase** is a step of a pass' fixed order (the opaque draws; then each kind of blended draw): a view's pass
//! draws its phases one after another, every region's bundle of one phase before any of the next.

use super::alloc::Alloc;
use super::cull::{View, view};
use super::instances::{Instances, flags};
use super::meshes::{Meshes, NONE};
use super::table::Table;
use bytemuck::{Pod, Zeroable};
use std::num::NonZeroU64;

/// A slot's row (`Slot` in the WGSL): an instance drawn as `mesh` (one level of its LOD chain) by `batch`; for a
/// cluster batch, one of that mesh's clusters.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Pod, Zeroable)]
pub struct SlotRow {
    pub instance: u32,
    pub mesh: u32,
    pub cluster: u32,
    pub batch: u32,
}

impl SlotRow {
    /// Room to spare in a region's range: never seen.
    pub const EMPTY: SlotRow = SlotRow {
        instance: NONE,
        mesh: NONE,
        cluster: NONE,
        batch: 0,
    };
}

/// A batch's row (`Batch` in the WGSL): its slots.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Pod, Zeroable)]
pub struct BatchRow {
    pub first_slot: u32,
    pub slot_count: u32,
    pub pad: [u32; 2],
}

/// How a batch is drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Path {
    /// `drawIndexedIndirect` of the mesh's index range, from the vertex buffer.
    Indexed,
    /// `drawIndirect` of three vertices a triangle of a cluster, pulled from the storage buffers.
    Clusters,
}

/// A batch as the CPU knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Batch {
    /// The caller's pipeline key (`Recorder::pipeline`).
    pub pipeline: u32,
    /// The mesh; `NONE`: the pipeline's clusters.
    pub mesh: u32,
    /// Its mesh has clusters: a view that pulls clusters leaves the indexed batch out.
    pub clustered: bool,
    /// Flags some instance of it has, and flags they all have: a view none of them can be in leaves it out.
    pub any: u32,
    pub all: u32,
}

/// The attachments of a view's pass, for its bundles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub colour: Option<wgpu::TextureFormat>,
    pub depth: Option<wgpu::TextureFormat>,
    pub samples: u32,
}

/// What recording a bundle needs from the passes' owner.
pub trait Recorder {
    fn target(&self, view: usize) -> Target;
    /// The pipeline batches with key `pipeline` are drawn by in `view`'s `phase` (None: not drawn there).
    fn pipeline(
        &self,
        view: usize,
        phase: usize,
        pipeline: u32,
        path: Path,
    ) -> Option<&wgpu::RenderPipeline>;
    /// Sets the view's bind groups (group 0 at least) in a new bundle of `phase` (or the pass: `Draws::direct`).
    fn bind<'a>(&'a self, view: usize, phase: usize, path: Path, bundle: &mut dyn Encoder<'a>);
}

/// What a region's commands go into: its render bundle, or the pass itself (`Draws::direct`).
pub trait Encoder<'a> {
    fn set_bind_group(&mut self, index: u32, group: &'a wgpu::BindGroup, offsets: &[u32]);
    fn set_pipeline(&mut self, pipeline: &'a wgpu::RenderPipeline);
    fn set_vertex_buffer(&mut self, slot: u32, slice: wgpu::BufferSlice<'a>);
    fn set_index_buffer(&mut self, slice: wgpu::BufferSlice<'a>, format: wgpu::IndexFormat);
    fn draw_indexed_indirect(&mut self, buffer: &'a wgpu::Buffer, offset: u64);
    fn draw_indirect(&mut self, buffer: &'a wgpu::Buffer, offset: u64);
}

macro_rules! encoder {
    ($t:ty) => {
        impl<'a> Encoder<'a> for $t {
            fn set_bind_group(&mut self, index: u32, group: &'a wgpu::BindGroup, offsets: &[u32]) {
                self.set_bind_group(index, group, offsets);
            }
            fn set_pipeline(&mut self, pipeline: &'a wgpu::RenderPipeline) {
                self.set_pipeline(pipeline);
            }
            fn set_vertex_buffer(&mut self, slot: u32, slice: wgpu::BufferSlice<'a>) {
                self.set_vertex_buffer(slot, slice);
            }
            fn set_index_buffer(
                &mut self,
                slice: wgpu::BufferSlice<'a>,
                format: wgpu::IndexFormat,
            ) {
                self.set_index_buffer(slice, format);
            }
            fn draw_indexed_indirect(&mut self, buffer: &'a wgpu::Buffer, offset: u64) {
                self.draw_indexed_indirect(buffer, offset);
            }
            fn draw_indirect(&mut self, buffer: &'a wgpu::Buffer, offset: u64) {
                self.draw_indirect(buffer, offset);
            }
        }
    };
}
encoder!(wgpu::RenderBundleEncoder<'a>);
encoder!(wgpu::RenderPass<'_>);

/// A recorded bundle, and what it was recorded for.
struct Bundle {
    /// None: the region draws nothing in the view, or (`direct`) its rows are drawn into the pass each time.
    bundle: Option<wgpu::RenderBundle>,
    direct: bool,
    draws: u32,
    key: (u32, u32, u32, u32, u32),
    /// The region's batches it draws (their place in the region's list, ascending).
    rows: Vec<u32>,
    /// Every batch of the region the view and phase could draw (ascending; empty where the batches are not bounded):
    /// `rows` are those of them near the view when it was recorded.
    could: Vec<u32>,
    /// What it was last looked at for: the view's planes, and the region's bounds (`Region::bounded_times`). A still
    /// view of a still region is not looked at again.
    fits: Fits,
    /// How far (m) outside the view the nearest batch left out lay then (`LOOK` at most): planes that have moved
    /// less than this over the region since (`shift`) have taken none of them in.
    slack: f32,
}

type Fits = ([[f32; 4]; 6], u32);

/// A batch's bounds: the box round its shown instances' spheres (its least and its greatest corner; nothing when the
/// least is past the greatest), and a sphere round them (one instance's own: the cull's very test). What lies in
/// both is all the batch can draw.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub corners: [[f32; 3]; 2],
    pub sphere: [f32; 4],
}

const NOTHING: Bounds = Bounds {
    corners: [[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]],
    sphere: [0.0, 0.0, 0.0, -1.0],
};

impl Bounds {
    /// With an instance taken in: its sphere `c`, `radius`.
    fn add(&mut self, c: [f32; 3], radius: f32) {
        let [sx, sy, sz, sr] = self.sphere;
        if sr < 0.0 {
            self.sphere = [c[0], c[1], c[2], radius];
        } else {
            // The least sphere round both.
            let d = [c[0] - sx, c[1] - sy, c[2] - sz];
            let far = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
            if far + radius > sr {
                if far + sr <= radius {
                    self.sphere = [c[0], c[1], c[2], radius];
                } else {
                    let r = (far + sr + radius) / 2.0;
                    let t = (r - sr) / far;
                    self.sphere = [sx + d[0] * t, sy + d[1] * t, sz + d[2] * t, r];
                }
            }
        }
        for k in 0..3 {
            self.corners[0][k] = self.corners[0][k].min(c[k] - radius);
            self.corners[1][k] = self.corners[1][k].max(c[k] + radius);
        }
    }

    /// How far inside `view` the bounds reach (m; below 0: that far outside it; nothing: endlessly far out).
    fn reach(&self, view: &View) -> f32 {
        view.reach(&self.corners)
            .min(view.reach_sphere(self.sphere))
    }
}
/// How far (m) outside the view a batch's bounds may lie and still be in the view's bundle: a view that turns or
/// moves less than this takes in no new batch.
const MARGIN: f32 = 4.0;
/// Float slack (m) between this test and the cull's own.
const EDGE: f32 = 0.05;
/// A bundle is looked at again once its view's planes have moved this far (m) over its region, however far outside
/// the batches left out lay: the ones recorded that have left the view since are counted then.
const LOOK: f32 = 16.0;

/// How far (m) at most the planes `now` have moved since they were `then` against a point of the box round `sphere`
/// (a region's: its batches' bounds are boxes round spheres in it, their corners up to √3 radii from its centre):
/// over a plane, what its distance to the centre changed by and its normal's turn times that reach; the most of the
/// six. A batch's reach into a view (`Bounds::reach`: the least of its distances to the planes) changes by no more.
fn shift(then: &[[f32; 4]; 6], now: &[[f32; 4]; 6], [x, y, z, radius]: [f32; 4]) -> f32 {
    let mut most = 0f32;
    for (a, b) in then.iter().zip(now) {
        let d: [f32; 4] = std::array::from_fn(|k| b[k] - a[k]);
        let turn = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
        most = most.max((d[0] * x + d[1] * y + d[2] * z + d[3]).abs() + turn * radius * 1.7321);
    }
    most
}

impl Bundle {
    /// Whether what was recorded still fits `view`, and then how far outside the view the nearest batch left out
    /// lies (`slack`). None: a batch left out is in the view now, or more than a quarter of the recorded ones (and 8)
    /// have left it and its margin.
    fn look(&self, view: &View, bounds: &[Bounds]) -> Option<f32> {
        let (mut at, mut gone, mut slack) = (0, 0, LOOK);
        for &i in &self.could {
            let reach = bounds[i as usize].reach(view);
            if self.rows.get(at) == Some(&i) {
                at += 1;
                gone += usize::from(reach < -MARGIN);
            } else if reach >= -EDGE {
                return None;
            } else {
                slack = slack.min(-EDGE - reach);
            }
        }
        (gone <= self.rows.len() / 4 + 8).then_some(slack)
    }
}

/// A range of a table: its first row and its capacity.
#[derive(Clone, Copy, Default)]
struct Rows {
    first: u32,
    capacity: u32,
}

struct Region {
    sphere: [f32; 4],
    /// (pipeline, instance), as placed.
    members: Vec<(u32, u32)>,
    dirty: bool,
    /// A member was hidden or shown since the batches were made (`shown_changed`).
    flipped: bool,
    /// Batch `batch_rows.first + i` is `batches[i]`.
    batches: Vec<Batch>,
    batch_rows: Rows,
    slot_rows: Rows,
    slot_count: u32,
    /// A member's mesh has clusters.
    clustered: bool,
    /// Bumped when the batch list changes: its bundles are recorded again.
    version: u32,
    /// `bundles[view * phases + phase]`.
    bundles: Vec<Option<Bundle>>,
    /// Each batch's bounds (`bound`; as many as `batches` once made).
    bounds: Vec<Bounds>,
    /// A member moved, was hidden or shown, or its mesh changed its sphere since the bounds were made.
    unbound: bool,
    /// How often the bounds were made.
    bounded_times: u32,
}

impl Region {
    /// Its batches are bounded, and a view's bundle holds only those near the view.
    fn bounded(&self) -> bool {
        self.bounds.len() == self.batches.len()
    }
}

/// What one view's draw issued.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Issued {
    /// Indirect draw commands (every batch of every executed bundle, empty or not).
    pub draws: u32,
    /// Bundles executed (one `executeBundles` call for all).
    pub bundles: u32,
    /// Bundles recorded again.
    pub rerecorded: u32,
}

/// The uniform a batch's draw reads its place in the visible list from, where `indirect-first-instance` is not
/// there: 256 bytes a row (the least offset step of a dynamic uniform).
type FirstRow = [u32; 64];

struct Firsts {
    table: Table<FirstRow>,
    layout: wgpu::BindGroupLayout,
    group: Option<(u32, wgpu::BindGroup)>,
}

pub struct Draws {
    views: u32,
    phases: u32,
    /// The region each instance is placed in (`NONE`: none), for `shown_changed`.
    home: Vec<u32>,
    /// Region 0 holds the cluster batches of the whole world.
    regions: Vec<Region>,
    pub slots: Table<SlotRow>,
    pub batches: Table<BatchRow>,
    /// Five words a (view, batch): `view * batch_capacity + batch`. The CPU writes the fixed words; the cull the
    /// instance count.
    pub indirect: Table<[u32; 5]>,
    slot_alloc: Alloc,
    batch_alloc: Alloc,
    /// The capacities the indirect rows were laid out for.
    laid: (u32, u32),
    clusters_dirty: bool,
    /// The fallback without `indirect-first-instance`.
    firsts: Option<Firsts>,
    /// Bundles recorded again since the start (`__memCensus`).
    pub rerecorded: u64,
    /// The regions a draw executes, kept between draws.
    touched: Vec<usize>,
    /// The view whose visible lists and indirect arguments each view's draws read (`share`): its own unless shared.
    shared: Vec<u32>,
    /// The indexed regions' draws go straight into the pass, not into bundles (`Gpu::indexed_bundles` off: WebKit).
    pub direct: bool,
}

/// The least rows of the slot table: one chunk of the cull's sums.
const MIN_SLOTS: u32 = 2048;

impl Draws {
    /// Draws for up to `views` views of `phases` phases each; `first_instance`: the device has
    /// `indirect-first-instance` (else each draw reads its place from a uniform at a dynamic offset:
    /// `firsts_layout` is the pipelines' group 1).
    pub fn new(device: &wgpu::Device, views: u32, phases: u32, first_instance: bool) -> Draws {
        let firsts = (!first_instance).then(|| Firsts {
            table: Table::new(device, "firsts", 64, wgpu::BufferUsages::UNIFORM),
            layout: device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("first"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: NonZeroU64::new(16),
                    },
                    count: None,
                }],
            }),
            group: None,
        });
        let mut draws = Draws {
            views,
            phases: phases.max(1),
            regions: Vec::new(),
            home: Vec::new(),
            slots: Table::new(device, "slots", MIN_SLOTS, wgpu::BufferUsages::empty()),
            batches: Table::new(device, "batches", 64, wgpu::BufferUsages::empty()),
            indirect: Table::new(
                device,
                "indirect",
                views * 64,
                wgpu::BufferUsages::INDIRECT | wgpu::BufferUsages::COPY_SRC,
            ),
            slot_alloc: Alloc::new(0),
            batch_alloc: Alloc::new(0),
            laid: (0, 0),
            clusters_dirty: false,
            firsts,
            rerecorded: 0,
            touched: Vec::new(),
            shared: (0..views).collect(),
            direct: false,
        };
        // The clusters' region: everywhere.
        draws.add_region([0.0, 0.0, 0.0, f32::INFINITY]);
        draws
    }

    /// View `v` draws what the cull finds for view `with` (the same planes, flags and LOD: the pre-pass and the main
    /// view), so `v` can be left off in the cull. Before the first draw: a bundle keeps the rows it was recorded with.
    pub fn share(&mut self, v: usize, with: usize) {
        self.shared[v] = with as u32;
    }

    /// The layout of the pipelines' group 1 where the device has no `indirect-first-instance` (else None).
    pub fn firsts_layout(&self) -> Option<&wgpu::BindGroupLayout> {
        self.firsts.as_ref().map(|f| &f.layout)
    }

    /// A new region with bounds `sphere` (centre, radius); its id. Everything placed in it must stay inside,
    /// wherever it moves: a view the sphere does not touch draws none of it. What roams the world (residents,
    /// cars) or stands all over it (the town's gates) goes in a region of its own with an endless radius: its
    /// batches' own bounds, made again as its members move, say what a view draws of it.
    pub fn add_region(&mut self, sphere: [f32; 4]) -> u32 {
        self.regions.push(Region {
            sphere,
            members: Vec::new(),
            dirty: false,
            flipped: false,
            batches: Vec::new(),
            batch_rows: Rows::default(),
            slot_rows: Rows::default(),
            slot_count: 0,
            clustered: false,
            version: 0,
            bundles: (0..self.views * self.phases).map(|_| None).collect(),
            bounds: Vec::new(),
            unbound: false,
            bounded_times: 0,
        });
        self.regions.len() as u32 - 1
    }

    pub fn set_sphere(&mut self, region: u32, sphere: [f32; 4]) {
        self.regions[region as usize].sphere = sphere;
    }

    /// Instance rows `moved` and mesh rows `reshaped` were written since the last `rebuild` (the tables' dirty
    /// ranges): the regions they are drawn in have their batches bounded again.
    pub fn wrote(
        &mut self,
        moved: &[std::ops::Range<u32>],
        reshaped: &[std::ops::Range<u32>],
        instances: &Instances,
    ) {
        for id in moved.iter().flat_map(|r| r.clone()) {
            if let Some(&region) = self.home.get(id as usize).filter(|r| **r != NONE) {
                self.regions[region as usize].unbound = true;
            }
        }
        if reshaped.is_empty() {
            return;
        }
        // (A mesh's row written in place, a land tile shaped again: no instance says so.)
        let hit = |mesh: u32| reshaped.iter().any(|r| r.contains(&mesh));
        for region in self.regions[1..].iter_mut().filter(|r| !r.unbound) {
            let slots =
                &self.slots.rows[region.slot_rows.first as usize..][..region.slot_count as usize];
            region.unbound = slots
                .iter()
                .any(|s| s.instance != NONE && hit(instances.get(s.instance).mesh));
        }
    }

    /// Region `r`'s bounds made again: each batch's round its shown instances' spheres (an instance's sphere is its
    /// nearest mesh's, as the cull takes it).
    fn bound(&mut self, r: usize, meshes: &Meshes, instances: &Instances) {
        let region = &mut self.regions[r];
        region.unbound = false;
        region.bounded_times = region.bounded_times.wrapping_add(1);
        region.bounds.clear();
        region.bounds.resize(region.batches.len(), NOTHING);
        let slots =
            &self.slots.rows[region.slot_rows.first as usize..][..region.slot_count as usize];
        for slot in slots.iter().filter(|s| s.instance != NONE) {
            let row = instances.get(slot.instance);
            if row.flags & flags::HIDDEN != 0 {
                continue;
            }
            let s = meshes.row(row.mesh).sphere;
            let (c, radius) = (row.point([s[0], s[1], s[2]]), s[3] * row.scale2().sqrt());
            region.bounds[(slot.batch - region.batch_rows.first) as usize].add(c, radius);
        }
    }

    /// `instance` is drawn in `region` by the pipeline with key `pipeline`.
    pub fn place(&mut self, region: u32, pipeline: u32, instance: u32) {
        let r = &mut self.regions[region as usize];
        r.members.push((pipeline, instance));
        r.dirty = true;
        if self.home.len() <= instance as usize {
            self.home.resize(instance as usize + 1, NONE);
        }
        self.home[instance as usize] = region;
    }

    /// `instance` is no longer drawn in `region`.
    pub fn unplace(&mut self, region: u32, instance: u32) {
        let r = &mut self.regions[region as usize];
        r.members.retain(|(_, i)| *i != instance);
        r.dirty = true;
        if let Some(home) = self.home.get_mut(instance as usize) {
            *home = NONE;
        }
    }

    /// Every instance taken out of `region` at once (`unplace` each, without a search a member).
    pub fn empty(&mut self, region: u32) {
        let r = &mut self.regions[region as usize];
        for (_, i) in r.members.drain(..) {
            if let Some(home) = self.home.get_mut(i as usize) {
                *home = NONE;
            }
        }
        r.dirty = true;
    }

    /// `instance` was hidden or shown: `rebuild` looks at its region's batches again. A batch whose members were all
    /// hidden when it was made is in no bundle (`record`): one of them shown makes the region's batches anew. Any
    /// other hiding or showing costs nothing but the instance's row (a batch hidden since draws nothing until then).
    pub fn shown_changed(&mut self, instance: u32) {
        if let Some(&region) = self.home.get(instance as usize).filter(|r| **r != NONE) {
            self.regions[region as usize].flipped = true;
            if self.regions[region as usize].clustered {
                self.regions[0].flipped = true;
            }
        }
    }

    /// Whether a batch of region `r` that was all hidden when it was made has a member shown now.
    fn hidden_differs(&self, r: usize, instances: &Instances) -> bool {
        let region = &self.regions[r];
        let mut shown = vec![false; region.batches.len()];
        let slots =
            &self.slots.rows[region.slot_rows.first as usize..][..region.slot_count as usize];
        for slot in slots.iter().filter(|s| s.instance != NONE) {
            if instances.get(slot.instance).flags & flags::HIDDEN == 0 {
                shown[(slot.batch - region.batch_rows.first) as usize] = true;
            }
        }
        let left_out = |b: &Batch| b.all & flags::HIDDEN != 0;
        region
            .batches
            .iter()
            .zip(shown)
            .any(|(b, s)| left_out(b) && s)
    }

    /// A member of `region` changed its mesh or a flag a view asks for (not its transform; the hidden bit:
    /// `shown_changed`, which `Core::upload` calls for every instance hidden or shown since).
    /// `instance`'s flags changed (other than hidden): its region's batches made again (a batch's flags choose the
    /// views it is in).
    pub fn flags_changed(&mut self, instance: u32) {
        if let Some(&region) = self.home.get(instance as usize).filter(|r| **r != NONE) {
            self.regions[region as usize].dirty = true;
        }
    }

    pub fn touch(&mut self, region: u32) {
        self.regions[region as usize].dirty = true;
    }

    /// Rows a view has in the visible list.
    pub fn slot_capacity(&self) -> u32 {
        self.slots
            .capacity()
            .max(self.slots.len().next_power_of_two())
    }

    /// Rows a view has in the indirect arguments.
    pub fn batch_capacity(&self) -> u32 {
        self.batches
            .capacity()
            .max(self.batches.len().next_power_of_two())
    }

    /// Batches and slots in use (with the room to spare inside the regions' ranges).
    pub fn counts(&self) -> (u32, u32) {
        (self.batches.len(), self.slots.len())
    }

    /// Batches and slots there are (without the room to spare).
    pub fn used(&self) -> (u32, u32) {
        self.regions.iter().fold((0, 0), |(b, s), r| {
            (b + r.batches.len() as u32, s + r.slot_count)
        })
    }

    /// Every region's batches, by their row.
    pub fn batch_list(&self) -> Vec<Option<Batch>> {
        let mut list = vec![None; self.batches.len() as usize];
        for r in &self.regions {
            for (i, b) in r.batches.iter().enumerate() {
                list[r.batch_rows.first as usize + i] = Some(*b);
            }
        }
        list
    }

    /// The slots and batches of the regions that changed, worked out again. Whether anything changed.
    pub fn rebuild(&mut self, meshes: &Meshes, instances: &Instances) -> bool {
        // (Members hidden or shown since: only a batch left out as all hidden has its region made again.)
        for r in 0..self.regions.len() {
            if std::mem::take(&mut self.regions[r].flipped) && self.hidden_differs(r, instances) {
                self.regions[r].dirty = true;
                self.clusters_dirty |= r == 0 || self.regions[r].clustered;
            }
        }
        let mut changed = Vec::new();
        for r in 1..self.regions.len() {
            if !std::mem::take(&mut self.regions[r].dirty) {
                continue;
            }
            // (pipeline, mesh, instance): a batch a (pipeline, mesh), its instances in order; every level of an
            // instance's LOD chain has its slot.
            let mut entries = Vec::with_capacity(self.regions[r].members.len());
            let mut clustered = false;
            for (pipeline, instance) in &self.regions[r].members {
                let mut mesh = instances.get(*instance).mesh;
                for _ in 0..3 {
                    if mesh == NONE {
                        break;
                    }
                    clustered |= meshes.row(mesh).cluster_count != 0;
                    entries.push((*pipeline, mesh, *instance));
                    mesh = meshes.row(mesh).far;
                }
            }
            entries.sort_unstable();
            let mut batches: Vec<Batch> = Vec::new();
            let mut counts: Vec<u32> = Vec::new();
            let mut slots = Vec::with_capacity(entries.len());
            for (pipeline, mesh, instance) in entries {
                let flags = instances.get(instance).flags;
                match batches.last_mut() {
                    Some(b) if (b.pipeline, b.mesh) == (pipeline, mesh) => {
                        b.any |= flags;
                        b.all &= flags;
                        *counts.last_mut().expect("a batch") += 1;
                    }
                    _ => {
                        batches.push(Batch {
                            pipeline,
                            mesh,
                            clustered: meshes.row(mesh).cluster_count != 0,
                            any: flags,
                            all: flags,
                        });
                        counts.push(1);
                    }
                }
                slots.push(SlotRow {
                    instance,
                    mesh,
                    cluster: NONE,
                    batch: batches.len() as u32 - 1,
                });
            }
            self.clusters_dirty |= clustered || self.regions[r].clustered;
            self.regions[r].clustered = clustered;
            self.store(r, batches, &counts, slots);
            self.bound(r, meshes, instances);
            changed.push(r);
        }
        for r in 1..self.regions.len() {
            if self.regions[r].unbound {
                self.bound(r, meshes, instances);
            }
        }
        if std::mem::take(&mut self.clusters_dirty) {
            // (pipeline, instance, mesh, cluster): one batch a pipeline for the whole world.
            let mut entries = Vec::new();
            for region in &self.regions[1..] {
                if !region.clustered {
                    continue;
                }
                for (pipeline, instance) in &region.members {
                    let mut mesh = instances.get(*instance).mesh;
                    for _ in 0..3 {
                        if mesh == NONE {
                            break;
                        }
                        let row = meshes.row(mesh);
                        entries.extend(
                            (row.first_cluster..row.first_cluster + row.cluster_count)
                                .map(|c| (*pipeline, *instance, mesh, c)),
                        );
                        mesh = row.far;
                    }
                }
            }
            entries.sort_unstable();
            let mut batches: Vec<Batch> = Vec::new();
            let mut counts: Vec<u32> = Vec::new();
            let mut slots = Vec::with_capacity(entries.len());
            for (pipeline, instance, mesh, cluster) in entries {
                let flags = instances.get(instance).flags;
                match batches.last_mut() {
                    Some(b) if b.pipeline == pipeline => {
                        b.any |= flags;
                        b.all &= flags;
                        *counts.last_mut().expect("a batch") += 1;
                    }
                    _ => {
                        batches.push(Batch {
                            pipeline,
                            mesh: NONE,
                            clustered: true,
                            any: flags,
                            all: flags,
                        });
                        counts.push(1);
                    }
                }
                slots.push(SlotRow {
                    instance,
                    mesh,
                    cluster,
                    batch: batches.len() as u32 - 1,
                });
            }
            self.store(0, batches, &counts, slots);
            changed.push(0);
        }
        if changed.is_empty() {
            return false;
        }
        // The indirect arguments: of the regions that changed, or of all when a view's rows moved.
        let laid = (self.slot_capacity(), self.batch_capacity());
        if laid != self.laid {
            self.laid = laid;
            changed = (0..self.regions.len()).collect();
            let rows = self.views * laid.1;
            self.indirect.rows.clear();
            self.indirect.resize(rows);
            if let Some(firsts) = &mut self.firsts {
                firsts.table.rows.clear();
                firsts.table.resize(rows);
            }
        }
        for r in changed {
            self.lay(r, meshes);
        }
        true
    }

    /// `rows` with room for `need`: as it is, or a new range with `spare` to spare (the old one freed).
    fn fit(alloc: &mut Alloc, rows: Rows, need: u32, spare: u32) -> Rows {
        if need <= rows.capacity {
            return rows;
        }
        alloc.free(rows.first, rows.capacity);
        let capacity = need + spare;
        let first = match alloc.alloc(capacity) {
            Some(first) => first,
            None => {
                alloc.grow((alloc.size() + capacity).next_power_of_two());
                alloc.alloc(capacity).expect("grown")
            }
        };
        Rows { first, capacity }
    }

    /// A region's new batches and slots into its ranges of the tables (ranges with room to spare; a larger one
    /// when it has outgrown its own).
    fn store(&mut self, r: usize, batches: Vec<Batch>, counts: &[u32], mut slots: Vec<SlotRow>) {
        let (batch_count, slot_count) = (batches.len() as u32, slots.len() as u32);
        let (old_batches, old_slots, old_count) = {
            let region = &self.regions[r];
            (region.batch_rows, region.slot_rows, region.slot_count)
        };
        let batch_rows = Self::fit(
            &mut self.batch_alloc,
            old_batches,
            batch_count,
            batch_count / 4 + 2,
        );
        let slot_rows = Self::fit(
            &mut self.slot_alloc,
            old_slots,
            slot_count,
            slot_count / 4 + 16,
        );
        if self.slots.len() < self.slot_alloc.size() {
            let was = self.slots.len();
            self.slots.resize(self.slot_alloc.size());
            self.slots.rows[was as usize..].fill(SlotRow::EMPTY);
        }
        if self.batches.len() < self.batch_alloc.size() {
            self.batches.resize(self.batch_alloc.size());
        }
        // A range that moved leaves nothing behind: its old slots are never seen, its old batches count nothing.
        let mut stale = old_count;
        if slot_rows.first != old_slots.first {
            self.slots.rows[old_slots.first as usize..][..old_count as usize].fill(SlotRow::EMPTY);
            self.slots
                .mark(old_slots.first..old_slots.first + old_count);
            stale = 0;
        }
        if batch_rows.first != old_batches.first {
            for b in old_batches.first..old_batches.first + old_batches.capacity {
                self.batches.set(b, BatchRow::default());
            }
        }
        // The slots: the new ones, and nothing where the old ones reached further.
        for slot in &mut slots {
            slot.batch += batch_rows.first;
        }
        let used = slot_count.max(stale);
        let rows = &mut self.slots.rows[slot_rows.first as usize..][..used as usize];
        rows.fill(SlotRow::EMPTY);
        rows[..slots.len()].copy_from_slice(&slots);
        self.slots.mark(slot_rows.first..slot_rows.first + used);
        let mut at = slot_rows.first;
        for i in 0..batch_rows.capacity {
            let slot_count = counts.get(i as usize).copied().unwrap_or(0);
            self.batches.set(
                batch_rows.first + i,
                BatchRow {
                    first_slot: at,
                    slot_count,
                    pad: [0; 2],
                },
            );
            at += slot_count;
        }
        let region = &mut self.regions[r];
        if batch_rows.first != old_batches.first || region.batches != batches {
            region.version += 1;
        }
        region.batches = batches;
        region.batch_rows = batch_rows;
        region.slot_rows = slot_rows;
        region.slot_count = slot_count;
    }

    /// The fixed words of a region's indirect arguments, for every view.
    fn lay(&mut self, r: usize, meshes: &Meshes) {
        let (slot_capacity, batch_capacity) = self.laid;
        let region = &self.regions[r];
        for v in 0..self.views {
            for i in 0..region.batch_rows.capacity {
                let b = region.batch_rows.first + i;
                let row = v * batch_capacity + b;
                let place = v * slot_capacity + self.batches.rows[b as usize].first_slot;
                let first = if self.firsts.is_some() { 0 } else { place };
                let args = match region.batches.get(i as usize) {
                    None => [0; 5],
                    Some(batch) if batch.mesh == NONE => [meshes.cluster_tris * 3, 0, 0, first, 0],
                    Some(batch) => {
                        let mesh = meshes.row(batch.mesh);
                        [
                            mesh.index_count,
                            0,
                            mesh.first_index,
                            mesh.base_vertex,
                            first,
                        ]
                    }
                };
                self.indirect.set(row, args);
                if let Some(firsts) = &mut self.firsts {
                    firsts.table.edit(row)[0] = place;
                }
            }
        }
    }

    /// Uploads what `rebuild` changed. Whether a buffer is a new one.
    pub fn flush(
        &mut self,
        device: &wgpu::Device,
        mut write: impl FnMut(&wgpu::Buffer, u64, &[u8]),
    ) -> bool {
        let mut grown = self.slots.flush(device, &mut write);
        grown |= self.batches.flush(device, &mut write);
        grown |= self.indirect.flush(device, &mut write);
        if let Some(firsts) = &mut self.firsts {
            grown |= firsts.table.flush(device, &mut write);
        }
        grown
    }

    /// Bumped when one of the buffers is a new one.
    pub fn generation(&self) -> u32 {
        self.slots.generation
            + self.batches.generation
            + self.indirect.generation
            + self.firsts.as_ref().map_or(0, |f| f.table.generation)
    }

    pub fn bytes(&self) -> u64 {
        self.slots.bytes()
            + self.batches.bytes()
            + self.indirect.bytes()
            + self.firsts.as_ref().map_or(0, |f| f.table.bytes())
    }

    /// Draws `phase` of view `v` into `pass`: the bundles of the regions that touch the view, recorded where they
    /// are stale (`generation`: every buffer's and bind group's, from the caller).
    #[allow(clippy::too_many_arguments)]
    pub fn draw<R: Recorder>(
        &mut self,
        device: &wgpu::Device,
        pass: &mut wgpu::RenderPass,
        v: usize,
        phase: usize,
        view: &View,
        rec: &R,
        meshes: &Meshes,
        generation: u32,
    ) -> Issued {
        let mut issued = Issued::default();
        if let Some(firsts) = &mut self.firsts
            && firsts.group.as_ref().map(|g| g.0) != Some(firsts.table.generation)
        {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("first"),
                layout: &firsts.layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &firsts.table.buffer,
                        offset: 0,
                        size: NonZeroU64::new(16),
                    }),
                }],
            });
            firsts.group = Some((firsts.table.generation, group));
        }
        let pulls = view.flags & view::CLUSTERS != 0;
        assert!(
            phase < self.phases as usize,
            "phase {phase} of a core with {}",
            self.phases
        );
        let at = v * self.phases as usize + phase;
        // (The list is kept from frame to frame: no allocation.)
        let mut touched = std::mem::take(&mut self.touched);
        touched.clear();
        for r in 0..self.regions.len() {
            let region = &self.regions[r];
            if region.batches.is_empty() || (r == 0 && !pulls) || !view.touches(region.sphere) {
                continue;
            }
            // (Of the view's flags only whether it pulls clusters chooses a bundle's batches.)
            let key = (
                region.version,
                generation,
                view.need,
                view.skip,
                view.flags & view::CLUSTERS,
            );
            let fits: Fits = (view.planes, region.bounded_times);
            // (Looked at when its view or its region's bounds changed, and the planes have moved far enough over
            // the region for a batch left out to be in view: `shift`. Else it stands, with what it last fitted.)
            let mut looked = None;
            let stale = match &region.bundles[at] {
                Some(b) if b.key == key => {
                    let moved = region.bounded()
                        && b.fits != fits
                        && (b.fits.1 != fits.1
                            || shift(&b.fits.0, &view.planes, region.sphere) >= b.slack);
                    looked = moved.then(|| b.look(view, &region.bounds));
                    looked == Some(None)
                }
                _ => true,
            };
            if stale {
                let (bundle, rows, could, slack) =
                    self.record(device, r, v, phase, view, rec, meshes);
                let draws = rows.len() as u32;
                self.regions[r].bundles[at] = Some(Bundle {
                    direct: bundle.is_none() && draws > 0,
                    bundle,
                    draws,
                    key,
                    rows,
                    could,
                    fits,
                    slack,
                });
                if draws > 0 {
                    issued.rerecorded += 1;
                }
            } else if let (Some(Some(slack)), Some(b)) = (looked, &mut self.regions[r].bundles[at])
            {
                (b.fits, b.slack) = (fits, slack);
            }
            if let Some(bundle) = &self.regions[r].bundles[at]
                && (bundle.bundle.is_some() || bundle.direct)
            {
                issued.draws += bundle.draws;
                issued.bundles += 1;
                touched.push(r);
            }
        }
        if !touched.is_empty() {
            let regions = &self.regions;
            pass.execute_bundles(
                touched
                    .iter()
                    .filter_map(|r| regions[*r].bundles[at].as_ref()?.bundle.as_ref()),
            );
            // (After the bundles: region 0, the only one still in a bundle when direct, comes first anyway.)
            for &r in &touched {
                if let Some(b) = &self.regions[r].bundles[at]
                    && b.direct
                {
                    self.emit(pass, r, v, phase, &b.rows, rec, meshes);
                }
            }
        }
        self.touched = touched;
        self.rerecorded += u64::from(issued.rerecorded);
        issued
    }

    /// Region `r`'s bundle for `phase` of view `v`: its batches that can be in it and (where they are bounded) are
    /// near the view, a pipeline at a time; the batches it draws, all that could be in it, and how far outside the
    /// view the nearest one left out lies (`Bundle::slack`).
    #[allow(clippy::too_many_arguments)]
    fn record<R: Recorder>(
        &self,
        device: &wgpu::Device,
        r: usize,
        v: usize,
        phase: usize,
        view: &View,
        rec: &R,
        meshes: &Meshes,
    ) -> (Option<wgpu::RenderBundle>, Vec<u32>, Vec<u32>, f32) {
        let region = &self.regions[r];
        let path = if r == 0 {
            Path::Clusters
        } else {
            Path::Indexed
        };
        let pulls = view.flags & view::CLUSTERS != 0;
        // (A batch whose members are all hidden is left out too: `shown_changed` has its region made again when one
        // is shown.)
        let drawn = |b: &Batch| {
            b.any & view.need == view.need
                && b.all & view.skip == 0
                && !(path == Path::Indexed && pulls && b.clustered)
        };
        let mut batches: Vec<(u32, &Batch, &wgpu::RenderPipeline)> = region
            .batches
            .iter()
            .enumerate()
            .filter(|(_, b)| drawn(b))
            .filter_map(|(i, b)| Some((i as u32, b, rec.pipeline(v, phase, b.pipeline, path)?)))
            .collect();
        let (mut could, mut slack) = (Vec::new(), LOOK);
        if r != 0 && region.bounded() {
            could = batches.iter().map(|b| b.0).collect();
            batches.retain(|b| {
                let reach = region.bounds[b.0 as usize].reach(view);
                if reach < -MARGIN {
                    slack = slack.min(-EDGE - reach);
                }
                reach >= -MARGIN
            });
        }
        if batches.is_empty() {
            return (None, Vec::new(), could, slack);
        }
        let rows: Vec<u32> = batches.iter().map(|b| b.0).collect();
        // (WebKit's bundles check each indexed indirect draw again every frame, slowly, and drop some: U-15.)
        if self.direct && path == Path::Indexed {
            return (None, rows, could, slack);
        }
        let target = rec.target(v);
        let colours = [target.colour];
        let mut bundle =
            device.create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                label: Some("region"),
                color_formats: if target.colour.is_some() {
                    &colours
                } else {
                    &[]
                },
                depth_stencil: target.depth.map(|format| wgpu::RenderBundleDepthStencil {
                    format,
                    depth_read_only: false,
                    stencil_read_only: true,
                }),
                sample_count: target.samples,
                multiview: None,
            });
        self.emit(&mut bundle, r, v, phase, &rows, rec, meshes);
        let bundle = bundle.finish(&wgpu::RenderBundleDescriptor {
            label: Some("region"),
        });
        (Some(bundle), rows, could, slack)
    }

    /// Region `r`'s commands for batches `rows` (ascending, each drawn in the view and phase) into `out`.
    #[allow(clippy::too_many_arguments)]
    fn emit<'a, R: Recorder>(
        &'a self,
        out: &mut dyn Encoder<'a>,
        r: usize,
        v: usize,
        phase: usize,
        rows: &[u32],
        rec: &'a R,
        meshes: &'a Meshes,
    ) {
        let region = &self.regions[r];
        let path = if r == 0 {
            Path::Clusters
        } else {
            Path::Indexed
        };
        rec.bind(v, phase, path, out);
        if path == Path::Indexed {
            out.set_vertex_buffer(0, meshes.vertices.buffer.slice(..));
            out.set_vertex_buffer(1, meshes.cuts.buffer.slice(..));
            out.set_index_buffer(meshes.indices.buffer.slice(..), wgpu::IndexFormat::Uint32);
        }
        let mut last = None;
        for &i in rows {
            let batch = &region.batches[i as usize];
            let Some(pipeline) = rec.pipeline(v, phase, batch.pipeline, path) else {
                continue;
            };
            if last != Some(batch.pipeline) {
                out.set_pipeline(pipeline);
                last = Some(batch.pipeline);
            }
            let row = self.shared[v] * self.laid.1 + region.batch_rows.first + i;
            if let Some(firsts) = &self.firsts {
                let group = &firsts.group.as_ref().expect("made in draw").1;
                out.set_bind_group(1, group, &[row * 256]);
            }
            let offset = u64::from(row) * 20;
            match path {
                Path::Indexed => out.draw_indexed_indirect(&self.indirect.buffer, offset),
                Path::Clusters => out.draw_indirect(&self.indirect.buffer, offset),
            }
        }
    }

    /// The bench's census: the draw commands view `v` (`view`: its row of the last cull) executes as its bundles were
    /// last recorded, each as (phase, pipeline key, region, its row of the indirect arguments: five words a row, the
    /// second the instances the cull left it; why it is in the bundle: 0 its region is drawn whole, 1 its bounds are
    /// in the view, 2 within the margin, 3 they were when the bundle was recorded and have left since).
    pub fn census(&self, v: usize, view: &View) -> Vec<[u32; 5]> {
        let pulls = view.flags & view::CLUSTERS != 0;
        let mut commands = Vec::new();
        for (r, region) in self.regions.iter().enumerate() {
            if region.batches.is_empty() || (r == 0 && !pulls) || !view.touches(region.sphere) {
                continue;
            }
            for phase in 0..self.phases {
                let at = (v as u32 * self.phases + phase) as usize;
                // (A bundle of the batches before the region's last change, its view not drawn since: not counted.)
                let Some(bundle) = region.bundles[at]
                    .as_ref()
                    .filter(|b| (b.bundle.is_some() || b.direct) && b.key.0 == region.version)
                else {
                    continue;
                };
                commands.extend(bundle.rows.iter().map(|i| {
                    let row = self.shared[v] * self.laid.1 + region.batch_rows.first + i;
                    let why = match region.bounds.get(*i as usize).map(|b| b.reach(view)) {
                        Some(reach) if region.bounded() => {
                            1 + u32::from(reach < 0.0) + u32::from(reach < -MARGIN)
                        }
                        _ => 0,
                    };
                    [
                        phase,
                        region.batches[*i as usize].pipeline,
                        r as u32,
                        row,
                        why,
                    ]
                }));
            }
        }
        commands
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bundle of batches `could` with `rows` recorded.
    fn bundle(could: Vec<u32>, rows: Vec<u32>) -> Bundle {
        Bundle {
            bundle: None,
            direct: false,
            draws: rows.len() as u32,
            key: (0, 0, 0, 0, 0),
            rows,
            could,
            fits: Default::default(),
            slack: 0.0,
        }
    }

    #[test]
    fn a_bundle_is_outgrown_by_a_batch_come_into_view_or_by_many_gone() {
        // The cube -1..1 in x and y, 0..1 in z; batch k's box stands at x = `at[k]`.
        let mut m = [0f32; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        let view = View::new(&m, [0.0; 3], 0, 0, 0);
        let boxes = |at: &[f32]| -> Vec<Bounds> {
            at.iter()
                .map(|x| {
                    let mut b = NOTHING;
                    b.add([*x, 0.0, 0.5], 0.1);
                    b
                })
                .collect()
        };
        // Recorded with what is in view; what is far out is left out and stays out: by how far, at most `LOOK`.
        let b = bundle(vec![0, 1, 2], vec![0, 1]);
        assert_eq!(b.look(&view, &boxes(&[0.0, 0.5, 40.0])), Some(LOOK));
        let slack = b.look(&view, &boxes(&[0.0, 0.5, 9.1])).expect("fits");
        assert!((slack - (8.0 - EDGE)).abs() < 1e-4, "{slack}");
        // The one left out comes into view: recorded again. Within the margin only: not yet.
        assert_eq!(b.look(&view, &boxes(&[0.0, 0.5, 0.9])), None);
        assert!(
            b.look(&view, &boxes(&[0.0, 0.5, 1.2 + MARGIN / 2.0]))
                .is_some()
        );
        // A batch with nothing shown is never in view.
        let mut hidden = boxes(&[0.0, 0.5, 0.0]);
        hidden[2] = NOTHING;
        assert_eq!(b.look(&view, &hidden), Some(LOOK));
        // Recorded ones leaving: kept until more than a quarter and 8 are past the margin.
        let all: Vec<u32> = (0..40).collect();
        let b = bundle(all.clone(), all);
        let gone =
            |n: usize| -> Vec<f32> { (0..40).map(|k| if k < n { 100.0 } else { 0.0 }).collect() };
        assert!(b.look(&view, &boxes(&gone(18))).is_some());
        assert_eq!(b.look(&view, &boxes(&gone(19))), None);
        // (Inside the margin a batch has not left.)
        assert!(b.look(&view, &boxes(&[1.0 + MARGIN / 2.0; 40])).is_some());
    }

    /// A camera somewhere over a town, looking at `to`.
    fn camera(eye: [f32; 3], to: [f32; 3]) -> View {
        let m = crate::lot::mul(
            &crate::lot::perspective(0.8, 16.0 / 9.0, 0.1, 600.0),
            &crate::lot::look_at(eye, to),
        );
        View::new(&std::array::from_fn(|i| m[i / 4][i % 4]), eye, 0, 0, 0)
    }

    #[test]
    fn bounds_in_a_region_reach_no_further_in_than_the_planes_have_shifted_over_it() {
        let mut dice = client_base::noise::mulberry32(7.0);
        let mut next = || dice.next() as f32;
        let (mut small, mut large) = (0, 0);
        for round in 0..400 {
            // A region, bounds somewhere in it, and a camera that moves and turns a little or a lot.
            let region = [(next() - 0.5) * 400.0, 0.0, (next() - 0.5) * 400.0, 131.0];
            let mut b = NOTHING;
            for _ in 0..1 + round % 3 {
                let r = next() * 6.0 + 0.1;
                let way = [next() - 0.5, (next() - 0.5) * 0.2, next() - 0.5];
                let len = (way[0] * way[0] + way[1] * way[1] + way[2] * way[2]).sqrt();
                let out = next() * (region[3] - r) / len.max(1e-3);
                b.add(std::array::from_fn(|k| region[k] + way[k] * out), r);
            }
            let step = if round % 2 == 0 { 0.3 } else { 30.0 };
            let eye = [
                (next() - 0.5) * 300.0,
                2.0 + next() * 60.0,
                (next() - 0.5) * 300.0,
            ];
            let to = [(next() - 0.5) * 300.0, 0.0, (next() - 0.5) * 300.0];
            let mut nudge = |p: [f32; 3]| p.map(|c| c + (next() - 0.5) * step);
            let (then, now) = (camera(eye, to), camera(nudge(eye), nudge(to)));
            let moved = shift(&then.planes, &now.planes, region);
            let (was, is) = (b.reach(&then), b.reach(&now));
            assert!(
                (is - was).abs() <= moved * 1.0001 + 1e-2,
                "{was} to {is}, shifted {moved}"
            );
            small += usize::from(moved < MARGIN);
            large += usize::from(moved > LOOK);
        }
        // (Both happen: a view that hardly moved over the region, and one that left it.)
        assert!(small > 40 && large > 40, "{small} small, {large} large");
    }

    #[test]
    fn bounds_hold_every_sphere_taken_in() {
        let mut dice = client_base::noise::mulberry32(3.0);
        for _ in 0..200 {
            let mut b = NOTHING;
            let spheres: Vec<([f32; 3], f32)> = (0..6)
                .map(|_| {
                    let mut at = || (dice.next() as f32 - 0.5) * 60.0;
                    ([at(), at(), at()], at().abs() * 0.2 + 0.05)
                })
                .collect();
            for (c, r) in &spheres {
                b.add(*c, *r);
                // Every sphere so far lies in the box and in the sphere.
                let [x, y, z, radius] = b.sphere;
                for (c, r) in spheres.iter().take_while(|s| s.0 != *c).chain([&(*c, *r)]) {
                    let d = ((c[0] - x).powi(2) + (c[1] - y).powi(2) + (c[2] - z).powi(2)).sqrt();
                    assert!(d + r <= radius * 1.0001 + 1e-4, "{d} + {r} in {radius}");
                    for k in 0..3 {
                        assert!(b.corners[0][k] <= c[k] - r && c[k] + r <= b.corners[1][k]);
                    }
                }
            }
        }
        // One sphere: its own.
        let mut one = NOTHING;
        one.add([1.0, 2.0, 3.0], 4.0);
        assert_eq!(one.sphere, [1.0, 2.0, 3.0, 4.0]);
    }

    #[test]
    fn a_batch_reaches_in_wherever_the_cull_draws_a_slot_of_it() {
        use crate::gpu::cull::seen;
        use crate::gpu::instances::InstanceRow;
        use crate::gpu::meshes::MeshRow;
        // Meshes 0 → 1 → 2 (near, far from 30 m, card from 90 m), 3 → 4 (far from 50 m), 5 alone.
        let mesh = |far: u32, far_at: f32| MeshRow {
            sphere: [0.5, 1.0, 0.0, 2.0],
            far,
            far_at,
            ..MeshRow::default()
        };
        let meshes = [
            mesh(1, 30.0),
            mesh(2, 90.0),
            mesh(NONE, 0.0),
            mesh(4, 50.0),
            mesh(NONE, 0.0),
            mesh(NONE, 0.0),
        ];
        let chains: [&[u32]; 3] = [&[0, 1, 2], &[3, 4], &[5]];
        let mut dice = client_base::noise::mulberry32(11.0);
        let mut next = || dice.next() as f32;
        let (mut drawn, mut left) = (0, 0);
        for round in 0..300 {
            // A handful of instances near each other, one batch a mesh; a camera somewhere, looking at them or not.
            let chain = chains[round % 3];
            let about = [(next() - 0.5) * 300.0, 0.0, (next() - 0.5) * 300.0];
            let instances: Vec<InstanceRow> = (0..1 + round % 4)
                .map(|_| {
                    let at = [
                        about[0] + next() * 20.0,
                        next() * 3.0,
                        about[2] + next() * 20.0,
                    ];
                    let rows = [
                        [1.5, 0.0, 0.0, at[0]],
                        [0.0, 1.5, 0.0, at[1]],
                        [0.0, 0.0, 1.5, at[2]],
                    ];
                    InstanceRow::new(rows, chain[0], flags::SHOWN)
                })
                .collect();
            let eye = [
                (next() - 0.5) * 300.0,
                2.0 + next() * 40.0,
                (next() - 0.5) * 300.0,
            ];
            let to = [
                about[0] + (next() - 0.5) * 80.0,
                0.0,
                about[2] + (next() - 0.5) * 80.0,
            ];
            let mut view = camera(eye, to);
            // (A view that measures its levels from elsewhere, at another scale: a shadow's, a mirror's.)
            if round % 5 == 0 {
                view.lod = [to[0], 0.0, to[2], 1.0 + next()];
            }
            for (level, &mesh) in chain.iter().enumerate() {
                let mut bounds = NOTHING;
                let slots: Vec<SlotRow> = (0..instances.len() as u32)
                    .map(|instance| SlotRow {
                        instance,
                        mesh,
                        cluster: NONE,
                        batch: level as u32,
                    })
                    .collect();
                for row in &instances {
                    let s = meshes[row.mesh as usize].sphere;
                    bounds.add(row.point([s[0], s[1], s[2]]), s[3] * row.scale2().sqrt());
                }
                let any = slots
                    .iter()
                    .any(|s| seen(s, &view, &instances, &meshes, &[]).seen);
                let reach = bounds.reach(&view);
                assert!(
                    !any || reach >= 0.0,
                    "round {round} level {level}: seen, reach {reach}"
                );
                drawn += usize::from(any);
                left += usize::from(reach < -MARGIN);
            }
        }
        // (Both happen: batches drawn, and batches left out.)
        assert!(drawn > 40 && left > 20, "{drawn} drawn, {left} left out");
    }
}
