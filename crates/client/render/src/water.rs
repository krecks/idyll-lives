//! The landscape's water: the sea's sheet at the water line under the whole landscape, a height field's water above
//! the sea's level tile by tile (`pond_quads`), the flow map the water runs by (`water_flow`: a texel a sample of the
//! land and a still one round it, worked out again as far as a change reaches and uploaded by rows), the ripples'
//! texture (`ripple_texels`), and whether any of it is in view (`in_view`: a held view keeps drawing at
//! `WATER_HZ` while it is). All drawn through the lot's core in its own region (`lot::Kind::Water`, blended in a phase
//! of its own) with `wgsl/water.wgsl` and the outdoor layout's group 3, which also binds the clouds' band's picture
//! (`sky::clouds_rgba`).

use crate::device::{Gpu, wgpu};
use crate::gpu::cull::View;
use crate::gpu::instances::{InstanceRow, flags};
use crate::gpu::meshes::Vertex;
use crate::ground::tiles::{TILE, TileFrame};
use crate::lot::{Kind, Lot};
use crate::pipelines::Layouts;
use client_base::js;
use client_base::noise::{Mulberry32, mulberry32};
use client_scene::land_bake::{CELL, HeightField, SampleRect, pond_quads, same_land};
use client_scene::nature::LandscapeLayout;
use client_scene::water_flow::{
    RiverCourse, WaterFlow, flow_reach, flow_texels, river_course, still_flow, water_flow,
};
use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;

/// How often a held view with flowing water in it is drawn.
pub const WATER_HZ: f64 = 30.0;
/// The still texels round the flow map.
const BORDER: usize = 1;
/// A still texel.
const STILL: [u8; 4] = [128, 128, 0, 255];
/// Samples a side of the squares whose water is looked for in view (`in_view`).
const BLOCK: usize = 32;

/// The ripples' texture: texels a side (one repeat), and how many waves make it.
pub const RIPPLE_SIZE: usize = 128;
const RIPPLE_WAVES: usize = 28;

struct Wave {
    kx: f64,
    kz: f64,
    a: f64,
    p: f64,
}

/// `RIPPLE_WAVES` waves of `from` to `to` wavelengths across the texture, `1 / k ^ fall` high, at random ways and
/// phases.
fn waves_of(rand: &mut Mulberry32, from: f64, to: f64, fall: f64) -> Vec<Wave> {
    let mut waves = Vec::with_capacity(RIPPLE_WAVES);
    while waves.len() < RIPPLE_WAVES {
        let kx = js::round((rand.next() * 2.0 - 1.0) * to);
        let kz = js::round((rand.next() * 2.0 - 1.0) * to);
        let k = kx.hypot(kz);
        if k < from || k > to {
            continue;
        }
        let a = 1.0 / k.powf(fall);
        waves.push(Wave {
            kx,
            kz,
            a,
            p: rand.next() * PI * 2.0,
        });
    }
    waves
}

/// The ripples (RGBA8, `size`² texels): waves of whole numbers of wavelengths across the texture (so it repeats
/// without a seam), shorter ones lower, at random ways and phases; RG their slope along x and z (128 level), B their
/// height, A a finer noise of the same kind, evened out by rank (a share of the texels over a height is that share of
/// the foam). Read with mips, so far-off water reads them averaged out (calm), not as noise.
pub fn ripple_texels(size: usize) -> Vec<u8> {
    let mut rand = mulberry32(f64::from(0x5eed));
    let waves = waves_of(&mut rand, 2.0, 9.0, 1.6);
    let fine = waves_of(&mut rand, 4.0, 12.0, 1.0);
    let n = size * size;
    // (Kept in single precision, as the goldens were made.)
    let (mut height, mut sx, mut sz) = (vec![0f32; n], vec![0f32; n], vec![0f32; n]);
    let phase = |w: &Wave, i: usize, j: usize| {
        (w.kx * i as f64 + w.kz * j as f64) / size as f64 * PI * 2.0 + w.p
    };
    for j in 0..size {
        for i in 0..size {
            let (mut h, mut gx, mut gz) = (0.0, 0.0, 0.0);
            for w in &waves {
                let t = phase(w, i, j);
                h += w.a * t.sin();
                let c = w.a * t.cos() * PI * 2.0;
                gx += c * w.kx;
                gz += c * w.kz;
            }
            height[j * size + i] = h as f32;
            sx[j * size + i] = gx as f32;
            sz[j * size + i] = gz as f32;
        }
    }
    let (mut lo, mut hi, mut steep) = (f64::INFINITY, f64::NEG_INFINITY, 0f64);
    for k in 0..n {
        lo = lo.min(height[k] as f64);
        hi = hi.max(height[k] as f64);
        steep = steep.max((sx[k] as f64).abs()).max((sz[k] as f64).abs());
    }
    let mut foam = vec![0f32; n];
    for j in 0..size {
        for i in 0..size {
            let h: f64 = fine.iter().map(|w| w.a * phase(w, i, j).sin()).sum();
            foam[j * size + i] = h as f32;
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    // (Stable, as the engine's sort: equal heights keep their order.)
    order.sort_by(|&a, &b| foam[a].total_cmp(&foam[b]));
    let mut rank = vec![0f32; n];
    for (r, &k) in order.iter().enumerate() {
        rank[k] = (r as f64 / (n - 1) as f64) as f32;
    }
    let byte = |x: f64| js::round(x) as u8;
    let mut out = vec![0u8; n * 4];
    for k in 0..n {
        out[k * 4] = byte(128.0 + 127.0 * sx[k] as f64 / steep);
        out[k * 4 + 1] = byte(128.0 + 127.0 * sz[k] as f64 / steep);
        out[k * 4 + 2] = byte(255.0 * (height[k] as f64 - lo) / (hi - lo));
        out[k * 4 + 3] = byte(255.0 * rank[k] as f64);
    }
    out
}

/// A water mesh as the core takes it (the static format; only position and normal are read).
struct WaterMesh {
    vertices: Vec<Vertex>,
    indices: Vec<u32>,
}

fn vertex(p: [f32; 3], n: [f32; 3]) -> Vertex {
    Vertex {
        position: p,
        normal: n.map(|k| (k * 32767.0).round() as i16),
        slot: 0,
        colour: [255; 4],
        uv: [p[0], p[2]],
    }
}

/// The sea's sheet (`layout.water_sheet`: its size, x, y, z): one square at the water line, wound as the ground.
fn sheet_mesh([size, x, y, z]: [f64; 4]) -> WaterMesh {
    let h = size / 2.0;
    let at = |dx: f64, dz: f64| {
        vertex(
            [(x + dx) as f32, y as f32, (z + dz) as f32],
            [0.0, 1.0, 0.0],
        )
    };
    WaterMesh {
        vertices: vec![at(-h, h), at(h, h), at(-h, -h), at(h, -h)],
        indices: vec![3, 1, 0, 2, 3, 0],
    }
}

/// Tile `k`'s water above the sea's level (`pond_quads`), None without any.
fn pond_mesh(field: &HeightField, frame: &TileFrame, k: usize) -> Option<WaterMesh> {
    let (_, _, tx, tz) = frame.corner(k);
    let q = pond_quads(field, tx, tz, tx + TILE, tz + TILE)?;
    let vertices = (0..q.positions.len() / 3)
        .map(|i| {
            let p = [
                q.positions[i * 3],
                q.positions[i * 3 + 1],
                q.positions[i * 3 + 2],
            ];
            let n = [q.normals[i * 3], q.normals[i * 3 + 1], q.normals[i * 3 + 2]];
            vertex(p, n)
        })
        .collect();
    Some(WaterMesh {
        vertices,
        indices: q.indices,
    })
}

/// The water on the GPU.
struct OnGpu {
    pub(super) region: u32,
    flow: wgpu::Texture,
    /// The ripples' and the band's pictures, the samplers (kept for the group made again with a new flow map).
    ripples: wgpu::TextureView,
    clouds: wgpu::TextureView,
    samplers: [wgpu::Sampler; 2],
    layout: wgpu::BindGroupLayout,
    /// The sheet's and each pond tile's (mesh, instance).
    sheet: Option<(u32, u32)>,
    ponds: BTreeMap<usize, (u32, u32)>,
}

/// The landscape's water (see the file's comment). Made on the CPU with the ground (`new`), put on the GPU with the
/// lot (`attach`), kept up by the land's edit paths (`flow_changed`, `tiles_changed`, `set_land`) and written out by
/// `sync`.
pub struct Water {
    /// The land's flow, its river's course and the land as last taken (None: no height field, all still).
    flow: Option<WaterFlow>,
    course: Option<RiverCourse>,
    field: Option<HeightField>,
    /// The flow map's texels (`cols + 2 BORDER` across) and size, and the rows of them to upload (none: none).
    texels: Vec<u8>,
    size: (u32, u32),
    rows: Option<(u32, u32)>,
    /// By square of `BLOCK` samples, the lowest and highest water in it (m; NaN: dry), and the squares across.
    blocks: Vec<f32>,
    across: usize,
    /// The sheet (`layout.water_sheet`) while the land has water at the sea's level, and each pond tile's mesh.
    sheet: Option<[f64; 4]>,
    ponds: BTreeMap<usize, WaterMesh>,
    /// What changed since `sync`: the sheet, the pond tiles.
    sheet_dirty: bool,
    ponds_dirty: BTreeSet<usize>,
    frame: TileFrame,
    /// The viewed lot's pad: heights are drawn relative to it.
    datum: f64,
    gpu: Option<OnGpu>,
}

/// Pack normalized water depth (0..3 m -> 0..255) into flow map alpha so `water.wgsl`
/// can render shoreline depth absorption and gentle shallow-water foam.
fn fill_depth(land: &HeightField, rect: &SampleRect, into: &mut [u8], border: usize) {
    let cols = land.cols as usize;
    let rows = land.rows as usize;
    let across = cols + 2 * border;
    let j0 = (rect.j0.floor().max(0.0) as usize).min(rows);
    let j1 = (rect.j1.ceil().max(0.0) as usize).min(rows);
    let i0 = (rect.i0.floor().max(0.0) as usize).min(cols);
    let i1 = (rect.i1.ceil().max(0.0) as usize).min(cols);
    for j in j0..j1 {
        for i in i0..i1 {
            let k = j * cols + i;
            let depth_m = if land.wl[k] > land.h[k] {
                (f32::from(land.wl[k]) - f32::from(land.h[k])) / 100.0
            } else {
                0.0
            };
            let t = ((j + border) * across + i + border) * 4;
            into[t + 3] = ((depth_m / 3.0).clamp(0.0, 1.0) * 255.0).round() as u8;
        }
    }
}

impl Water {
    /// The water of `layout`'s land in the ground's tiles (`frame`), heights relative to `datum`: the flow worked out
    /// whole, the sheet, every tile's ponds.
    pub fn new(layout: &LandscapeLayout, frame: TileFrame, datum: f64) -> Water {
        let mut w = Water {
            flow: None,
            course: None,
            field: None,
            texels: STILL.to_vec(),
            size: (1, 1),
            rows: Some((0, 1)),
            blocks: Vec::new(),
            across: 0,
            sheet: None,
            ponds: BTreeMap::new(),
            sheet_dirty: true,
            ponds_dirty: BTreeSet::new(),
            frame,
            datum,
            gpu: None,
        };
        w.set_land(layout);
        w
    }

    /// The datum taken on (`d`: the viewed lot's pad moved): the sheet and the ponds drawn that much lower,
    /// put up again at the next `sync`.
    pub fn set_datum(&mut self, lot: &mut Lot, d: f64) {
        self.datum = d;
        self.sheet_dirty = true;
        self.ponds_dirty.extend(self.ponds.keys().copied());
        if let Some(g) = &self.gpu {
            let size = self.frame.size as f32;
            let sphere = [
                self.frame.x0 as f32 + size / 2.0,
                -d as f32,
                self.frame.z0 as f32 + size / 2.0,
                size * 0.75,
            ];
            lot.core.draws.set_sphere(g.region, sphere);
        }
    }

    /// The land its water flows on taken whole (`WaterFlowMap.setLand`; the same land again: kept), the sheet as it
    /// needs and every tile's ponds made again.
    pub fn set_land(&mut self, layout: &LandscapeLayout) {
        self.sheet_as_needed(layout);
        let tiles: Vec<usize> = (0..self.frame.count * self.frame.count).collect();
        self.tiles_changed(layout, &tiles);
        let land = layout.height_field();
        if let (Some(land), Some(old), Some(_)) = (land, &self.field, &self.flow)
            && same_land(land, old)
        {
            return;
        }
        self.field = land.cloned();
        let Some(land) = land else {
            (self.flow, self.course, self.blocks, self.across) = (None, None, Vec::new(), 0);
            self.resize(1, 1);
            return;
        };
        self.course = river_course(land);
        let flow = water_flow(
            land,
            self.course.as_ref(),
            None,
            Some(still_flow(land.cols, land.rows)),
        );
        self.across = (land.cols as usize).div_ceil(BLOCK);
        self.blocks = vec![f32::NAN; self.across * (land.rows as usize).div_ceil(BLOCK) * 2];
        let whole = SampleRect {
            i0: 0.0,
            j0: 0.0,
            i1: land.cols,
            j1: land.rows,
        };
        self.measure(land, &whole);
        self.resize(land.cols as u32, land.rows as u32);
        flow_texels(&flow, &whole, &mut self.texels, BORDER);
        fill_depth(land, &whole, &mut self.texels, BORDER);
        self.flow = Some(flow);
    }

    /// The land's samples in `rect` changed (a stamp; `done`, a stroke done: its river's course looked for again): the
    /// flow worked out again as far as they reach, its rows to upload (`WaterFlowMap.changed`).
    pub fn flow_changed(&mut self, layout: &LandscapeLayout, rect: SampleRect, done: bool) {
        let Some(land) = layout.height_field() else {
            return self.set_land(layout);
        };
        match &self.flow {
            Some(f) if f.cols == land.cols && f.rows == land.rows => {}
            _ => return self.set_land(layout),
        }
        if done {
            self.course = river_course(land);
        }
        let reach = flow_reach(land, &rect);
        let flow = water_flow(land, self.course.as_ref(), Some(reach), self.flow.take());
        flow_texels(&flow, &reach, &mut self.texels, BORDER);
        fill_depth(land, &reach, &mut self.texels, BORDER);
        self.flow = Some(flow);
        self.field = Some(land.clone());
        let rows = (
            reach.j0 as u32 + BORDER as u32,
            reach.j1 as u32 + BORDER as u32,
        );
        self.rows = Some(match self.rows {
            Some((a, b)) => (a.min(rows.0), b.max(rows.1)),
            None => rows,
        });
        self.measure(land, &rect);
    }

    /// The ponds of `tiles` made again (a stamp's, a stroke's), the sheet as the land now needs (`sheet_as_needed`).
    pub fn tiles_changed(&mut self, layout: &LandscapeLayout, tiles: &[usize]) {
        for &k in tiles {
            match layout
                .height_field()
                .and_then(|f| pond_mesh(f, &self.frame, k))
            {
                Some(m) => {
                    self.ponds.insert(k, m);
                }
                None if self.ponds.remove(&k).is_none() => continue,
                None => {}
            }
            self.ponds_dirty.insert(k);
        }
        self.sheet_as_needed(layout);
    }

    fn sheet_as_needed(&mut self, layout: &LandscapeLayout) {
        let sheet = layout.sea_sheet().then(|| layout.water_sheet());
        if sheet != self.sheet {
            self.sheet = sheet;
            self.sheet_dirty = true;
        }
    }

    /// The squares `rect` (samples) reaches measured again: the lowest and highest of their water.
    fn measure(&mut self, land: &HeightField, rect: &SampleRect) {
        let (cols, rows) = (land.cols as usize, land.rows as usize);
        let b0 = |v: f64| (v.max(0.0) as usize) / BLOCK;
        let b1 = |v: f64, n: usize| (v.min(n as f64).max(0.0) as usize).div_ceil(BLOCK);
        for bj in b0(rect.j0)..b1(rect.j1, rows) {
            for bi in b0(rect.i0)..b1(rect.i1, cols) {
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for j in bj * BLOCK..rows.min((bj + 1) * BLOCK) {
                    for k in j * cols + bi * BLOCK..j * cols + cols.min((bi + 1) * BLOCK) {
                        if land.wl[k] <= land.h[k] {
                            continue;
                        }
                        let w = f32::from(land.wl[k]);
                        (lo, hi) = (lo.min(w), hi.max(w));
                    }
                }
                let b = (bj * self.across + bi) * 2;
                (self.blocks[b], self.blocks[b + 1]) = if hi < lo {
                    (f32::NAN, f32::NAN)
                } else {
                    (lo / 100.0, hi / 100.0)
                };
            }
        }
    }

    /// The map for `cols` × `rows` samples and its still border, all still, uploaded whole.
    fn resize(&mut self, cols: u32, rows: u32) {
        let b = BORDER as u32;
        let size = if self.field.is_some() {
            (cols + 2 * b, rows + 2 * b)
        } else {
            (1, 1)
        };
        if size != self.size || self.texels.len() != (size.0 * size.1 * 4) as usize {
            self.size = size;
            self.texels = STILL.repeat((size.0 * size.1) as usize);
        } else {
            for t in self.texels.as_chunks_mut::<4>().0 {
                t.copy_from_slice(&STILL);
            }
        }
        self.rows = Some((0, size.1));
    }

    /// What is drawn: the sheet, the tiles with ponds, the squares with water.
    pub fn drawn(&self) -> (bool, usize, usize) {
        let wet = self.blocks.chunks(2).filter(|b| !b[0].is_nan()).count();
        (self.sheet.is_some(), self.ponds.len(), wet)
    }

    /// Whether any of the water drawn is in `view` (a square of the land's water, or with no
    /// height field the sheet).
    pub fn in_view(&self, view: &View) -> bool {
        if self.sheet.is_none() && self.ponds.is_empty() {
            return false;
        }
        let datum = self.datum as f32;
        if self.field.is_none() {
            let [size, x, y, z] = self.sheet.expect("drawn").map(|v| v as f32);
            return view.touches([x, y - datum, z, size * std::f32::consts::FRAC_1_SQRT_2]);
        }
        let cell = (BLOCK as f64 * CELL) as f32;
        let half = cell / 2.0;
        (0..self.blocks.len() / 2).any(|b| {
            let (lo, hi) = (self.blocks[b * 2], self.blocks[b * 2 + 1]);
            if lo.is_nan() {
                return false;
            }
            let (bi, bj) = ((b % self.across) as f32, (b / self.across) as f32);
            let r = (2.0 * half * half + ((hi - lo) / 2.0 + 0.5).powi(2)).sqrt();
            view.touches([
                bi * cell + half,
                (lo + hi) / 2.0 - datum,
                bj * cell + half,
                r,
            ])
        })
    }

    /// The water put on `lot`'s GPU: its region, the flow map, the ripples, the band's picture (`clouds`, RGBA8
    /// `sky::CLOUDS_W` × `CLOUDS_H`: `sky::clouds_rgba`), the outdoor group, the sheet and the ponds; the flow map's
    /// place in the frame block.
    pub fn attach(&mut self, lot: &mut Lot, gpu: &Gpu, layouts: &Layouts, clouds: &[u8]) {
        use crate::sky::{CLOUDS_H, CLOUDS_W, chain, texture};
        let rgba = wgpu::TextureFormat::Rgba8Unorm;
        let side = RIPPLE_SIZE as u32;
        // (Made once a session: every lot built takes them.)
        static RIPPLES: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
        let texels = RIPPLES.get_or_init(|| ripple_texels(RIPPLE_SIZE));
        let ripples = texture(
            gpu,
            "water ripples",
            rgba,
            (side, side),
            texels,
            chain(side, side),
        );
        let (cw, ch) = (CLOUDS_W as u32, CLOUDS_H as u32);
        let clouds = texture(gpu, "clouds", rgba, (cw, ch), clouds, chain(cw, ch));
        let clamp = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water flow"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let repeat = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("water ripples"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let size = self.frame.size as f32;
        let region = lot.core.draws.add_region([
            self.frame.x0 as f32 + size / 2.0,
            -self.datum as f32,
            self.frame.z0 as f32 + size / 2.0,
            size * 0.75,
        ]);
        self.gpu = Some(OnGpu {
            region,
            flow: flow_texture(gpu, self.size),
            ripples,
            clouds,
            samplers: [clamp, repeat],
            layout: layouts.outdoor.clone(),
            sheet: None,
            ponds: BTreeMap::new(),
        });
        self.group(lot, gpu);
        self.rows = Some((0, self.size.1));
        self.sheet_dirty = true;
        self.ponds_dirty.extend(self.ponds.keys().copied());
        self.sync(lot, gpu);
    }

    /// The outdoor group made again (a new flow map), the frame block told where the map lies.
    fn group(&self, lot: &mut Lot, gpu: &Gpu) {
        let g = self.gpu.as_ref().expect("attached");
        let flow = g.flow.create_view(&Default::default());
        let resources = [
            wgpu::BindingResource::TextureView(&flow),
            wgpu::BindingResource::TextureView(&g.ripples),
            wgpu::BindingResource::TextureView(&g.clouds),
            wgpu::BindingResource::Sampler(&g.samplers[0]),
            wgpu::BindingResource::Sampler(&g.samplers[1]),
        ];
        let entries: Vec<_> = resources
            .into_iter()
            .enumerate()
            .map(|(i, resource)| wgpu::BindGroupEntry {
                binding: i as u32,
                resource,
            })
            .collect();
        lot.outdoor = Some(gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("outdoor"),
            layout: &g.layout,
            entries: &entries,
        }));
        let b = BORDER as u32;
        let (cols, rows) = (
            self.size.0.saturating_sub(2 * b),
            self.size.1.saturating_sub(2 * b),
        );
        let clock = lot.block.outdoor.water_clock;
        if self.field.is_some() {
            lot.block
                .outdoor
                .set_water(cols, rows, CELL as f32, b, clock[0], clock[1]);
        } else {
            lot.block.outdoor.water_area = [1.0, 1.0, 0.5, 0.5];
        }
        // (The bundles bind it: recorded again.)
        lot.core.cull.generation += 1;
        lot.touch();
    }

    /// What changed written out: the flow map's rows (a new map if its size changed), the sheet, the ponds. Whether
    /// anything was.
    pub fn sync(&mut self, lot: &mut Lot, gpu: &Gpu) -> bool {
        let Some(g) = self.gpu.as_mut() else {
            return false;
        };
        let mut any = false;
        if (g.flow.width(), g.flow.height()) != self.size {
            g.flow = flow_texture(gpu, self.size);
            self.rows = Some((0, self.size.1));
            self.group(lot, gpu);
        }
        let Some(g) = self.gpu.as_mut() else {
            return false;
        };
        if let Some((r0, r1)) = self.rows.take() {
            let w = self.size.0;
            let r1 = r1.min(self.size.1);
            if r1 > r0 {
                gpu.queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &g.flow,
                        mip_level: 0,
                        origin: wgpu::Origin3d { x: 0, y: r0, z: 0 },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &self.texels[(r0 * w * 4) as usize..(r1 * w * 4) as usize],
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(w * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: w,
                        height: r1 - r0,
                        depth_or_array_layers: 1,
                    },
                );
                any = true;
            }
        }
        let core = &mut lot.core;
        let rows = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, -self.datum as f32],
            [0.0, 0.0, 1.0, 0.0],
        ];
        let mut place = |old: Option<(u32, u32)>, mesh: Option<&WaterMesh>| {
            if let Some((m, i)) = old {
                core.draws.unplace(g.region, i);
                core.instances.remove(i);
                core.meshes.remove(m, None);
            }
            let mesh = mesh?;
            let m = core
                .meshes
                .add(gpu, None, &mesh.vertices, &mesh.indices, false, true)?;
            let i = core
                .instances
                .add(InstanceRow::new(rows, m, flags::SHOWN | flags::NO_LAMPS));
            core.draws.place(g.region, Kind::Water as u32, i);
            Some((m, i))
        };
        if std::mem::take(&mut self.sheet_dirty) {
            any = true;
            let mesh = self.sheet.map(sheet_mesh);
            g.sheet = place(g.sheet.take(), mesh.as_ref());
        }
        for k in std::mem::take(&mut self.ponds_dirty) {
            any = true;
            let old = g.ponds.remove(&k);
            if let Some(made) = place(old, self.ponds.get(&k)) {
                g.ponds.insert(k, made);
            }
        }
        if any {
            lot.touch();
        }
        any
    }
}

/// A flow map of `size` texels (RGBA8, read clamped and linear, written by rows).
fn flow_texture(gpu: &Gpu, (width, height): (u32, u32)) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        texture_binding_view_dimension: None,
        label: Some("water flow"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ground::tests::on_gpu::grounded;
    use crate::lot::{Camera, Light, look_at, mul, perspective};
    use client_base::render_types::{Shading, WallMode};
    use client_base::testing::lands::{SIDE, plain};
    use client_scene::land_bake::bake_land;
    use client_scene::nature::Growth;

    /// The main view of a camera at `eye` looking at `target` (16:9).
    fn view(eye: [f32; 3], target: [f32; 3]) -> View {
        let m = mul(
            &perspective(0.8, 16.0 / 9.0, 0.3, 3000.0),
            &look_at(eye, target),
        );
        let flat: [f32; 16] = std::array::from_fn(|i| m[i / 4][i % 4]);
        View::new(&flat, eye, flags::SHOWN, flags::HIDDEN, 0)
    }

    /// The plain fixture's land, drawn from its own survey (its lake round (60, 300) at the sea's level).
    fn land(world: &client_base::protocol_world::WorldStructure) -> LandscapeLayout<'_> {
        let mut layout = LandscapeLayout::new(world, Growth::default());
        layout.set_land(Some(bake_land(&layout, SIDE, SIDE)));
        layout
    }

    /// The lake's square in view keeps the view drawing; looking away from it, or with no
    /// water drawn, it does not. The flow map is the land's, a still texel round it.
    #[test]
    fn water_in_view_is_its_squares_in_view() {
        let world = plain();
        let layout = land(&world);
        let field = layout.height_field().expect("a field");
        let w = Water::new(&layout, TileFrame::of(&layout), 0.0);
        assert_eq!(w.size, (field.cols as u32 + 2, field.rows as u32 + 2));
        assert_eq!(w.texels.len(), (w.size.0 * w.size.1 * 4) as usize);
        assert_eq!(&w.texels[..4], &STILL, "the still border");
        assert!(w.sheet.is_some(), "a lake at the sea's level: the sheet");
        let wet = w.blocks.chunks(2).filter(|b| !b[0].is_nan()).count();
        assert!(
            wet > 0 && wet < w.blocks.len() / 2,
            "{wet} squares with water"
        );
        assert!(
            w.in_view(&view([60.0, 40.0, 200.0], [60.0, 0.0, 300.0])),
            "looking at the lake"
        );
        assert!(
            !w.in_view(&view([400.0, 40.0, 200.0], [480.0, 0.0, 60.0])),
            "looking away from it"
        );
        let mut dry = Water::new(&layout, TileFrame::of(&layout), 0.0);
        (dry.sheet, dry.ponds) = (None, BTreeMap::new());
        assert!(
            !dry.in_view(&view([60.0, 40.0, 200.0], [60.0, 0.0, 300.0])),
            "nothing drawn"
        );
    }

    /// A stamp that makes a pond over the sea's level: its tile gets water of its own, the flow map's rows over the
    /// change (and its reach) are the ones to upload, its square has water now; a stamp drying it takes it away.
    #[test]
    fn a_stamp_makes_a_pond_and_uploads_only_its_rows() {
        let world = plain();
        let mut layout = land(&world);
        let frame = TileFrame::of(&layout);
        let mut w = Water::new(&layout, frame, 0.0);
        w.rows = None;
        let cols = layout.height_field().expect("a field").cols as usize;
        let (i0, j0) = (200usize, 120usize);
        let pond = |layout: &mut LandscapeLayout, wl: i16| {
            let f = layout.height_field_mut().expect("a field");
            for j in j0..j0 + 8 {
                for i in i0..i0 + 8 {
                    f.h[j * cols + i] = 1000;
                    f.wl[j * cols + i] = wl;
                }
            }
        };
        pond(&mut layout, 1060);
        let rect = SampleRect {
            i0: i0 as f64,
            j0: j0 as f64,
            i1: (i0 + 8) as f64,
            j1: (j0 + 8) as f64,
        };
        let bx = [
            i0 as f64 * CELL,
            j0 as f64 * CELL,
            (i0 + 8) as f64 * CELL,
            (j0 + 8) as f64 * CELL,
        ];
        let tiles = frame.tiles_in(bx);
        w.flow_changed(&layout, rect, false);
        w.tiles_changed(&layout, &tiles);
        let reach = 16 + 1;
        assert_eq!(
            w.rows,
            Some(((j0 - 16) as u32 + 1, (j0 + 8 + reach) as u32))
        );
        assert!(
            tiles.iter().any(|k| w.ponds.contains_key(k)),
            "the pond's tile has water"
        );
        assert!(
            w.ponds_dirty.iter().all(|k| tiles.contains(k)),
            "only the stamp's tiles"
        );
        let b = ((j0 / BLOCK) * w.across + i0 / BLOCK) * 2;
        assert_eq!((w.blocks[b], w.blocks[b + 1]), (10.6, 10.6));
        pond(&mut layout, i16::MIN);
        w.flow_changed(&layout, rect, true);
        w.tiles_changed(&layout, &tiles);
        assert!(w.blocks[b].is_nan(), "dry again");
    }

    /// On the GPU: the sheet drawn in the water's phase with the outdoor group, the clouds' band after the dome.
    #[test]
    fn the_water_and_the_band_are_drawn_in_the_lot() {
        let world = plain();
        let Some((mut renderer, mut lot, ground)) = grounded(&world) else {
            return;
        };
        let camera = Camera {
            eye: [60.0, 30.0, 220.0],
            target: [60.0, 0.0, 300.0],
            fov: 0.8,
            near: 0.3,
            far: 2000.0,
        };
        let light = Light {
            minute: 600.0,
            shading: Shading::Soft,
            diag: crate::frame::Diag::default(),
            fog: None,
            walls: WallMode::Cutaway,
            page: false,
        };
        let draw = |renderer: &mut crate::frame::Renderer, lot: &mut Lot, now: f64| {
            lot.plan(&mut renderer.budget, &light);
            renderer.gate.scene_changed();
            renderer.frame(now, 0.0, |frame| {
                lot.draw(frame, &camera, &light, (320, 180))
            });
            lot.draws.0
        };
        let before = draw(&mut renderer, &mut lot, 16.0);
        let centre = |renderer: &crate::frame::Renderer| {
            let p = crate::gpu::measure::tests::picture(renderer);
            let (w, h) = renderer.gpu.size();
            let at = ((h / 2 * w + w / 2) * 4) as usize;
            [p[at], p[at + 1], p[at + 2]]
        };
        let bed = centre(&renderer);
        let mut w = Water::new(&ground.layout, ground.tiles.frame.expect("laid"), 0.0);
        let layouts = Layouts::new(&renderer.gpu.device);
        w.attach(
            &mut lot,
            &renderer.gpu,
            &layouts,
            &crate::sky::clouds_rgba(),
        );
        let g = w.gpu.as_ref().expect("attached");
        assert!(g.sheet.is_some());
        assert_eq!(lot.block.outdoor.water_area[2], 1.5 / w.size.0 as f32);
        let after = draw(&mut renderer, &mut lot, 33.0);
        let lake = centre(&renderer);
        // The lake's bed under the sheet, blue through it.
        assert!(
            lake[2] > lake[0] + 40 && bed[0] > bed[2],
            "bed {bed:?} lake {lake:?}"
        );
        // The sheet's batch and the band.
        assert!(after >= before + 2, "{before} → {after}");
        assert_eq!(lot.block.outdoor.clouds[3], 1.0, "the band shown");
        assert!(w.in_view(&lot.main_view()));
        assert!(!w.sync(&mut lot, &renderer.gpu), "nothing more to write");
    }

    #[test]
    fn the_ripples_match_the_golden() {
        // The golden: per channel the sum, and five texels (i, j).
        let t = ripple_texels(RIPPLE_SIZE);
        assert_eq!(t.len(), 65536);
        let mut sums = [0u64; 4];
        for (k, &b) in t.iter().enumerate() {
            sums[k % 4] += u64::from(b);
        }
        assert_eq!(sums, [2097162, 2097154, 1864712, 2088960]);
        let at = |i: usize, j: usize| &t[(j * 128 + i) * 4..][..4];
        assert_eq!(at(0, 0), [86, 120, 140, 196]);
        assert_eq!(at(17, 5), [198, 176, 68, 185]);
        assert_eq!(at(127, 127), [93, 128, 146, 165]);
        assert_eq!(at(64, 33), [143, 97, 54, 105]);
        assert_eq!(at(3, 100), [163, 147, 48, 176]);
    }

    #[test]
    fn the_ripples_tile() {
        // Whole numbers of wavelengths across: the texel past the edge would be the first again, so the step across
        // the seam is like any other step.
        let t = ripple_texels(RIPPLE_SIZE);
        let b = |i: usize, j: usize| f64::from(t[(j * RIPPLE_SIZE + i) * 4 + 2]);
        let (mut seam, mut inside) = (0.0, 0.0);
        for j in 0..RIPPLE_SIZE {
            seam += (b(RIPPLE_SIZE - 1, j) - b(0, j)).abs();
            inside += (b(RIPPLE_SIZE / 2, j) - b(RIPPLE_SIZE / 2 + 1, j)).abs();
        }
        assert!(seam < inside * 1.5, "seam {seam}, inside {inside}");
    }

    #[test]
    fn water_depth_packs_shoreline_to_deep_in_alpha() {
        let mut land = HeightField {
            cols: 3.0,
            rows: 1.0,
            h: vec![1000, 950, 500],
            wl: vec![900, 1000, 1000],
            cover: vec![],
            flow: None,
            seeded: String::new(),
            edited: false,
        };
        let mut texels = vec![0u8; 5 * 3 * 4];
        let rect = SampleRect {
            i0: 0.0,
            j0: 0.0,
            i1: 3.0,
            j1: 1.0,
        };
        fill_depth(&land, &rect, &mut texels, BORDER);
        let alpha = |buf: &[u8], i: usize| buf[(BORDER * 5 + i + BORDER) * 4 + 3];
        assert_eq!(alpha(&texels, 0), 0); // dry
        assert!(
            (40..=45).contains(&alpha(&texels, 1)),
            "0.5 m / 3.0 m -> ~43, got {}",
            alpha(&texels, 1)
        );
        assert_eq!(alpha(&texels, 2), 255); // >= 3.0 m deep
        land.wl[0] = i16::MIN;
        fill_depth(&land, &rect, &mut texels, BORDER);
        assert_eq!(alpha(&texels, 0), 0);
    }
}
