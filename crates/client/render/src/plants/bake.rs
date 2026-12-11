//! The trees' cards baked on the GPU: a tree's template drawn by the plants' own rows
//! (`wgsl/wind.wgsl`'s `bake` pass: the surfaces of the main pass into `rgba8unorm`, one sample) from `COLUMNS` sides
//! at each of `ROWS` heights, orthographically, a tile each of one target, in four bands: its base colour by day and
//! by night, its normals, and its occlusion, glossiness and leaf share (`frame.look.z`: `Output`); still, no veil, at
//! the origin (the leaves' tint at the hash's 0). The pixels are read back and made the card's four pictures
//! (`cards.rs`), which go into the card's layers of the lot's `card_maps`; its material row then takes its size.
//!
//! Drawn outside the frame's passes with the lot's vertex buffers, materials and maps, an instance and a visible list
//! of its own. A model takes a frame for each drawing (a second one framed to the tree) and one for each
//! picture: the frames go on meanwhile, the woods drawn as trees until their card is in.

use super::cards::{self, BANDS, COLUMNS, ELEVATIONS, HEIGHT, ROWS, TILE, WIDTH};
use crate::device::{Gpu, wgpu};
use crate::gpu::instances::{InstanceRow, flags};
use crate::lot::{Kind, Lot, MaterialRow, look_at, mul};
use crate::pipelines::{self, DEPTH, Layouts, Pass, Set};
use crate::units::{FrameBlock, Output};
use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Where the bake's cameras stand from the tree (m: far enough that the leaves' cut-out near the eye is off).
const DISTANCE: f32 = 120.0;
/// The views: a band's tiles.
const VIEWS: usize = COLUMNS * ROWS;
/// The plants' kinds, as `Baker::pipes` has their rows.
const KINDS: [(Kind, &str); 3] = [
    (Kind::Trunk, "trunk"),
    (Kind::Foliage, "foliage"),
    (Kind::Leaves, "leaves"),
];
const LEVELS: u32 = WIDTH.ilog2() + 1;

/// The cards' pictures' array for `cards` cards (four layers each, every level; one clear texel without cards),
/// its view, its sampler (linear, the nearer mipmap, clamped) and its bytes.
pub fn array(gpu: &Gpu, cards: usize) -> (wgpu::Texture, wgpu::TextureView, wgpu::Sampler, u64) {
    let (width, height, levels) = match cards {
        0 => (1, 1, 1),
        _ => (WIDTH as u32, HEIGHT as u32, LEVELS),
    };
    let layers = (cards * BANDS).max(1) as u32;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("tree cards"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("tree cards"),
        mag_filter: wgpu::FilterMode::Linear,
        min_filter: wgpu::FilterMode::Linear,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });
    let bytes: u64 = (0..levels)
        .map(|l| u64::from((width >> l).max(1) * (height >> l).max(1) * 4))
        .sum();
    (texture, view, sampler, bytes * u64::from(layers))
}

/// A read-back buffer for one drawing's pixels (every band).
fn staging_buffer(gpu: &Gpu) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("tree card pixels"),
        size: (WIDTH * HEIGHT * BANDS * 4) as u64,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// A card to bake: its place among the lot's cards (`Scene::cards`), its material slot, its tree's template and
/// that template's box.
#[derive(Clone, Copy, Debug)]
pub struct Job {
    pub card: usize,
    pub slot: u16,
    pub template: usize,
    pub bounds: ([f32; 3], [f32; 3]),
}

/// The card being baked.
struct Round {
    job: Job,
    middle: f32,
    half: f32,
    /// The first drawing (framed loosely): the next may be framed to the tree.
    first: bool,
    /// The read-back: 0 on its way, 1 mapped, 2 failed.
    back: Arc<AtomicU8>,
    /// The drawing's pixels once back, and the picture to make of them next.
    pixels: Option<Vec<u8>>,
    band: usize,
    /// Its read-back buffer (`Baker::staging`'s).
    staging: usize,
}

/// Cards drawn at once while the bake is `wide` (a town made behind a panel): each its own read-back buffer, the
/// drawings one after another on the queue (the target and the frames are written in its order).
const WIDE: usize = 4;

/// What bakes a lot's cards, a step a frame (`step`).
pub struct Baker {
    pipes: [Option<wgpu::RenderPipeline>; 3],
    colour: wgpu::Texture,
    colour_view: wgpu::TextureView,
    depth: wgpu::TextureView,
    /// A frame block a view and band, and their groups.
    frames: wgpu::Buffer,
    frame_groups: Vec<wgpu::BindGroup>,
    stride: usize,
    data: wgpu::BindGroup,
    /// The read-back buffers (one, `WIDE` while wide), and which are free.
    staging: Vec<wgpu::Buffer>,
    free: Vec<usize>,
    srgb: cards::Srgb,
    jobs: VecDeque<Job>,
    /// The cards being baked, oldest first (one at a time unless wide).
    now: VecDeque<Round>,
    /// The ms of this thread the bake took so far (`Gpu::hooks`' clock), and the most a step took.
    pub busy_ms: (f64, f64),
    /// Every drawing's framing (middle, half) and pixels as they came back.
    #[cfg(test)]
    pub(super) kept: Vec<(f32, f32, Vec<u8>)>,
}

impl Baker {
    /// A baker of `jobs` for `lot` (whose scene's templates and cards they name), its pipelines `set`'s.
    pub fn new(gpu: &Gpu, layouts: &Layouts, set: &Set, lot: &Lot, jobs: Vec<Job>) -> Baker {
        let pipes = KINDS.map(|(_, name)| pipelines::find(name, Pass::Bake).map(|r| set.render(r)));
        let texture = |format, usage| {
            gpu.device.create_texture(&wgpu::TextureDescriptor {
                texture_binding_view_dimension: None,
                label: Some("tree card bake"),
                size: wgpu::Extent3d {
                    width: WIDTH as u32,
                    height: (HEIGHT * BANDS) as u32,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };
        let attachment = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let colour = texture(
            wgpu::TextureFormat::Rgba8Unorm,
            attachment | wgpu::TextureUsages::COPY_SRC,
        );
        let depth = texture(DEPTH, attachment).create_view(&Default::default());
        let buffer = |label, size: usize, usage| {
            gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage,
                mapped_at_creation: false,
            })
        };
        let copied = wgpu::BufferUsages::COPY_DST;
        let stride = size_of::<FrameBlock>().next_multiple_of(256);
        let frames = buffer(
            "tree card frames",
            stride * VIEWS * BANDS,
            wgpu::BufferUsages::UNIFORM | copied,
        );
        let group = |layout, entries: &[wgpu::BindingResource]| {
            let entries: Vec<_> = entries
                .iter()
                .enumerate()
                .map(|(i, r)| wgpu::BindGroupEntry {
                    binding: i as u32,
                    resource: r.clone(),
                })
                .collect();
            gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tree card bake"),
                layout,
                entries: &entries,
            })
        };
        let frame_groups = (0..VIEWS * BANDS)
            .map(|k| {
                let binding = wgpu::BufferBinding {
                    buffer: &frames,
                    offset: (k * stride) as u64,
                    size: wgpu::BufferSize::new(size_of::<FrameBlock>() as u64),
                };
                group(&layouts.scene[0], &[wgpu::BindingResource::Buffer(binding)])
            })
            .collect();
        // The tree at the origin, as it is: one instance, first in its own visible list.
        let rows = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let instance = InstanceRow::new(rows, 0, flags::SHOWN | flags::NO_LAMPS);
        let storage = wgpu::BufferUsages::STORAGE | copied;
        let instances = buffer("tree card instance", size_of::<InstanceRow>(), storage);
        gpu.queue
            .write_buffer(&instances, 0, bytemuck::bytes_of(&instance));
        // (Zeroed: the instance's row.)
        let visible = buffer("tree card visible", 16, storage);
        let [materials, rooms, lamps, arena] = &lot.own;
        let data = group(
            &layouts.scene[1],
            &[
                instances,
                visible,
                materials.clone(),
                rooms.clone(),
                lamps.clone(),
                arena.clone(),
            ]
            .each_ref()
            .map(|b| b.as_entire_binding()),
        );
        let staging = vec![staging_buffer(gpu)];
        Baker {
            pipes,
            colour_view: colour.create_view(&Default::default()),
            colour,
            depth,
            frames,
            frame_groups,
            stride,
            data,
            staging,
            free: vec![0],
            srgb: cards::Srgb::default(),
            jobs: jobs.into(),
            now: VecDeque::new(),
            busy_ms: (0.0, 0.0),
            #[cfg(test)]
            kept: Vec::new(),
        }
    }

    /// Cards still to bake or baking.
    pub fn left(&self) -> usize {
        self.jobs.len() + self.now.len()
    }

    /// Whether the next step (`wide` or not) waits on the GPU: every card being baked waits for its drawing's pixels
    /// and no other may start (another step this frame does nothing).
    pub fn waiting(&self, wide: bool) -> bool {
        !self.now.is_empty()
            && self
                .now
                .iter()
                .all(|r| r.pixels.is_none() && r.back.load(Ordering::Acquire) == 0)
            && !(self.room(wide) && !self.jobs.is_empty())
    }

    /// Whether another card may start now.
    fn room(&self, wide: bool) -> bool {
        self.now.len() < if wide { WIDE } else { 1 }
    }

    /// The tree drawn with its card `half` m across round `middle`, and the pixels asked back.
    fn draw(
        &self,
        gpu: &Gpu,
        lot: &Lot,
        job: &Job,
        middle: f32,
        half: f32,
        staging: usize,
    ) -> Arc<AtomicU8> {
        // The frame as the lot last drew it, but still, with no veil, and what each band shows, encoded.
        let mut block = lot.block;
        block.plants[0] = 0.0;
        block.outdoor.veil_fade = [0.0; 4];
        let (near, far) = (1.0, DISTANCE * 2.0);
        let proj = [
            [1.0 / half, 0.0, 0.0, 0.0],
            [0.0, 1.0 / half, 0.0, 0.0],
            [0.0, 0.0, -1.0 / (far - near), 0.0],
            [0.0, 0.0, far / (far - near), 1.0],
        ];
        let mut frames = vec![0u8; self.stride * VIEWS * BANDS];
        for band in 0..BANDS {
            let output = [
                Output::Albedo,
                Output::Albedo,
                Output::Normals,
                Output::Surface,
            ][band];
            block.set_output(output, true);
            // (The leaves' tint by day, and in the second band by night.)
            block.sky[3] = if band == 1 { 0.0 } else { 1.0 };
            for (row, e) in ELEVATIONS.iter().enumerate() {
                for col in 0..COLUMNS {
                    let a = std::f32::consts::TAU * col as f32 / COLUMNS as f32;
                    let eye = [
                        a.cos() * e.cos() * DISTANCE,
                        middle + e.sin() * DISTANCE,
                        a.sin() * e.cos() * DISTANCE,
                    ];
                    block.view_proj = mul(&proj, &look_at(eye, [0.0, middle, 0.0]));
                    block.eye = [eye[0], eye[1], eye[2], 0.0];
                    let at = ((band * ROWS + row) * COLUMNS + col) * self.stride;
                    frames[at..at + size_of::<FrameBlock>()]
                        .copy_from_slice(bytemuck::bytes_of(&block));
                }
            }
        }
        gpu.queue.write_buffer(&self.frames, 0, &frames);
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("tree card bake"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.colour_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            let meshes = &lot.core.meshes;
            pass.set_bind_group(1, &self.data, &[]);
            pass.set_bind_group(2, lot.maps_group(), &[]);
            pass.set_vertex_buffer(0, meshes.vertices.buffer.slice(..));
            pass.set_index_buffer(meshes.indices.buffer.slice(..), wgpu::IndexFormat::Uint32);
            for (k, frame) in self.frame_groups.iter().enumerate() {
                let (x, y) = ((k % COLUMNS * TILE) as u32, (k / COLUMNS * TILE) as u32);
                pass.set_viewport(x as f32, y as f32, TILE as f32, TILE as f32, 0.0, 1.0);
                pass.set_scissor_rect(x, y, TILE as u32, TILE as u32);
                pass.set_bind_group(0, frame, &[]);
                for &(mesh, kind) in &lot.meshes[job.template] {
                    // shortcut: a tree's parts on other finishes than the plants' are left out of its card (no
                    // tree model has any); they need a `bake` pass on their rows.
                    let Some(pipe) = KINDS
                        .iter()
                        .position(|(k, _)| *k == kind)
                        .and_then(|k| self.pipes[k].as_ref())
                    else {
                        continue;
                    };
                    let row = meshes.row(mesh);
                    pass.set_pipeline(pipe);
                    pass.draw_indexed(
                        row.first_index..row.first_index + row.index_count,
                        row.base_vertex as i32,
                        0..1,
                    );
                }
            }
        }
        encoder.copy_texture_to_buffer(
            self.colour.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &self.staging[staging],
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(WIDTH as u32 * 4),
                    rows_per_image: None,
                },
            },
            self.colour.size(),
        );
        gpu.queue.submit([encoder.finish()]);
        let back = Arc::new(AtomicU8::new(0));
        let told = back.clone();
        self.staging[staging]
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                told.store(if result.is_ok() { 1 } else { 2 }, Ordering::Release);
            });
        back
    }

    /// A frame's step of the bake: the next card drawn, or its pixels taken, or a picture of them made and put in
    /// its layer. Some: that card (its place among the lot's cards) is whole, its row written.
    /// `wide`: up to `WIDE` cards drawn at once.
    pub fn step(&mut self, gpu: &Gpu, lot: &mut Lot, wide: bool) -> Option<usize> {
        let t0 = (gpu.hooks.now)();
        let done = self.advance(gpu, lot, wide);
        let ms = (gpu.hooks.now)() - t0;
        self.busy_ms = (self.busy_ms.0 + ms, self.busy_ms.1.max(ms));
        done
    }

    fn advance(&mut self, gpu: &Gpu, lot: &mut Lot, wide: bool) -> Option<usize> {
        // A picture of the oldest card whose pixels are in, first.
        if let Some(i) = self.now.iter().position(|r| r.pixels.is_some()) {
            return self.picture(gpu, lot, i);
        }
        // Else a drawing's pixels taken.
        if let Some(i) = self
            .now
            .iter()
            .position(|r| r.back.load(Ordering::Acquire) != 0)
        {
            let mut round = self.now.remove(i).expect("there");
            if self.take(gpu, lot, &mut round) {
                self.now.insert(i, round);
            } else {
                self.free.push(round.staging);
            }
            return None;
        }
        // Else another card drawn, where there is room.
        if self.room(wide)
            && let Some(job) = self.jobs.pop_front()
        {
            let staging = self.free.pop().unwrap_or_else(|| {
                self.staging.push(staging_buffer(gpu));
                self.staging.len() - 1
            });
            let (middle, half) = cards::loose(job.bounds.0, job.bounds.1);
            self.now.push_back(Round {
                back: self.draw(gpu, lot, &job, middle, half, staging),
                job,
                middle,
                half,
                first: true,
                pixels: None,
                band: 0,
                staging,
            });
        }
        None
    }

    /// A drawing's pixels, back: kept for the pictures, or the tree drawn again framed to them. False: the card is
    /// dropped (its pixels never came, or nothing was drawn: the model keeps its trees).
    fn take(&mut self, gpu: &Gpu, lot: &Lot, round: &mut Round) -> bool {
        if round.back.load(Ordering::Acquire) != 1 {
            return false;
        }
        let staging = &self.staging[round.staging];
        let pixels = staging.slice(..).get_mapped_range().map(|r| r.to_vec());
        staging.unmap();
        let Ok(pixels) = pixels else {
            return false;
        };
        #[cfg(test)]
        self.kept.push((round.middle, round.half, pixels.clone()));
        // Drawn once with room for any tree of its size, then again framed to the tree as those pictures show it.
        if round.first {
            round.first = false;
            let Some((drop, half)) = cards::fit(&pixels, round.half) else {
                return false;
            };
            if half < round.half * cards::FRAMED {
                (round.middle, round.half) = (round.middle - drop, half);
                round.back = self.draw(
                    gpu,
                    lot,
                    &round.job,
                    round.middle,
                    round.half,
                    round.staging,
                );
                return true;
            }
        }
        round.pixels = Some(pixels);
        true
    }

    /// A picture of card `i` (of `now`) made: its levels into its layer. Some: that was its last, the card is whole.
    fn picture(&mut self, gpu: &Gpu, lot: &mut Lot, i: usize) -> Option<usize> {
        let round = &mut self.now[i];
        let levels = cards::picture(round.pixels.as_ref()?, round.band, &self.srgb);
        let layer = (round.job.card * BANDS + round.band) as u32;
        for (level, texels) in levels.iter().enumerate() {
            let (w, h) = (
                (WIDTH >> level).max(1) as u32,
                (HEIGHT >> level).max(1) as u32,
            );
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &lot.cards,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                texels,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(w * 4),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        round.band += 1;
        if round.band < BANDS {
            return None;
        }
        let round = self.now.remove(i).expect("there");
        self.free.push(round.staging);
        // The card's size in its material row (`uv`: after `layers`), and the lot drawn again.
        let [e0, e1] = ELEVATIONS;
        gpu.queue.write_buffer(
            &lot.own[0],
            (usize::from(round.job.slot) * size_of::<MaterialRow>() + size_of::<[u32; 4]>()) as u64,
            bytemuck::bytes_of(&[round.half, round.middle, e0, e1]),
        );
        lot.touch();
        Some(round.job.card)
    }
}
