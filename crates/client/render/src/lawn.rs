//! The lawn on the GPU (H-05): what `wgsl/grass.wgsl` and `wgsl/ground.wgsl` read (the `ground` layout's group 3: the
//! lawn's block, the grass field's maps, the gusts, the pad mask, the blades' patches), and, until R-13's ground tiles
//! and R-14's compute-culled grass take over, a stand-in that draws them round the viewed lot: one ground mesh in the
//! terrain format and the blades' patches chosen on the CPU as today's `pc/grass.ts` `Grass.frame` does.

use crate::device::Gpu;
use crate::frame::Frame;
use crate::gpu::cull::View;
use crate::pipelines::{self, Layouts, Pass, Set};
use bytemuck::{Pod, Zeroable};
use client_base::quality::GrassQuality;
use client_scene::nature::decor::WIND;
use client_scene::nature::grass::{
    GRASS, GRASS_PUSHERS, GrassField, grass_lod, grass_lods, gust_noise,
};
use wgpu::util::DeviceExt;

/// How far the eye may move (m), and its view turn (its planes' normals), before the patches are chosen again
/// (`pc/grass.ts` `SLACK`, `TURN`).
const SLACK: f32 = 0.4;
const TURN: f32 = 0.006;
/// The share of the lawn map's tone a thinner lawn shows (`THIN_LAWN_TONE`).
const THIN_LAWN_TONE: f32 = 0.65;
/// The draws of `GRASS.lods`.
const LODS: usize = 7;

/// The lawn's block (`wgsl/lib/lawn.wgsl` `Lawn`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LawnBlock {
    pub wind: [f32; 4],
    pub eye: [f32; 4],
    pub area: [f32; 4],
    pub town: [f32; 4],
    pub look: [f32; 4],
    pub pads: [f32; 4],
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

/// The lawn's GPU side: its block, maps and patches, and the stand-in's ground and blade draws.
pub struct Lawn {
    block: LawnBlock,
    buffer: wgpu::Buffer,
    group: wgpu::BindGroup,
    patches: wgpu::Buffer,
    capacity: usize,
    field: GrassField,
    quality: GrassQuality,
    ground: (wgpu::Buffer, wgpu::Buffer, u32),
    ground_main: Option<wgpu::RenderPipeline>,
    ground_pre: Option<wgpu::RenderPipeline>,
    grass: Option<wgpu::RenderPipeline>,
    /// Per draw (`GRASS.lods`): its first patch in `patches` and how many.
    draws: [(u32, u32); LODS],
    /// Vertices a patch of each draw (blades × (6 · segments − 3)).
    vertices: [u32; LODS],
    /// The planes and eye the patches were last chosen for.
    last: Option<([[f32; 4]; 6], [f32; 3])>,
    rows: Vec<[f32; 8]>,
    /// `?diag=nograss`: no blades (the ground keeps the lawn's look).
    pub hidden: bool,
    /// `?diag=nonature`: neither the blades nor this ground (the flat stand-in under it shows: what they cost).
    pub off: bool,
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

/// A 2D texture of `format` from `data` (`bpp` bytes a texel), with its whole mip chain if `mips`.
fn texture(
    gpu: &Gpu,
    label: &str,
    format: wgpu::TextureFormat,
    (w, h): (u32, u32),
    data: &[u8],
    bpp: usize,
    mips: bool,
) -> wgpu::TextureView {
    let levels = if mips {
        32 - w.max(h).leading_zeros()
    } else {
        1
    };
    let t = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: levels,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let (mut level, mut lw, mut lh) = (data.to_vec(), w, h);
    for l in 0..levels {
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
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
        if l + 1 < levels {
            (level, lw, lh) = half(&level, lw, lh, bpp);
        }
    }
    t.create_view(&Default::default())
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
        use wgpu::TextureFormat as F;
        let device = &gpu.device;
        let n = GRASS.town_texels as usize;
        let colour = texture(
            gpu,
            "lawn colour",
            F::Rgba8Unorm,
            (field.w.max(1) as u32, field.d.max(1) as u32),
            &field.colour,
            4,
            true,
        );
        let (tw, td) = (field.town_w.max(1), field.town_d.max(1));
        let mut town_bytes = vec![0u8; tw * td * 2];
        if field.town.len() == tw * td {
            let shaded = field.shade.len() == field.town.len();
            for (i, m) in field.town.iter().enumerate() {
                town_bytes[i * 2] = *m;
                town_bytes[i * 2 + 1] = if shaded { field.shade[i] } else { 0 };
            }
        }
        let town = texture(
            gpu,
            "lawn town",
            F::Rg8Unorm,
            (tw as u32, td as u32),
            &town_bytes,
            2,
            false,
        );
        let (lw, ld) = ((field.town_w / n).max(1), (field.town_d / n).max(1));
        let none = [128, 128, 0, 255];
        let map_bytes = if field.lawn.len() == lw * ld * 4 {
            &field.lawn[..]
        } else {
            &none[..]
        };
        let map_size = if map_bytes.len() == 4 {
            (1, 1)
        } else {
            (lw as u32, ld as u32)
        };
        let map = texture(gpu, "lawn map", F::Rgba8Unorm, map_size, map_bytes, 4, true);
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
        let pad_area = pads
            .as_ref()
            .map_or([0.0; 4], |p| [0.0, 0.0, p.w as f32, p.d as f32]);
        let pads_view = match &pads {
            Some(p) => texture(
                gpu,
                "pad mask",
                F::R8Unorm,
                (p.w.max(1), p.d.max(1)),
                &p.bytes,
                1,
                false,
            ),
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
        let block = LawnBlock {
            wind: [0.0, 1.0, WIND.dir[0] as f32, WIND.dir[1] as f32],
            eye: [0.0, 0.0, 0.0, quality.radius as f32],
            area: [
                field.x0 as f32,
                field.z0 as f32,
                1.0 / field.w.max(1) as f32,
                1.0 / field.d.max(1) as f32,
            ],
            town: [
                (field.town_w / n) as f32,
                (field.town_d / n) as f32,
                field.margin as f32,
                (field.margin + GRASS.tone_fade) as f32,
            ],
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
            pads: pad_area,
            ground: [u32::from(slot), 0, 0, 0],
            push: [[0.0; 4]; GRASS_PUSHERS],
        };
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("lawn block"),
            contents: bytemuck::bytes_of(&block),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        // The patches within the reach: a square of them round the eye, with a ring for the slack.
        let side = (quality.radius as f32 * 2.0 / GRASS.patch as f32).ceil() as usize + 3;
        let capacity = side * side;
        let patches = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("lawn patches"),
            size: (capacity * 32) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let views = [&colour, &town, &map, &gust, &pads_view];
        let mut entries: Vec<wgpu::BindGroupEntry> = vec![wgpu::BindGroupEntry {
            binding: 0,
            resource: buffer.as_entire_binding(),
        }];
        entries.extend(views.iter().enumerate().map(|(i, v)| wgpu::BindGroupEntry {
            binding: i as u32 + 1,
            resource: wgpu::BindingResource::TextureView(v),
        }));
        entries.push(wgpu::BindGroupEntry {
            binding: 6,
            resource: wgpu::BindingResource::Sampler(&clamp),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 7,
            resource: wgpu::BindingResource::Sampler(&repeat),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 8,
            resource: patches.as_entire_binding(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lawn"),
            layout: &layouts.lawn,
            entries: &entries,
        });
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
        let lods = grass_lods();
        Lawn {
            block,
            buffer,
            group,
            patches,
            capacity,
            field,
            quality,
            ground: (vb, ib, ground.indices.len() as u32),
            ground_main: row(ground_name, Pass::Main).filter(|_| !ground.indices.is_empty()),
            ground_pre: if set.key.prepass && !ground.indices.is_empty() {
                row(ground_name, Pass::Prepass)
            } else {
                None
            },
            grass: row("grass", Pass::Main),
            draws: [(0, 0); LODS],
            vertices: std::array::from_fn(|k| lods[k].blades as u32 * (6 * lods[k].segments - 3)),
            last: None,
            rows: Vec::new(),
            hidden: false,
            off: false,
        }
    }

    /// Each drawn frame: the block (the eye, the wind's clock at the shown clock) and, when the eye or the view moved
    /// past the slack, the patches in view within the reach into their draws.
    pub fn frame(&mut self, frame: &mut Frame, eye: [f32; 3], view_proj: &[f32; 16]) {
        self.hidden = frame.diag.has("nograss");
        self.off = frame.diag.has("nonature");
        self.block.eye = [eye[0], eye[1], eye[2], self.quality.radius as f32];
        self.block.wind[0] = (frame.shown_ms / 1000.0) as f32;
        frame.write(&self.buffer, 0, bytemuck::bytes_of(&self.block));
        let view = View::new(view_proj, eye, 0, 0, 0);
        let moved = self.last.is_none_or(|(planes, e)| {
            planes.iter().zip(&view.planes).any(|(a, b)| {
                (0..3).any(|k| (a[k] - b[k]).abs() > TURN) || (a[3] - b[3]).abs() > SLACK
            }) || (0..3).any(|k| (e[k] - eye[k]).abs() > SLACK)
        });
        if !moved {
            return;
        }
        self.last = Some((view.planes, eye));
        let f = &self.field;
        let p = GRASS.patch as f32;
        let r = self.quality.radius as f32;
        let (x0, z0) = (f.x0 as f32, f.z0 as f32);
        // The patches' columns and rows within the reach (none: an empty range).
        let span = |c: f32, o: f32, n: usize| {
            let a = ((c - r - o) / p).floor().max(0.0) as usize;
            let b = (((c + r - o) / p).floor() + 1.0).max(0.0) as usize;
            a..b.min(n)
        };
        let radius = p * 0.75 + 0.4 + SLACK;
        let mut by_lod: [Vec<[f32; 8]>; LODS] = Default::default();
        for j in span(eye[2], z0, f.pd) {
            let z = z0 + j as f32 * p;
            let dz = (z - eye[2]).max(0.0).max(eye[2] - (z + p));
            for i in span(eye[0], x0, f.pw) {
                let k = j * f.pw + i;
                if f.patches[k] == 0 {
                    continue;
                }
                let x = x0 + i as f32 * p;
                let dx = (x - eye[0]).max(0.0).max(eye[0] - (x + p));
                let g = &f.ground[k * 3..k * 3 + 3];
                let y = g[0] + (g[1] + g[2]) * (p / 2.0);
                let dy = eye[1] - y;
                let d = (dx * dx + dy * dy + dz * dz).sqrt();
                if d > r || !view.touches([x + p / 2.0, y + 0.15, z + p / 2.0, radius]) {
                    continue;
                }
                // (As near as the eye may come before they're chosen again.)
                let lod = (self.quality.nearest as usize)
                    .max(grass_lod(f64::from(d - SLACK), self.quality.density))
                    .min(LODS - 1);
                by_lod[lod].push([x, g[0], z, lod as f32, g[1], g[2], 0.0, 0.0]);
            }
        }
        self.rows.clear();
        for (k, rows) in by_lod.iter().enumerate() {
            let room = self.capacity - self.rows.len();
            let take = rows.len().min(room);
            self.draws[k] = (self.rows.len() as u32, take as u32);
            self.rows.extend_from_slice(&rows[..take]);
        }
        if !self.rows.is_empty() {
            frame.write(&self.patches, 0, bytemuck::cast_slice(&self.rows));
        }
    }

    /// Draws the ground and, in the colour pass, the blades into `pass` with the scene's groups 0 to 2 (`groups`);
    /// `prepass`: the depth pre-pass (the ground alone). Returns the draws made.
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
            for (k, &(first, count)) in self.draws.iter().enumerate() {
                if count > 0 {
                    pass.draw(0..self.vertices[k], first..first + count);
                    draws += 1;
                }
            }
        }
        draws
    }

    /// The patches drawn in the last chosen set, per draw.
    pub fn counts(&self) -> [u32; LODS] {
        self.draws.map(|d| d.1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
