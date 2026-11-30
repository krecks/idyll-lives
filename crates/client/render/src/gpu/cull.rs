//! The cull (RUST-PLAN.md 2.1 pass 3, 2.2 "Culling"): one compute pass a frame for every view at once
//! (`wgsl/cull.wgsl`), after the skin pass's dispatch in the same pass. It fills each view's visible lists (a slice
//! a batch, in instance order) and the instance counts of each view's indirect arguments.
//!
//! `reference` is the same rule on the CPU: what the GPU's lists and counts are checked against.

use super::draws::{BatchRow, SlotRow};
use super::instances::{InstanceRow, flags};
use super::meshes::{ClusterRow, MeshRow, NONE};
use bytemuck::{Pod, Zeroable};

/// Views a frame can cull for (main, sun still, sun movers, lamp layers, mirrors, thumbnail).
pub const MAX_VIEWS: usize = 16;
/// Slots a chunk of `sums` counts (64 words of 32).
const CHUNK_SLOTS: u32 = 2048;

/// A view's flags.
pub mod view {
    /// Meshes that have clusters are drawn by cluster pulling in this view (the others stay indexed batches).
    pub const CLUSTERS: u32 = 1;
    /// The view's pipelines cull back faces: a cluster whose normal cone faces away is left out.
    pub const CONES: u32 = 1 << 1;
    /// A parallel view (the sun's): `eye` is the way it looks.
    pub const ORTHO: u32 = 1 << 2;
    /// Not drawn this frame (a still sun map, a lamp layer between its turns): not culled, its lists and counts
    /// stay as they were.
    pub const OFF: u32 = 1 << 3;
}

/// A view's row of the cull's uniform block (`View` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct View {
    /// Inward planes: unit normal and distance.
    pub planes: [[f32; 4]; 6],
    /// Where LOD distances are measured from, and their scale (a shadow view measures from its own centre, never
    /// from the eye: orbiting changes nothing in it).
    pub lod: [f32; 4],
    /// The eye, or with `view::ORTHO` the way the view looks.
    pub eye: [f32; 4],
    /// Instance flags a drawn instance must have, and must not have.
    pub need: u32,
    pub skip: u32,
    pub flags: u32,
    pub pad: u32,
}

impl View {
    /// The view of a column-major view-projection matrix (clip = m · p, depth 0 to 1 either way round), seen from
    /// `eye`, drawing instances with all of `need` and none of `skip`.
    pub fn new(view_proj: &[f32; 16], eye: [f32; 3], need: u32, skip: u32, flags: u32) -> View {
        let m = view_proj;
        let row = |r: usize| [m[r], m[4 + r], m[8 + r], m[12 + r]];
        let (x, y, z, w) = (row(0), row(1), row(2), row(3));
        let add = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|k| a[k] + b[k]);
        let sub = |a: [f32; 4], b: [f32; 4]| std::array::from_fn(|k| a[k] - b[k]);
        let planes =
            [add(w, x), sub(w, x), add(w, y), sub(w, y), z, sub(w, z)].map(|p: [f32; 4]| {
                let len = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
                // (A plane at infinity, the far one of an endless projection: everything is inside.)
                if len < 1e-12 {
                    [0.0, 0.0, 0.0, 1.0]
                } else {
                    p.map(|c| c / len)
                }
            });
        View {
            planes,
            lod: [eye[0], eye[1], eye[2], 1.0],
            eye: [eye[0], eye[1], eye[2], 1.0],
            need,
            skip,
            flags,
            pad: 0,
        }
    }

    /// The sphere is inside or across every plane; and how near the nearest plane's edge it is (metres).
    fn inside(&self, centre: [f32; 3], radius: f32) -> (bool, f32) {
        let mut margin = f32::INFINITY;
        for p in &self.planes {
            let d = p[0] * centre[0] + p[1] * centre[1] + p[2] * centre[2] + p[3] + radius;
            if d < 0.0 {
                return (false, -d);
            }
            margin = margin.min(d);
        }
        (true, margin)
    }

    /// How far inside the view a box reaches (m): for each plane the box's corner furthest in, the least of them
    /// (below 0: that far outside a plane; a box that is nothing is endlessly far out). A sphere inside the box that
    /// the cull takes as seen never gives less than 0: what the CPU leaves out by this the GPU would have left out.
    pub fn reach(&self, b: &[[f32; 3]; 2]) -> f32 {
        if b[0][0] > b[1][0] {
            return f32::NEG_INFINITY;
        }
        let mut least = f32::INFINITY;
        for p in &self.planes {
            let corner = |k: usize| if p[k] >= 0.0 { b[1][k] } else { b[0][k] };
            least = least.min(p[0] * corner(0) + p[1] * corner(1) + p[2] * corner(2) + p[3]);
        }
        least
    }

    /// How far inside the view a sphere reaches (m; below 0: that far outside a plane; a radius below 0: nothing,
    /// endlessly far out): 0 and up exactly where the cull takes it as seen.
    pub fn reach_sphere(&self, sphere: [f32; 4]) -> f32 {
        if sphere[3] < 0.0 {
            return f32::NEG_INFINITY;
        }
        let at = |p: &[f32; 4]| p[0] * sphere[0] + p[1] * sphere[1] + p[2] * sphere[2] + p[3];
        self.planes.iter().map(at).fold(f32::INFINITY, f32::min) + sphere[3]
    }

    /// Whether a region's sphere touches the view (the CPU's test for which bundles to execute).
    pub fn touches(&self, sphere: [f32; 4]) -> bool {
        self.inside([sphere[0], sphere[1], sphere[2]], sphere[3]).0
    }
}

/// The cull's uniform block (`Params` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Params {
    views: u32,
    slots: u32,
    slot_capacity: u32,
    batches: u32,
    batch_capacity: u32,
    pad: [u32; 3],
    view: [View; MAX_VIEWS],
}

/// The buffers the cull reads and writes that others own.
pub struct Inputs<'a> {
    pub instances: &'a wgpu::Buffer,
    /// The instances' flags alone (`Instances::flags`).
    pub flags: &'a wgpu::Buffer,
    pub meshes: &'a wgpu::Buffer,
    pub clusters: &'a wgpu::Buffer,
    pub slots: &'a wgpu::Buffer,
    pub batches: &'a wgpu::Buffer,
    pub indirect: &'a wgpu::Buffer,
    /// Slots and batches in use, and the rows a view has of each.
    pub slot_count: u32,
    pub slot_capacity: u32,
    pub batch_count: u32,
    pub batch_capacity: u32,
    /// Changes when one of the buffers is a new one.
    pub generation: u32,
}

struct Stage {
    pipeline: wgpu::ComputePipeline,
    /// The bindings its entry point uses.
    bindings: &'static [u32],
    group: Option<wgpu::BindGroup>,
}

pub struct Cull {
    /// Views the buffers have rows for.
    views: u32,
    params: wgpu::Buffer,
    stages: [Stage; 5],
    bits: Option<wgpu::Buffer>,
    sums: Option<wgpu::Buffer>,
    bases: Option<wgpu::Buffer>,
    /// Each view's visible list: `slot_capacity` entries a view, a slice a batch.
    pub visible: Option<wgpu::Buffer>,
    /// What the bind groups were made for.
    made: Option<(u32, u32, u32)>,
    /// Bumped when `visible` is a new buffer.
    pub generation: u32,
}

fn storage(
    device: &wgpu::Device,
    label: &str,
    words: u64,
    more: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: words.max(1) * 4,
        usage: wgpu::BufferUsages::STORAGE | more,
        mapped_at_creation: false,
    })
}

/// The cull's steps in order: their rows of the pipeline table (`pipelines::find_compute`), their entry points
/// and the bindings each uses.
pub const STEPS: [(&str, &str, &[u32]); 5] = [
    ("cull_test", "test", &[0, 1, 2, 3, 4, 6, 11]),
    ("cull_sum", "sum", &[0, 6, 7]),
    ("cull_prefix", "prefix", &[0, 7]),
    ("cull_base", "base", &[0, 5, 6, 7, 8, 9]),
    ("cull_scatter", "scatter", &[0, 4, 5, 6, 7, 8, 10]),
];

impl Cull {
    /// The cull for up to `views` views a frame, with pipelines of its own, made here and now (tests, the bench's
    /// measure, bakes). The game takes them from the session's set: `with`.
    pub fn new(device: &wgpu::Device, views: u32) -> Cull {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cull"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../wgsl/cull.wgsl").into()),
        });
        let made = STEPS.map(|(_, entry, _)| {
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module: &module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        });
        Cull::with(device, views, made)
    }

    /// The cull on the pipelines of `STEPS`' rows, in their order (`Set::compute(find_compute(name))`: made with
    /// the session's set, off the frame).
    pub fn with(device: &wgpu::Device, views: u32, pipelines: [wgpu::ComputePipeline; 5]) -> Cull {
        let mut pipelines = pipelines.into_iter();
        let mut stage = |bindings: &'static [u32]| Stage {
            pipeline: pipelines.next().expect("five"),
            bindings,
            group: None,
        };
        Cull {
            views: views.clamp(1, MAX_VIEWS as u32),
            params: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cull params"),
                size: std::mem::size_of::<Params>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            stages: STEPS.map(|(_, _, bindings)| stage(bindings)),
            bits: None,
            sums: None,
            bases: None,
            visible: None,
            made: None,
            generation: 0,
        }
    }

    /// The buffers the cull owns, in bytes.
    pub fn bytes(&self) -> u64 {
        [&self.bits, &self.sums, &self.bases, &self.visible]
            .iter()
            .filter_map(|b| b.as_ref().map(wgpu::Buffer::size))
            .sum::<u64>()
            + self.params.size()
    }

    /// The buffers and bind groups for these inputs (made again only when a capacity or a buffer changed).
    fn fit(&mut self, device: &wgpu::Device, inputs: &Inputs) {
        let key = (
            inputs.slot_capacity,
            inputs.batch_capacity,
            inputs.generation,
        );
        if self.made == Some(key) {
            return;
        }
        let views = u64::from(self.views);
        let slots = u64::from(inputs.slot_capacity);
        if self.made.map(|m| m.0) != Some(key.0) {
            let none = wgpu::BufferUsages::empty();
            self.bits = Some(storage(device, "cull bits", views * slots / 32, none));
            self.sums = Some(storage(
                device,
                "cull sums",
                views * (slots / u64::from(CHUNK_SLOTS) + 1),
                none,
            ));
            self.visible = Some(storage(
                device,
                "visible",
                views * slots,
                wgpu::BufferUsages::COPY_SRC,
            ));
            self.generation += 1;
        }
        if self.made.map(|m| m.1) != Some(key.1) {
            self.bases = Some(storage(
                device,
                "cull bases",
                views * u64::from(inputs.batch_capacity),
                wgpu::BufferUsages::empty(),
            ));
        }
        self.made = Some(key);
        let buffers: [&wgpu::Buffer; 12] = [
            &self.params,
            inputs.instances,
            inputs.meshes,
            inputs.clusters,
            inputs.slots,
            inputs.batches,
            self.bits.as_ref().expect("made"),
            self.sums.as_ref().expect("made"),
            self.bases.as_ref().expect("made"),
            inputs.indirect,
            self.visible.as_ref().expect("made"),
            inputs.flags,
        ];
        for stage in &mut self.stages {
            let entries: Vec<_> = stage
                .bindings
                .iter()
                .map(|b| wgpu::BindGroupEntry {
                    binding: *b,
                    resource: buffers[*b as usize].as_entire_binding(),
                })
                .collect();
            stage.group = Some(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cull"),
                layout: &stage.pipeline.get_bind_group_layout(0),
                entries: &entries,
            }));
        }
    }

    /// The views' rows uploaded (one write) and the bind groups made ready. Before `dispatch`.
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        inputs: &Inputs,
        views: &[View],
        mut write: impl FnMut(&wgpu::Buffer, u64, &[u8]),
    ) {
        assert!(
            views.len() <= self.views as usize,
            "more views than made for"
        );
        assert!(inputs.slot_capacity.is_multiple_of(CHUNK_SLOTS));
        self.fit(device, inputs);
        let mut params = Params {
            views: views.len() as u32,
            slots: inputs.slot_count,
            slot_capacity: inputs.slot_capacity,
            batches: inputs.batch_count,
            batch_capacity: inputs.batch_capacity,
            ..Params::zeroed()
        };
        params.view[..views.len()].copy_from_slice(views);
        // (Only the rows in use: the header and `views` rows.)
        let bytes = 32 + std::mem::size_of_val(views);
        write(&self.params, 0, &bytemuck::bytes_of(&params)[..bytes]);
    }

    /// The five dispatches, in `pass` (the frame's one compute pass, after the skin's dispatch).
    pub fn dispatch(&self, pass: &mut wgpu::ComputePass, inputs: &Inputs, views: u32) {
        if inputs.slot_count == 0 || views == 0 {
            return;
        }
        let words = inputs.slot_count.div_ceil(32);
        let across = [
            words.div_ceil(64),
            words.div_ceil(64).div_ceil(64),
            1,
            inputs.batch_count.div_ceil(64),
            words.div_ceil(64),
        ];
        for (stage, x) in self.stages.iter().zip(across) {
            pass.set_pipeline(&stage.pipeline);
            pass.set_bind_group(0, stage.group.as_ref().expect("prepared"), &[]);
            pass.dispatch_workgroups(x.max(1), views, 1);
        }
    }
}

/// What the CPU's rule says of a slot in a view, and whether a rounding difference could say otherwise (the
/// sphere is within `EDGE` of a plane, of a LOD distance or of a cone's edge).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Seen {
    pub seen: bool,
    pub sure: bool,
}

/// How near an edge a test's answer is taken as rounding's (metres, and the same share of a distance).
const EDGE: f32 = 2e-3;

/// The CPU's cull of one slot in one view: the WGSL's `seen`, step for step.
pub fn seen(
    slot: &SlotRow,
    view: &View,
    instances: &[InstanceRow],
    meshes: &[MeshRow],
    clusters: &[ClusterRow],
) -> Seen {
    let no = Seen {
        seen: false,
        sure: true,
    };
    if slot.instance == NONE {
        return no;
    }
    let inst = &instances[slot.instance as usize];
    if inst.flags & flags::HIDDEN != 0
        || inst.flags & view.need != view.need
        || inst.flags & view.skip != 0
    {
        return no;
    }
    let near = &meshes[inst.mesh as usize];
    let centre = inst.point([near.sphere[0], near.sphere[1], near.sphere[2]]);
    let scale = inst.scale2().sqrt();
    let (inside, mut margin) = view.inside(centre, near.sphere[3] * scale);
    let edge = |margin: f32, size: f32| margin > EDGE * (1.0 + size);
    if !inside {
        return Seen {
            seen: false,
            sure: edge(margin, near.sphere[3] * scale),
        };
    }
    let mut sure = edge(margin, near.sphere[3] * scale);
    let to = [
        centre[0] - view.lod[0],
        centre[1] - view.lod[1],
        centre[2] - view.lod[2],
    ];
    let d = (to[0] * to[0] + to[1] * to[1] + to[2] * to[2]).sqrt() * view.lod[3];
    let mut chosen = inst.mesh;
    if near.far != NONE {
        sure &= edge((d - near.far_at).abs(), d);
        if d >= near.far_at {
            chosen = near.far;
            let next = &meshes[chosen as usize];
            if next.far != NONE {
                sure &= edge((d - next.far_at).abs(), d);
                if d >= next.far_at {
                    chosen = next.far;
                }
            }
        }
    }
    let pulled = view.flags & view::CLUSTERS != 0 && meshes[chosen as usize].cluster_count != 0;
    if chosen != slot.mesh || (slot.cluster == NONE) == pulled {
        return Seen { seen: false, sure };
    }
    if slot.cluster == NONE {
        return Seen { seen: true, sure };
    }
    let cluster = &clusters[slot.cluster as usize];
    let at = inst.point([cluster.sphere[0], cluster.sphere[1], cluster.sphere[2]]);
    let radius = cluster.sphere[3] * scale;
    (_, margin) = view.inside(at, radius);
    sure &= edge(margin, radius);
    if !view.inside(at, radius).0 {
        return Seen { seen: false, sure };
    }
    if view.flags & view::CONES != 0
        && inst.flags & (flags::CONE_OK | flags::BOTH_FACES) == flags::CONE_OK
        && cluster.cone[3] <= 1.0
    {
        let axis = inst
            .direction([cluster.cone[0], cluster.cone[1], cluster.cone[2]])
            .map(|c| c / scale);
        let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        let eye = [view.eye[0], view.eye[1], view.eye[2]];
        let away = if view.flags & view::ORTHO != 0 {
            dot(eye, axis) - cluster.cone[3]
        } else {
            let to = [at[0] - eye[0], at[1] - eye[1], at[2] - eye[2]];
            let len = dot(to, to).sqrt();
            // (In metres, like the planes' margins.)
            dot(to, axis) - cluster.cone[3] * len - radius
        };
        sure &= edge(away.abs(), radius);
        if away >= 0.0 {
            return Seen { seen: false, sure };
        }
    }
    Seen { seen: true, sure }
}

/// The CPU's cull of every view: for each view and batch, the visible list the GPU must write (instances for an
/// indexed batch, slots for a cluster batch, in slot order), and the slots whose answer rounding could turn.
pub struct Reference {
    /// `lists[view][batch]`.
    pub lists: Vec<Vec<Vec<u32>>>,
    /// `unsure[view]`: entries (as the lists hold them) within `EDGE` of a test's edge, with their batch.
    pub unsure: Vec<Vec<(u32, u32)>>,
    /// `off[view]`: not culled this frame (nothing to compare).
    pub off: Vec<bool>,
}

pub fn reference(
    views: &[View],
    slots: &[SlotRow],
    batches: &[BatchRow],
    instances: &[InstanceRow],
    meshes: &[MeshRow],
    clusters: &[ClusterRow],
) -> Reference {
    let mut lists = vec![vec![Vec::new(); batches.len()]; views.len()];
    let mut unsure = vec![Vec::new(); views.len()];
    for (v, view) in views.iter().enumerate() {
        if view.flags & view::OFF != 0 {
            continue;
        }
        for (s, slot) in slots.iter().enumerate() {
            let got = seen(slot, view, instances, meshes, clusters);
            let entry = if slot.cluster == NONE {
                slot.instance
            } else {
                s as u32
            };
            if got.seen {
                lists[v][slot.batch as usize].push(entry);
            }
            if !got.sure {
                unsure[v].push((slot.batch, entry));
            }
        }
    }
    Reference {
        lists,
        unsure,
        off: views.iter().map(|v| v.flags & view::OFF != 0).collect(),
    }
}

/// The GPU's lists and counts against the reference: `Ok(turned)` when every batch's list is in slot order, its
/// count is its list's length, and it differs from the CPU's only by entries rounding could turn (`turned` of
/// them); else what differs first.
pub fn compare(
    reference: &Reference,
    batches: &[BatchRow],
    visible: &[u32],
    indirect: &[u32],
    slot_capacity: u32,
    batch_capacity: u32,
) -> Result<u32, String> {
    let mut turned = 0;
    for (v, lists) in reference.lists.iter().enumerate() {
        if reference.off[v] {
            continue;
        }
        let unsure: std::collections::HashSet<(u32, u32)> =
            reference.unsure[v].iter().copied().collect();
        for (b, want) in lists.iter().enumerate() {
            let batch = &batches[b];
            let count = indirect[(v * batch_capacity as usize + b) * 5 + 1];
            if count > batch.slot_count {
                return Err(format!(
                    "view {v} batch {b}: count {count} over its {} slots",
                    batch.slot_count
                ));
            }
            let first = v * slot_capacity as usize + batch.first_slot as usize;
            let got = &visible[first..first + count as usize];
            if got == want.as_slice() {
                continue;
            }
            // Not the same: only entries rounding could turn may differ, and the order must still hold.
            if !got.windows(2).all(|w| w[0] < w[1]) {
                return Err(format!("view {v} batch {b}: the list is not in order"));
            }
            let (mut i, mut k) = (0, 0);
            while i < got.len() || k < want.len() {
                let (g, w) = (got.get(i), want.get(k));
                let odd = match (g, w) {
                    (Some(g), Some(w)) if g == w => {
                        i += 1;
                        k += 1;
                        continue;
                    }
                    (Some(g), Some(w)) if g < w => {
                        i += 1;
                        *g
                    }
                    (Some(g), None) => {
                        i += 1;
                        *g
                    }
                    (_, Some(w)) => {
                        k += 1;
                        *w
                    }
                    (None, None) => break,
                };
                if !unsure.contains(&(b as u32, odd)) {
                    return Err(format!(
                        "view {v} batch {b}: entry {odd} differs (GPU {} entries, CPU {})",
                        got.len(),
                        want.len()
                    ));
                }
                turned += 1;
            }
        }
    }
    Ok(turned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_match_the_wgsl() {
        assert_eq!(std::mem::size_of::<View>(), 144);
        assert_eq!(std::mem::size_of::<Params>(), 32 + 16 * 144);
    }

    #[test]
    fn planes_of_a_projection_face_inward() {
        // An identity "projection": the cube -1..1 in x and y, 0..1 in z.
        let mut m = [0f32; 16];
        (m[0], m[5], m[10], m[15]) = (1.0, 1.0, 1.0, 1.0);
        let v = View::new(&m, [0.0; 3], 0, 0, 0);
        assert!(v.touches([0.0, 0.0, 0.5, 0.1]));
        assert!(v.touches([1.05, 0.0, 0.5, 0.1]), "across the right plane");
        assert!(!v.touches([1.2, 0.0, 0.5, 0.1]));
        assert!(!v.touches([0.0, 0.0, -0.2, 0.1]) && !v.touches([0.0, 0.0, 1.2, 0.1]));
        assert!(!v.touches([0.0, -1.3, 0.5, 0.1]));
    }

    #[test]
    fn a_box_reaches_in_wherever_a_sphere_in_it_is_seen() {
        // A real camera's planes, turned off the axes.
        let view = crate::lot::look_at([30.0, 18.0, -12.0], [4.0, 1.0, 6.0]);
        let proj = crate::lot::perspective(0.8, 16.0 / 9.0, 0.1, 400.0);
        let m = crate::lot::mul(&proj, &view);
        let v = View::new(
            &std::array::from_fn(|i| m[i / 4][i % 4]),
            [30.0, 18.0, -12.0],
            0,
            0,
            0,
        );
        let mut dice = client_base::noise::mulberry32(7.0);
        let mut seen = 0;
        for _ in 0..4000 {
            let mut at = || (dice.next() as f32 - 0.5) * 160.0;
            let (c, r) = ([at(), at() * 0.2, at()], at().abs() * 0.05 + 0.1);
            let own = [
                [c[0] - r, c[1] - r, c[2] - r],
                [c[0] + r, c[1] + r, c[2] + r],
            ];
            // (And a box that holds more than the sphere.)
            let wide = [
                [c[0] - r - 3.0, c[1] - r, c[2] - r - 1.0],
                [c[0] + r, c[1] + r + 2.0, c[2] + r],
            ];
            if v.touches([c[0], c[1], c[2], r]) {
                seen += 1;
                assert!(v.reach(&own) >= 0.0 && v.reach(&wide) >= 0.0, "{c:?} {r}");
            }
            assert_eq!(
                v.reach_sphere([c[0], c[1], c[2], r]) >= 0.0,
                v.touches([c[0], c[1], c[2], r])
            );
        }
        assert!((400..3600).contains(&seen), "{seen} of 4000 seen");
        // Far outside one plane: that far out. Nothing: never in.
        assert!(v.reach(&[[500.0, 0.0, 500.0], [501.0, 1.0, 501.0]]) < -100.0);
        assert_eq!(
            v.reach(&[[f32::INFINITY; 3], [f32::NEG_INFINITY; 3]]),
            f32::NEG_INFINITY
        );
        assert_eq!(v.reach_sphere([0.0, 0.0, 0.0, -1.0]), f32::NEG_INFINITY);
    }
}
