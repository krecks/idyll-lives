//! The lawn on the GPU (H-05, R-14): what `wgsl/grass.wgsl` and `wgsl/ground.wgsl` read (`Maps`: the lawn's block,
//! the grass field's maps, the gusts, the first seven bindings of the `ground` and `lawn` layouts' group 3), the
//! blades drawn (`grass::Blades`: chosen by the compute pass), and for a world without a ground of tiles (R-13's is a
//! big world's) a stand-in ground mesh in the terrain format round the viewed lot.

use crate::device::Gpu;
use crate::frame::Frame;
use crate::gpu::cull::View;
use crate::grass::{self, Blades, Census, Sent};
use crate::pipelines::{self, Layouts, Pass, Set};
use bytemuck::{Pod, Zeroable};
use client_base::protocol_world::WorldStructure;
use client_base::quality::GrassQuality;
use client_scene::nature::decor::WIND;
use client_scene::nature::grass::{GRASS, GRASS_PUSHERS, GrassField, GrassPusher, gust_noise};
use client_scene::nature::{LawnChange, LawnMask};
use wgpu::util::DeviceExt;

/// The share of the lawn map's tone a thinner lawn shows (`THIN_LAWN_TONE`).
const THIN_LAWN_TONE: f32 = 0.65;

/// The lawn's block (`wgsl/lib/lawn.wgsl` `Lawn`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LawnBlock {
    pub wind: [f32; 4],
    pub eye: [f32; 4],
    pub area: [f32; 4],
    pub town: [f32; 4],
    /// x: the preset's share of the blades, y: the share of the lawn map's tone; zw: the blades' window's corner.
    pub look: [f32; 4],
    pub pads: [f32; 4],
    /// x: the stand-in ground's material row, y: its flags; z: the blades' window's side (cells).
    pub ground: [u32; 4],
    pub push: [[f32; 4]; GRASS_PUSHERS],
}

/// A terrain vertex (`pipelines.rs` `Vertex::Terrain`, 20 B): position, normal (snorm8), the land's colour (sRGB) with
/// its lawn share in alpha.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct TerrainVertex {
    pub position: [f32; 3],
    pub normal: [i8; 4],
    pub colour: [u8; 4],
}

/// A ground mesh in the terrain format.
#[derive(Clone, Debug, Default)]
pub struct Ground {
    pub vertices: Vec<TerrainVertex>,
    pub indices: Vec<u32>,
}

/// A grid of `quads` × `quads` squares of `step` m from (x0, z0), its heights and colours from `shade` (positions x, y,
/// z in, heights set in place; RGBA sRGB colours out, lawn in alpha: `Painter::shade_terrain`'s contract), lowered by
/// `datum`.
pub fn ground_grid(
    [x0, z0]: [f32; 2],
    step: f32,
    quads: usize,
    datum: f32,
    shade: impl FnOnce(&mut [f32]) -> Vec<f32>,
) -> Ground {
    let n = quads + 1;
    let mut positions = Vec::with_capacity(n * n * 3);
    for j in 0..n {
        for i in 0..n {
            positions.extend([x0 + i as f32 * step, 0.0, z0 + j as f32 * step]);
        }
    }
    let colours = shade(&mut positions);
    let height = |i: usize, j: usize| positions[(j.min(quads) * n + i.min(quads)) * 3 + 1];
    let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
    let mut vertices = Vec::with_capacity(n * n);
    for j in 0..n {
        for i in 0..n {
            // (Central differences inside, one-sided at the edges.)
            let (i0, i1, j0, j1) = (i.saturating_sub(1), i + 1, j.saturating_sub(1), j + 1);
            let dx = (height(i1, j) - height(i0, j)) / ((i1.min(quads) - i0) as f32 * step);
            let dz = (height(i, j1) - height(i, j0)) / ((j1.min(quads) - j0) as f32 * step);
            let l = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
            let snorm = |v: f32| (v * 127.0).round() as i8;
            let k = j * n + i;
            vertices.push(TerrainVertex {
                position: [
                    positions[k * 3],
                    positions[k * 3 + 1] - datum,
                    positions[k * 3 + 2],
                ],
                normal: [snorm(-dx * l), snorm(l), snorm(-dz * l), 0],
                colour: std::array::from_fn(|c| byte(colours[k * 4 + c])),
            });
        }
    }
    let mut indices = Vec::with_capacity(quads * quads * 6);
    for j in 0..quads {
        for i in 0..quads {
            let a = (j * n + i) as u32;
            let (b, c, d) = (a + 1, a + n as u32, a + n as u32 + 1);
            // (Wound as `Scene::ground`'s rectangle: its front up.)
            indices.extend([a, b, d, a, d, c]);
        }
    }
    Ground { vertices, indices }
}

/// The lots the ground leaves out on a land the town follows (`pads.rs` `pad_mask`): a byte a metre, `w` × `d` from
/// the world's corner.
pub struct PadMask {
    pub bytes: Vec<u8>,
    pub w: u32,
    pub d: u32,
}

/// What a lawn is made of: the grass field (its town mask made: `grass_field` or `with_town_grass`), the ground mesh,
/// the ground's material row, the lots left out (a land the town follows).
pub struct LawnParts {
    pub field: GrassField,
    pub ground: Ground,
    pub slot: u16,
    pub pads: Option<PadMask>,
}

/// An RGBA8 or R(G)8 level `bpp` bytes a texel, `w` × `h`, halved by a 2 × 2 box (as WebGL's `generateMipmap`
/// averages the stored bytes); odd edges repeat their last texel.
fn half(level: &[u8], w: u32, h: u32, bpp: usize) -> (Vec<u8>, u32, u32) {
    let (hw, hh) = ((w / 2).max(1), (h / 2).max(1));
    let mut out = vec![0u8; (hw * hh) as usize * bpp];
    for j in 0..hh {
        for i in 0..hw {
            for c in 0..bpp {
                let at = |x: u32, y: u32| {
                    u32::from(level[((y.min(h - 1) * w + x.min(w - 1)) as usize) * bpp + c])
                };
                let sum = at(i * 2, j * 2)
                    + at(i * 2 + 1, j * 2)
                    + at(i * 2, j * 2 + 1)
                    + at(i * 2 + 1, j * 2 + 1);
                out[(j * hw + i) as usize * bpp + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    (out, hw, hh)
}

/// The texels of `child` (`half` of `parent`) that parent texels `r` (inclusive) reach, worked out again as `half`
/// does; says them.
fn half_in(
    parent: &[u8],
    (pw, ph): (u32, u32),
    child: &mut [u8],
    (lw, lh): (u32, u32),
    r: [u32; 4],
    bpp: usize,
) -> [u32; 4] {
    // (An odd level's last texel reaches no half: clamped, the rect stays whole.)
    let r = [
        (r[0] / 2).min(lw - 1),
        (r[1] / 2).min(lh - 1),
        (r[2] / 2).min(lw - 1),
        (r[3] / 2).min(lh - 1),
    ];
    for j in r[1]..=r[3] {
        for i in r[0]..=r[2] {
            for c in 0..bpp {
                let at = |x: u32, y: u32| {
                    u32::from(parent[((y.min(ph - 1) * pw + x.min(pw - 1)) as usize) * bpp + c])
                };
                let sum = at(i * 2, j * 2)
                    + at(i * 2 + 1, j * 2)
                    + at(i * 2, j * 2 + 1)
                    + at(i * 2 + 1, j * 2 + 1);
                child[((j * lw + i) as usize) * bpp + c] = ((sum + 2) / 4) as u8;
            }
        }
    }
    r
}

/// `data` (`bpp` bytes a texel) into `t`'s first level, and its halves into the levels it has after it.
fn write_levels(gpu: &Gpu, t: &wgpu::Texture, data: &[u8], bpp: usize) {
    let (mut level, mut lw, mut lh) = (data.to_vec(), t.width(), t.height());
    for l in 0..t.mip_level_count() {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: t,
                mip_level: l,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &level,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(lw * bpp as u32),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: lw,
                height: lh,
                depth_or_array_layers: 1,
            },
        );
        if l + 1 < t.mip_level_count() {
            (level, lw, lh) = half(&level, lw, lh, bpp);
        }
    }
}

/// Texels `r` (inclusive: across, down, across, down) of `data` (RGBA, `w` texels a row) into level `level` of `t`.
fn write_rect(gpu: &Gpu, t: &wgpu::Texture, level: u32, data: &[u8], w: u32, r: [u32; 4]) {
    let (rw, rh) = (r[2] - r[0] + 1, r[3] - r[1] + 1);
    let mut rows = Vec::with_capacity((rw * rh * 4) as usize);
    for j in r[1]..=r[3] {
        let at = ((j * w + r[0]) * 4) as usize;
        rows.extend_from_slice(&data[at..at + (rw * 4) as usize]);
    }
    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: t,
            mip_level: level,
            origin: wgpu::Origin3d {
                x: r[0],
                y: r[1],
                z: 0,
            },
            aspect: wgpu::TextureAspect::All,
        },
        &rows,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(rw * 4),
            rows_per_image: None,
        },
        wgpu::Extent3d {
            width: rw,
            height: rh,
            depth_or_array_layers: 1,
        },
    );
}

/// A 2D texture of `format` from `data` (`bpp` bytes a texel), with its whole mip chain if `mips`.
fn texture(
    gpu: &Gpu,
    label: &str,
    format: wgpu::TextureFormat,
    (w, h): (u32, u32),
    data: &[u8],
    bpp: usize,
    mips: bool,
) -> wgpu::Texture {
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: if mips {
            32 - w.max(h).leading_zeros()
        } else {
            1
        },
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        // (Read back by the tests.)
        usage: wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_DST
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    write_levels(gpu, &t, data, bpp);
    t
}

/// The town's mask and the ground's shade as the town texture has them (two bytes a texel), over the texels `rect`
/// (x, y, across, down).
pub(crate) fn town_bytes(field: &GrassField, [x, y, w, h]: [u32; 4]) -> Vec<u8> {
    let shaded = field.shade.len() == field.town.len();
    let mut out = Vec::with_capacity((w * h) as usize * 2);
    for j in y..y + h {
        for i in x..x + w {
            let k = j as usize * field.town_w + i as usize;
            out.extend([field.town[k], if shaded { field.shade[k] } else { 0 }]);
        }
    }
    out
}

/// The town's mask (with the ground's shade) and the lawn's map as textures; without a town, one texel of no lawn
/// each (`pc/grass.ts` `noGrass`).
fn town_textures(gpu: &Gpu, field: Option<&GrassField>) -> [wgpu::Texture; 2] {
    use wgpu::TextureFormat as F;
    let none = || {
        texture(
            gpu,
            "no lawn map",
            F::Rgba8Unorm,
            (1, 1),
            &[128, 128, 0, 255],
            4,
            false,
        )
    };
    let Some(f) = field.filter(|f| !f.town.is_empty()) else {
        let town = texture(gpu, "no lawn town", F::Rg8Unorm, (1, 1), &[0, 0], 2, false);
        return [town, none()];
    };
    let (tw, td) = (f.town_w as u32, f.town_d as u32);
    let bytes = town_bytes(f, [0, 0, tw, td]);
    let town = texture(gpu, "lawn town", F::Rg8Unorm, (tw, td), &bytes, 2, false);
    let n = GRASS.town_texels as usize;
    let (lw, ld) = ((f.town_w / n).max(1), (f.town_d / n).max(1));
    let map = if f.lawn.len() == lw * ld * 4 {
        let size = (lw as u32, ld as u32);
        texture(gpu, "lawn map", F::Rgba8Unorm, size, &f.lawn, 4, true)
    } else {
        none()
    };
    [town, map]
}

/// What the lawn's shaders read (the first seven bindings of group 3 in the `ground` and `lawn` layouts: the block,
/// the field's colour, the town's mask, the lawn's map, the gusts, two samplers), and the stand-in's pad mask.
pub struct Maps {
    pub block: LawnBlock,
    pub(crate) buffer: wgpu::Buffer,
    /// The field's colour, the town's mask, the lawn's map.
    pub(crate) textures: [wgpu::Texture; 3],
    /// Theirs, the gusts' and the pad mask's.
    views: [wgpu::TextureView; 5],
    samplers: [wgpu::Sampler; 2],
    /// The lawn's map as last sent to the GPU (`refresh`: sent again only when it changed).
    pub(crate) lawn_sent: Vec<u8>,
    /// The colour's levels past the first (texels, width, height), kept once a part of it changed (`recoloured_in`).
    colour_levels: Vec<(Vec<u8>, u32, u32)>,
}

impl Maps {
    /// The maps of `field` at a preset's `quality` (None: no lawn: nothing grows and the ground is the land's own);
    /// `slot`: the stand-in ground's material row, `pads`: its pad mask.
    pub fn new(
        gpu: &Gpu,
        field: Option<&GrassField>,
        quality: &GrassQuality,
        slot: u16,
        pads: Option<&PadMask>,
    ) -> Maps {
        use wgpu::TextureFormat as F;
        let device = &gpu.device;
        let colour = match field {
            Some(f) => {
                let size = (f.w.max(1) as u32, f.d.max(1) as u32);
                texture(gpu, "lawn colour", F::Rgba8Unorm, size, &f.colour, 4, true)
            }
            None => texture(gpu, "no lawn", F::Rgba8Unorm, (1, 1), &[0; 4], 4, false),
        };
        let [town, map] = town_textures(gpu, field);
        let g = GRASS.gust.size as u32;
        let gust = texture(
            gpu,
            "lawn gust",
            F::R8Unorm,
            (g, g),
            &gust_noise(),
            1,
            false,
        );
        let pad_mask = match pads {
            Some(p) => {
                let size = (p.w.max(1), p.d.max(1));
                texture(gpu, "pad mask", F::R8Unorm, size, &p.bytes, 1, false)
            }
            None => texture(gpu, "no pads", F::R8Unorm, (1, 1), &[0], 1, false),
        };
        let clamp = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lawn clamp"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let repeat = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("lawn repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let mut block = LawnBlock {
            wind: [0.0, 1.0, WIND.dir[0] as f32, WIND.dir[1] as f32],
            eye: [0.0, 0.0, 0.0, quality.radius as f32],
            area: field.map_or([0.0, 0.0, 1.0, 1.0], |f| {
                [
                    f.x0 as f32,
                    f.z0 as f32,
                    1.0 / f.w.max(1) as f32,
                    1.0 / f.d.max(1) as f32,
                ]
            }),
            // (No town: its mask isn't read, nor the lawn's tone drawn.)
            town: [0.0, 0.0, -2.0, -1.0],
            look: [
                quality.density as f32,
                if quality.density < 1.0 {
                    THIN_LAWN_TONE
                } else {
                    1.0
                },
                0.0,
                0.0,
            ],
            pads: pads.map_or([0.0; 4], |p| [0.0, 0.0, p.w as f32, p.d as f32]),
            // (Its ground dug away over a basement in view.)
            ground: [u32::from(slot), crate::rooms::flags::DIG, 0, 0],
            push: [[0.0; 4]; GRASS_PUSHERS],
        };
        if let Some(f) = field {
            block.town = town_block(f);
        }
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lawn block"),
            contents: bytemuck::bytes_of(&block),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let view = |t: &wgpu::Texture| t.create_view(&Default::default());
        Maps {
            block,
            buffer,
            views: [
                view(&colour),
                view(&town),
                view(&map),
                view(&gust),
                view(&pad_mask),
            ],
            textures: [colour, town, map],
            samplers: [clamp, repeat],
            lawn_sent: field.map_or_else(Vec::new, |f| f.lawn.clone()),
            colour_levels: Vec::new(),
        }
    }

    /// The town's mask and the lawn's map made again for `field`'s town (another size), and the block's town.
    pub(crate) fn set_town(&mut self, gpu: &Gpu, field: &GrassField) {
        let [town, map] = town_textures(gpu, Some(field));
        self.views[1] = town.create_view(&Default::default());
        self.views[2] = map.create_view(&Default::default());
        [self.textures[1], self.textures[2]] = [town, map];
        self.lawn_sent.clone_from(&field.lawn);
        self.block.town = town_block(field);
    }

    /// The lawn's map sent whole, its mips made from it (a map of the texture's size).
    pub(crate) fn write_lawn(&self, gpu: &Gpu, field: &GrassField) {
        write_levels(gpu, &self.textures[2], &field.lawn, 4);
    }

    /// The land's colour changed under the lawn (the land's brushes: `GrassField.colour`): up to the GPU, whole.
    pub fn recoloured(&mut self, gpu: &Gpu, field: &GrassField) {
        write_levels(gpu, &self.textures[0], &field.colour, 4);
        self.colour_levels.clear();
    }

    /// Only the field's colour texels in `rect` (inclusive: across, down, across, down) changed: those sent, and each
    /// level's texels they reach worked out again from the level before as `half` does (the levels kept: made whole
    /// the first time). A land stroke's few metres, not the whole field's mip chain made and sent again.
    pub fn recoloured_in(&mut self, gpu: &Gpu, field: &GrassField, rect: [usize; 4]) {
        let t = &self.textures[0];
        let (w, h) = (t.width(), t.height());
        if self.colour_levels.is_empty() {
            let (mut level, mut lw, mut lh) = (field.colour.clone(), w, h);
            for _ in 1..t.mip_level_count() {
                (level, lw, lh) = half(&level, lw, lh, 4);
                self.colour_levels.push((level.clone(), lw, lh));
            }
        }
        let mut r = rect.map(|v| v as u32);
        write_rect(gpu, t, 0, &field.colour, w, r);
        let (mut pw, mut ph) = (w, h);
        for l in 1..t.mip_level_count() as usize {
            let (done, rest) = self.colour_levels.split_at_mut(l - 1);
            let parent: &[u8] = if l == 1 {
                &field.colour
            } else {
                &done[l - 2].0
            };
            let (child, lw, lh) = (&mut rest[0].0, rest[0].1, rest[0].2);
            r = half_in(parent, (pw, ph), child, (lw, lh), r, 4);
            write_rect(gpu, t, l as u32, child, lw, r);
            (pw, ph) = (lw, lh);
        }
    }

    /// Bindings 0 to 6 of group 3 (`wgsl/lib/lawn.wgsl`).
    pub fn entries(&self) -> Vec<wgpu::BindGroupEntry<'_>> {
        use wgpu::BindingResource as R;
        let mut resources = vec![self.buffer.as_entire_binding()];
        resources.extend(self.views[..4].iter().map(R::TextureView));
        resources.extend(self.samplers.iter().map(R::Sampler));
        resources
            .into_iter()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect()
    }
}

/// The block's `town` of a field: its town's ground (m) and from how far round it to how far the lawn's tone fades.
fn town_block(f: &GrassField) -> [f32; 4] {
    let n = GRASS.town_texels as usize;
    [
        (f.town_w / n) as f32,
        (f.town_d / n) as f32,
        f.margin as f32,
        (f.margin + GRASS.tone_fade) as f32,
    ]
}

/// The lawn's GPU side: its maps, its blades and the stand-in's ground.
pub struct Lawn {
    pub maps: Maps,
    /// The grass field drawn (the land's brushes change it in place, then `land_changed`).
    pub field: GrassField,
    quality: GrassQuality,
    blades: Blades,
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    ground: (wgpu::Buffer, wgpu::Buffer, u32),
    ground_main: Option<wgpu::RenderPipeline>,
    ground_pre: Option<wgpu::RenderPipeline>,
    grass: Option<wgpu::RenderPipeline>,
    /// The patches with grass or their ground changed: the blades' window is written again.
    stale: bool,
    /// The view last framed (the census's).
    view: Option<View>,
    /// `?diag=nograss`: no blades (the ground keeps the lawn's look).
    pub hidden: bool,
    /// `?diag=nonature`: neither the blades nor the stand-in's ground.
    pub off: bool,
}

impl Lawn {
    /// The lawn of `parts`, drawn at the preset's `quality`.
    pub fn new(
        gpu: &Gpu,
        layouts: &Layouts,
        set: &Set,
        parts: LawnParts,
        quality: GrassQuality,
    ) -> Lawn {
        let LawnParts {
            field,
            ground,
            slot,
            pads,
        } = parts;
        let device = &gpu.device;
        let maps = Maps::new(gpu, Some(&field), &quality, slot, pads.as_ref());
        let steps = grass::STEPS.map(|(name, ..)| {
            set.compute(pipelines::find_compute(name).expect("the grass cull's rows"))
        });
        let blades = Blades::new(gpu, steps, quality);
        let vb = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lawn ground"),
            contents: bytemuck::cast_slice(&ground.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let ib = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lawn ground indices"),
            contents: bytemuck::cast_slice(&ground.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let row = |name: &str, pass: Pass| pipelines::find(name, pass).map(|r| set.render(r));
        let ground_name = if pads.is_some() {
            "stand_pads"
        } else {
            "stand_lawn"
        };
        let group = group(gpu, &layouts.lawn, &maps, &blades);
        Lawn {
            maps,
            field,
            quality,
            blades,
            layout: layouts.lawn.clone(),
            group,
            ground: (vb, ib, ground.indices.len() as u32),
            ground_main: row(ground_name, Pass::Main).filter(|_| !ground.indices.is_empty()),
            ground_pre: if set.key.prepass && !ground.indices.is_empty() {
                row(ground_name, Pass::Prepass)
            } else {
                None
            },
            grass: row("grass", Pass::Main),
            stale: true,
            view: None,
            hidden: false,
            off: false,
        }
    }

    /// Each drawn frame, before the frame's compute pass: the block (the eye, the wind's clock at the shown clock,
    /// the blades' window) and what the cull is asked. `wind`: the wind's strength (`Lot::wind`; 0 still).
    pub fn frame(&mut self, frame: &mut Frame, eye: [f32; 3], view_proj: &[f32; 16], wind: f32) {
        self.hidden = frame.diag.has("nograss");
        self.off = frame.diag.has("nonature");
        let view = View::new(view_proj, eye, 0, 0, 0);
        self.view = Some(view);
        let stale = std::mem::take(&mut self.stale);
        let corner = self.blades.frame(
            |buffer, offset, data| frame.write(buffer, offset, data),
            &self.field,
            &view,
            stale,
        );
        let block = &mut self.maps.block;
        block.eye = [eye[0], eye[1], eye[2], self.quality.radius as f32];
        block.wind[0] = frame.wind_s as f32;
        block.wind[1] = wind;
        [block.look[2], block.look[3]] = corner;
        block.ground[2] = self.blades.side();
        frame.write(&self.maps.buffer, 0, bytemuck::bytes_of(block));
    }

    /// The blades' cull, in the frame's compute pass (after `frame`).
    pub fn dispatch(&self, pass: &mut wgpu::ComputePass) {
        if !self.hidden && !self.off && self.grass.is_some() {
            self.blades.dispatch(pass);
        }
    }

    /// Draws the stand-in's ground and, in the colour pass, the blades into `pass` with the scene's groups 0 to 2
    /// (`groups`); `prepass`: the depth pre-pass (the ground alone). Returns the draws made.
    pub fn draw(
        &self,
        pass: &mut wgpu::RenderPass,
        groups: [&wgpu::BindGroup; 3],
        prepass: bool,
    ) -> u32 {
        if self.off {
            return 0;
        }
        let ground = if prepass {
            &self.ground_pre
        } else {
            &self.ground_main
        };
        let mut draws = 0;
        for (i, g) in groups.iter().enumerate() {
            pass.set_bind_group(i as u32, *g, &[]);
        }
        pass.set_bind_group(3, &self.group, &[]);
        if let Some(pipeline) = ground {
            pass.set_pipeline(pipeline);
            pass.set_vertex_buffer(0, self.ground.0.slice(..));
            pass.set_index_buffer(self.ground.1.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..self.ground.2, 0, 0..1);
            draws += 1;
        }
        if let (false, false, Some(grass)) = (prepass, self.hidden, &self.grass) {
            pass.set_pipeline(grass);
            draws += self.blades.draw(pass);
        }
        draws
    }

    /// The lawn grows as the lot is now (`Maps::refresh`). Says what it sent: when `remade`, whoever binds the maps
    /// (the ground's group: `Ground::regroup`) binds them again.
    pub fn refresh(
        &mut self,
        gpu: &Gpu,
        world: &WorldStructure,
        mask: Option<&LawnMask>,
        bare: Option<&[u8]>,
        change: Option<&LawnChange>,
    ) -> Sent {
        let sent = self
            .maps
            .refresh(gpu, &mut self.field, world, mask, bare, change);
        if sent.remade {
            self.group = group(gpu, &self.layout, &self.maps, &self.blades);
        }
        self.stale |= sent != Sent::default();
        sent
    }

    /// The land under it changed (the land's brushes): its heights (`field.ground`, changed in place) are read again
    /// by the cull; `colour`: its colour texture's texels changed too (`field.colour`), up to the GPU.
    pub fn land_changed(&mut self, gpu: &Gpu, colour: bool) {
        if colour {
            self.maps.recoloured(gpu, &self.field);
        }
        self.stale = true;
    }

    /// `land_changed` with only the colour texels in `rect` changed (inclusive: `recolour_grass`'s answer).
    pub fn recoloured_in(&mut self, gpu: &Gpu, rect: [usize; 4]) {
        self.maps.recoloured_in(gpu, &self.field, rect);
        self.stale = true;
    }

    /// The residents pushing the grass aside (the nearest first).
    pub fn set_pushers(&mut self, pushers: &[GrassPusher]) {
        self.maps.set_pushers(pushers);
    }

    /// What the grass of the view last framed costs in vertex work, by the CPU's rule (a bench build's report).
    pub fn census(&self) -> Option<Census> {
        let view = self.view.as_ref()?;
        Some(grass::census(&self.field, view, &self.quality))
    }

    /// The blades' buffers, in bytes.
    pub fn bytes(&self) -> u64 {
        self.blades.bytes()
    }
}

/// The lawn layout's group 3: the maps, the stand-in's pad mask, the blades' bunches and window.
fn group(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    maps: &Maps,
    blades: &Blades,
) -> wgpu::BindGroup {
    let mut entries = maps.entries();
    entries.push(wgpu::BindGroupEntry {
        binding: 7,
        resource: wgpu::BindingResource::TextureView(&maps.views[4]),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 8,
        resource: blades.bunches.as_entire_binding(),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 9,
        resource: blades.window.as_entire_binding(),
    });
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("lawn"),
        layout,
        entries: &entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_halved_again_is_the_whole_halved() {
        let (w, h) = (13u32, 9u32);
        let mut level: Vec<u8> = (0..w * h * 4).map(|i| (i * 37 % 251) as u8).collect();
        let (mut child, lw, lh) = half(&level, w, h, 4);
        for (j, i) in [(3, 4), (3, 5), (4, 4), (8, 12)] {
            level[((j * w + i) * 4) as usize] ^= 0xff;
        }
        half_in(&level, (w, h), &mut child, (lw, lh), [4, 3, 5, 4], 4);
        half_in(&level, (w, h), &mut child, (lw, lh), [12, 8, 12, 8], 4);
        assert_eq!(child, half(&level, w, h, 4).0);
    }

    #[test]
    fn a_grid_faces_up_and_takes_its_shading() {
        let g = ground_grid([0.0, 0.0], 2.0, 2, 1.0, |p| {
            for c in p.chunks_mut(3) {
                c[1] = c[0] * 0.5;
            }
            vec![0.5; p.len() / 3 * 4]
        });
        assert_eq!(g.vertices.len(), 9);
        assert_eq!(g.indices.len(), 24);
        // A slope of 0.5 along x, lowered by the datum.
        let v = g.vertices[4];
        assert_eq!(v.position, [2.0, 0.0, 2.0]);
        assert!(
            v.normal[0] < 0 && v.normal[1] > 100 && v.normal[2] == 0,
            "{:?}",
            v.normal
        );
        assert_eq!(v.colour, [128; 4]);
        // Each triangle's face is up (+y), as the back-face cull keeps it seen from above.
        for t in g.indices.chunks(3) {
            let [a, b, c] = [t[0], t[1], t[2]].map(|i| g.vertices[i as usize].position);
            let (u, w) = ([b[0] - a[0], b[2] - a[2]], [c[0] - a[0], c[2] - a[2]]);
            assert!(u[1] * w[0] - u[0] * w[1] < 0.0, "{t:?}");
        }
    }

    #[test]
    fn mips_average_by_box() {
        let (l, w, h) = half(&[0, 100, 200, 255, 10, 10, 10, 10, 0, 0, 0, 0], 3, 2, 2);
        assert_eq!((w, h), (1, 1));
        assert_eq!(l, vec![53, 91]);
    }
}
