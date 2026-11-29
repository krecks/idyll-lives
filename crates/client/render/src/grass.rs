//! The lawn's blades chosen on the GPU, and the lawn's maps kept up as the lot changes (RUST-PLAN.md R-14; today's
//! `pc/grass.ts` `Grass.frame`, `refresh`, `setPushers`).
//!
//! **The cull** (`wgsl/grass_cull.wgsl`, in the frame's one compute pass). Today the CPU sorts the 2 m patches in view
//! into seven draws by distance, each a mesh with a fixed number of blades, and the vertex stage runs every blade of
//! the draw and collapses those past the share. Here the patches round the eye are a window of cells (`window`: the
//! ground under each and whether any grass grows, written when the eye crosses a patch or the field changes) and the
//! compute pass chooses: a cell in reach and in view gets exactly the blades the share at its nearest point asks for,
//! in bunches of `BUNCH`, in one of three classes (its blades' segments). The bunches are compacted in cell order
//! (no atomics: the same order every frame) into one list a class, and a class is one indexed indirect draw, an
//! instance a bunch (`wgsl/grass.wgsl`): a blade's vertices are shaded once each (7, 5 or 3, not 15, 9 or 3) and a
//! blade past the share is never emitted. `chosen` is the same rule on the CPU (the tests' reference, `census`).
//!
//! **The maps** (`lawn::Maps`): `refresh` grows the town's mask again where the lot changed and sends only the
//! rectangle round the changed texels; the lawn's map (with its mips) only when it changed; a town of another size
//! gets textures of its own.

use crate::device::Gpu;
use crate::gpu::cull::View;
use crate::lawn::{Maps, town_bytes};
use bytemuck::{Pod, Zeroable};
use client_base::protocol_world::WorldStructure;
use client_base::quality::GrassQuality;
use client_scene::ground_shade::{copy_rows, rect_bounds, tile_texels};
use client_scene::nature::grass::{
    GRASS, GRASS_PUSHERS, GrassField, GrassPusher, grass_lod, grass_lods, town_grass,
};
use client_scene::nature::{LawnChange, LawnMask};
use wgpu::util::DeviceExt;

/// The blades a bunch: an instance of a draw (`grass_cull.wgsl`, `grass.wgsl` `BUNCH`).
pub const BUNCH: u32 = 16;
/// The window's side at most (a row is a workgroup of the cull).
/// shortcut: a reach over 126 m (no preset has one: 90 at most) is cut off at the window's far sides; raise `ROW` in
/// both files (a workgroup holds 256) when a preset reaches further.
const ROW: u32 = 128;
/// The words before the lists in the bunches' buffer: each class's first.
const HEADS: u64 = 4;
/// The eye's room today's draws are chosen with (`pc/grass.ts` `SLACK`), kept in the segments' rule.
const SLACK: f32 = 0.4;
/// A patch's sphere (`pc/grass.ts`: `GRASS.patch * 0.75 + 0.4`).
const RADIUS: f32 = 1.9;
/// A cell's bunches at most (every blade of a patch).
const MOST: u64 = (448 / BUNCH) as u64;

/// What the cull is asked (`Params` in the WGSL).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Params {
    planes: [[f32; 4]; 6],
    eye: [f32; 4],
    at: [f32; 4],
    side: [u32; 4],
}

/// The window's side (cells) for blades reaching `radius` m: the patches the reach can touch from anywhere in the
/// eye's own.
pub fn side_of(radius: f64) -> u32 {
    ((radius * 2.0 / GRASS.patch).ceil() as u32 + 1).min(ROW)
}

/// The window's corner cell among the field's patches (it may lie outside them) for an eye at `eye`.
pub fn corner_of(field: &GrassField, eye: [f32; 3], radius: f64) -> [i64; 2] {
    let at = |e: f32, o: f64| ((f64::from(e) - radius - o) / GRASS.patch).floor() as i64;
    [at(eye[0], field.x0), at(eye[2], field.z0)]
}

/// The window's cells from corner cell `at`, row by row: each patch's ground (its height at its corner, its slopes)
/// and 1 where any grass grows (0 outside the field).
pub fn window(field: &GrassField, at: [i64; 2], side: u32, out: &mut Vec<[f32; 4]>) {
    out.clear();
    for j in 0..i64::from(side) {
        for i in 0..i64::from(side) {
            let (x, z) = (at[0] + i, at[1] + j);
            let inside = x >= 0 && z >= 0 && x < field.pw as i64 && z < field.pd as i64;
            out.push(if inside {
                let k = z as usize * field.pw + x as usize;
                let g = &field.ground[k * 3..k * 3 + 3];
                [g[0], g[1], g[2], f32::from(field.patches[k])]
            } else {
                [0.0; 4]
            });
        }
    }
}

/// The nearest class a preset draws (its `nearest` draw: 1 leaves out the curved, 3-segment blades).
fn nearest(q: &GrassQuality) -> u32 {
    (q.nearest as u32).min(2)
}

/// A window cell's class (2 bits) and bunches as the cull's `chosen` has them, 0 where nothing is drawn: `cell` its
/// ground and whether any grass grows, `corner` its corner (game xz), `view` the planes and the eye. `nudge`: the
/// distance and the sphere taken that much larger (a share; the GPU's sums round their own way).
fn chosen_near(cell: [f32; 4], corner: [f32; 2], view: &View, q: &GrassQuality, nudge: f32) -> u32 {
    if cell[3] < 0.5 {
        return 0;
    }
    let p = GRASS.patch as f32;
    let eye = view.eye;
    let mid = cell[0] + (cell[1] + cell[2]) * (p * 0.5);
    // Its nearest point: of its square, and as near in height as its slope brings a corner.
    let flat = |c: f32, e: f32| (c - e).max(e - (c + p)).max(0.0);
    let (dx, dz) = (flat(corner[0], eye[0]), flat(corner[1], eye[2]));
    let up = ((eye[1] - mid).abs() - (cell[1].abs() + cell[2].abs()) * (p * 0.5)).max(0.0);
    let d = (dx * dx + up * up + dz * dz).sqrt() * (1.0 + nudge);
    if d > q.radius as f32 {
        return 0;
    }
    let centre = [corner[0] + p * 0.5, mid + 0.15, corner[1] + p * 0.5];
    if !view.touches([centre[0], centre[1], centre[2], RADIUS * (1.0 + nudge)]) {
        return 0;
    }
    let per = GRASS.per_patch as f32;
    let share = |d: f32| (GRASS.near as f32 / d.max(0.001)).min(1.0) * q.density as f32 * per;
    // A blade is drawn while (its number + 0.5) / per_patch is under the share at its own root, never over this one.
    let blades = (share(d) - 0.5).ceil().clamp(0.0, per) as u32;
    let lods = grass_lods();
    let want = share(d - SLACK);
    let class = u32::from(want <= lods[1].blades as f32) + u32::from(want <= lods[2].blades as f32);
    class.max(nearest(q)) | (blades.div_ceil(BUNCH) << 2)
}

/// The cull's rule (see `chosen_near`).
pub fn chosen(cell: [f32; 4], corner: [f32; 2], view: &View, q: &GrassQuality) -> u32 {
    chosen_near(cell, corner, view, q, 0.0)
}

/// The three draws' indices: a bunch of `BUNCH` blades each, a quad a segment and the last a triangle to the tip (as
/// today's patch mesh), class after class. A class's vertex numbers start at `class << 8`: the vertex stage reads its
/// class, blade and corner from them. And each class's (first index, count).
pub fn bunch_indices() -> (Vec<u16>, [(u32, u32); 3]) {
    let mut list = Vec::new();
    let ranges = [0u16, 1, 2].map(|class| {
        let segments = 3 - class;
        let first = list.len() as u32;
        for b in 0..BUNCH as u16 {
            let base = (class << 8) + b * (2 * segments + 1);
            for s in 0..segments - 1 {
                let a = base + s * 2;
                list.extend([a, a + 1, a + 3, a, a + 3, a + 2]);
            }
            let top = base + (segments - 1) * 2;
            list.extend([top, top + 1, base + 2 * segments]);
        }
        (first, list.len() as u32 - first)
    });
    (list, ranges)
}

/// What a view's grass costs in vertex work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Census {
    /// The patches with blades drawn, and the bunches a class.
    pub patches: u32,
    pub bunches: [u32; 3],
    /// The vertices the draws shade (a blade's 7, 5 or 3) and their indices.
    pub vertices: u64,
    pub indices: u64,
    /// The same view drawn a patch at a time, as before the cull (every blade of the draw the patch's nearest point
    /// chooses, `GRASS.lods`, with the eye's slack): the vertex stage's runs without an index buffer (a blade's 15,
    /// 9 or 3: the Rust client before), and the meshes' vertices with one (7, 5 or 3: the TS client).
    pub before: [u64; 2],
}

/// The census of the view `view` over `field` at a preset's `q` (the CPU's rule: what the cull draws).
pub fn census(field: &GrassField, view: &View, q: &GrassQuality) -> Census {
    let side = side_of(q.radius);
    let eye = [view.eye[0], view.eye[1], view.eye[2]];
    let at = corner_of(field, eye, q.radius);
    let mut cells = Vec::new();
    window(field, at, side, &mut cells);
    let p = GRASS.patch as f32;
    let lods = grass_lods();
    let mut out = Census::default();
    for (k, cell) in cells.iter().enumerate() {
        let (i, j) = (i64::from(k as u32 % side), i64::from(k as u32 / side));
        let corner = [
            (field.x0 + (at[0] + i) as f64 * GRASS.patch) as f32,
            (field.z0 + (at[1] + j) as f64 * GRASS.patch) as f32,
        ];
        let c = chosen(*cell, corner, view, q);
        let (class, bunches) = ((c & 3) as usize, c >> 2);
        if bunches > 0 {
            let blades = u64::from(bunches * BUNCH);
            let segments = 3 - class as u64;
            out.patches += 1;
            out.bunches[class] += bunches;
            out.vertices += blades * (2 * segments + 1);
            out.indices += blades * (6 * segments - 3);
        }
        // Before: `pc/grass.ts` `Grass.frame`.
        if cell[3] < 0.5 {
            continue;
        }
        let mid = cell[0] + (cell[1] + cell[2]) * (p * 0.5);
        let flat = |c: f32, e: f32| (c - e).max(e - (c + p)).max(0.0);
        let (dx, dy, dz) = (
            flat(corner[0], eye[0]),
            eye[1] - mid,
            flat(corner[1], eye[2]),
        );
        let d = (dx * dx + dy * dy + dz * dz).sqrt();
        let sphere = [
            corner[0] + p * 0.5,
            mid + 0.15,
            corner[1] + p * 0.5,
            RADIUS + SLACK,
        ];
        if d > q.radius as f32 || !view.touches(sphere) {
            continue;
        }
        let lod = &lods[(q.nearest as usize)
            .max(grass_lod(f64::from(d - SLACK), q.density))
            .min(lods.len() - 1)];
        let segments = u64::from(lod.segments);
        out.before[0] += lod.blades as u64 * (6 * segments - 3);
        out.before[1] += lod.blades as u64 * (2 * segments + 1);
    }
    out
}

/// The cull's steps in order: their rows of the pipeline table, their entry points and the bindings each uses.
pub const STEPS: [(&str, &str, &[u32]); 3] = [
    ("grass_choose", "choose", &[0, 1, 2, 3]),
    ("grass_bases", "bases", &[0, 3, 4, 5]),
    ("grass_emit", "emit", &[0, 2, 3, 5]),
];

/// The blades' cull and draws on the GPU (see the file's comment).
pub struct Blades {
    quality: GrassQuality,
    side: u32,
    params: wgpu::Buffer,
    /// The window's cells (`grass.wgsl` reads a bunch's ground from them).
    pub window: wgpu::Buffer,
    cells: wgpu::Buffer,
    /// Each class's first, then the bunches (`grass.wgsl` `lawn_bunches`).
    pub bunches: wgpu::Buffer,
    args: wgpu::Buffer,
    indices: wgpu::Buffer,
    steps: [(wgpu::ComputePipeline, wgpu::BindGroup); 3],
    /// The window's corner cell as last written, and its cells.
    at: Option<[i64; 2]>,
    scratch: Vec<[f32; 4]>,
}

impl Blades {
    /// The blades at a preset's `quality`, on the pipelines of `STEPS`' rows in their order.
    pub fn new(gpu: &Gpu, pipelines: [wgpu::ComputePipeline; 3], quality: GrassQuality) -> Blades {
        let device = &gpu.device;
        let side = side_of(quality.radius);
        let cells = u64::from(side * side);
        let buffer = |label, size: u64, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let params = buffer(
            "grass cull",
            size_of::<Params>() as u64,
            U::UNIFORM | U::COPY_DST,
        );
        let window = buffer("grass window", cells * 16, U::STORAGE | U::COPY_DST);
        let chosen = buffer("grass cells", cells * 4, U::STORAGE | U::COPY_SRC);
        let rows = buffer("grass rows", u64::from(side) * 16, U::STORAGE);
        let bunches = buffer(
            "grass bunches",
            (HEADS + cells * MOST) * 4,
            U::STORAGE | U::COPY_SRC,
        );
        let (list, ranges) = bunch_indices();
        // (Index count, instance count (the cull's), first index, base vertex, first instance.)
        let words: Vec<u32> = ranges
            .iter()
            .flat_map(|&(first, count)| [count, 0, first, 0, 0])
            .collect();
        let args = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grass draws"),
            contents: bytemuck::cast_slice(&words),
            usage: U::STORAGE | U::INDIRECT | U::COPY_SRC,
        });
        let indices = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grass indices"),
            contents: bytemuck::cast_slice(&list),
            usage: U::INDEX,
        });
        let buffers = [&params, &window, &chosen, &rows, &args, &bunches];
        let mut pipelines = pipelines.into_iter();
        let steps = STEPS.map(|(_, _, bindings)| {
            let pipeline = pipelines.next().expect("three");
            let entries: Vec<_> = bindings
                .iter()
                .map(|b| wgpu::BindGroupEntry {
                    binding: *b,
                    resource: buffers[*b as usize].as_entire_binding(),
                })
                .collect();
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("grass cull"),
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
            });
            (pipeline, group)
        });
        Blades {
            quality,
            side,
            params,
            window,
            cells: chosen,
            bunches,
            args,
            indices,
            steps,
            at: None,
            scratch: Vec::new(),
        }
    }

    /// The window's side (cells).
    pub fn side(&self) -> u32 {
        self.side
    }

    /// The buffers the blades own, in bytes.
    pub fn bytes(&self) -> u64 {
        [&self.window, &self.cells, &self.bunches]
            .iter()
            .map(|b| b.size())
            .sum()
    }

    /// Each drawn frame, before `dispatch`: the cull's block, and the window where the eye crossed a patch or the
    /// field changed (`stale`), through `write`. Returns the window's corner (game xz).
    pub fn frame(
        &mut self,
        mut write: impl FnMut(&wgpu::Buffer, u64, &[u8]),
        field: &GrassField,
        view: &View,
        stale: bool,
    ) -> [f32; 2] {
        let q = &self.quality;
        let at = corner_of(field, [view.eye[0], view.eye[1], view.eye[2]], q.radius);
        if stale || self.at != Some(at) {
            self.at = Some(at);
            window(field, at, self.side, &mut self.scratch);
            write(&self.window, 0, bytemuck::cast_slice(&self.scratch));
        }
        let corner = [
            (field.x0 + at[0] as f64 * GRASS.patch) as f32,
            (field.z0 + at[1] as f64 * GRASS.patch) as f32,
        ];
        let params = Params {
            planes: view.planes,
            eye: [view.eye[0], view.eye[1], view.eye[2], q.radius as f32],
            at: [corner[0], corner[1], q.density as f32, nearest(q) as f32],
            side: [self.side, 0, 0, 0],
        };
        write(&self.params, 0, bytemuck::bytes_of(&params));
        corner
    }

    /// The cull's three dispatches, in the frame's compute pass.
    pub fn dispatch(&self, pass: &mut wgpu::ComputePass) {
        let eights = self.side.div_ceil(8);
        let across = [(1, self.side), (1, 1), (eights, eights)];
        for ((pipeline, group), (x, y)) in self.steps.iter().zip(across) {
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(x, y, 1);
        }
    }

    /// The classes' draws into `pass` (the grass's pipeline and groups set). Returns the draws made.
    pub fn draw(&self, pass: &mut wgpu::RenderPass) -> u32 {
        pass.set_index_buffer(self.indices.slice(..), wgpu::IndexFormat::Uint16);
        let first = nearest(&self.quality);
        for class in first..3 {
            pass.draw_indexed_indirect(&self.args, u64::from(class) * 20);
        }
        3 - first
    }
}

/// What a `refresh` sent to the GPU.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sent {
    /// The town's mask: the rectangle of texels sent (x, y, across, down).
    pub town: Option<[u32; 4]>,
    /// The lawn's map, whole (its mips are made from it).
    pub lawn: bool,
    /// A town of another size: the mask and the map are textures of their own (the groups that bind them are stale).
    pub remade: bool,
}

/// Whether `a` and `b` hold the same bytes (only within `tiles` if given: rectangles of `row` bytes a row, 4 a tile,
/// last ones included).
fn same_bytes(a: &[u8], b: &[u8], tiles: Option<&[[f64; 4]]>, row: usize) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let Some(tiles) = tiles else {
        return a == b;
    };
    tiles.iter().all(|[x0, z0, x1, z1]| {
        (*z0 as usize..=*z1 as usize).all(|z| {
            let range = z * row + *x0 as usize * 4..z * row + (*x1 as usize + 1) * 4;
            a.get(range.clone()) == b.get(range)
        })
    })
}

impl Maps {
    /// The lawn grows as the lot is now (rooms and furniture changed): `field`'s town mask again, where it changed
    /// (`mask`, `bare`: the world's `lawn_mask` and bare tiles, if the caller has them; `change`: what changed,
    /// `lawn_changes`), and up to the GPU what changed of it (`pc/grass.ts` `Grass.refresh`). Says what it sent.
    pub fn refresh(
        &mut self,
        gpu: &Gpu,
        field: &mut GrassField,
        world: &WorldStructure,
        mask: Option<&LawnMask>,
        bare: Option<&[u8]>,
        change: Option<&LawnChange>,
    ) -> Sent {
        let change = town_grass(field, world, mask, bare, change);
        let mut sent = Sent::default();
        // (Nothing on the ground changed, the field only taken as made for this world: nothing to send.)
        let none = |r: &Option<Vec<[f64; 4]>>| r.as_ref().is_some_and(Vec::is_empty);
        if none(&change.tiles) && none(&change.shade) {
            return sent;
        }
        let n = GRASS.town_texels;
        let (tw, td) = (field.town_w.max(1) as u32, field.town_d.max(1) as u32);
        let size = self.textures[1].size();
        if (size.width, size.height) != (tw, td) || field.town.is_empty() {
            // (A lot of another shape, even of the same area, needs a texture of its own.)
            self.set_town(gpu, field);
            sent.remade = true;
            return sent;
        }
        // The texels whose mask or shade changed (a thing bought: a few metres of a big world's millions).
        let rect = match (&change.tiles, &change.shade) {
            (Some(tiles), Some(shade)) => {
                let rects: Vec<_> = shade
                    .iter()
                    .copied()
                    .chain(tiles.iter().map(|r| tile_texels(*r, n)))
                    .collect();
                let b = rect_bounds(&rects);
                (!rects.is_empty()).then(|| {
                    let (x0, y0) = (b[0].max(0.0) as u32, b[1].max(0.0) as u32);
                    let (x1, y1) = ((b[2] as u32).min(tw - 1), (b[3] as u32).min(td - 1));
                    [x0, y0, x1 + 1 - x0, y1 + 1 - y0]
                })
            }
            _ => Some([0, 0, tw, td]),
        };
        if let Some([x, y, w, h]) = rect {
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &self.textures[1],
                    mip_level: 0,
                    origin: wgpu::Origin3d { x, y, z: 0 },
                    aspect: wgpu::TextureAspect::All,
                },
                &town_bytes(field, [x, y, w, h]),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 2),
                    rows_per_image: None,
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
            sent.town = rect;
        }
        // The lawn's map, whole (its mips are made from it), and only when it changed (where it could have): a
        // thing bought indoors leaves it be.
        let row = (field.town_w as f64 / n) as usize * 4;
        let tiles = change.tiles.as_deref();
        if !same_bytes(&field.lawn, &self.lawn_sent, tiles, row) {
            self.write_lawn(gpu, field);
            match tiles {
                Some(tiles) if self.lawn_sent.len() == field.lawn.len() => {
                    copy_rows(&field.lawn, &mut self.lawn_sent, tiles, row);
                }
                _ => self.lawn_sent.clone_from(&field.lawn),
            }
            sent.lawn = true;
        }
        sent
    }

    /// The residents pushing the grass aside (the nearest first; at most `GRASS_PUSHERS`), into the block.
    pub fn set_pushers(&mut self, pushers: &[GrassPusher]) {
        self.block.push = [[0.0; 4]; GRASS_PUSHERS];
        for (row, p) in self.block.push.iter_mut().zip(pushers) {
            *row = [p.x as f32, p.z as f32, p.strength as f32, 0.0];
        }
    }
}

#[cfg(test)]
mod tests;
