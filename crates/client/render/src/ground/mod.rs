//! The ground (RUST-PLAN.md R-13): a big world's terrain tiles with their three levels and skirts (`tiles`), the
//! lots' pads and the pad mask (`pads`), the land editing paths (a brush's stamp touches only its tiles), and the
//! farmland's and the town view's ground maps drawn on the GPU by a path renderer (`paths`, `maps`), all drawn
//! through the lot's core with `wgsl/ground.wgsl` (`lot::Kind::Ground`, the ground layout's group 3).
//!
//! `Ground` is made on the CPU (`new`: every tile shaded, the pads drawn, the maps' paths laid), put on the GPU with
//! the lot (`attach`: the maps drawn), and kept up between frames (`frame`: the levels by the camera's target and the
//! town view's blend; `sync`: what the tiles and pads changed, written into the core's buffers). A tile level is a
//! mesh row of its own whose vertices sit in the core's vertex buffer and whose indices are its level's shared range;
//! a tile is one instance whose mesh is the level it draws; all of it is in one region of its own. The coarsest
//! levels of a `BLOCK` × `BLOCK` square of tiles sit side by side in the vertex buffer, so the square is also one mesh
//! over them all (`Block`): drawn in the tiles' stead while every one of them draws that level (the far land, the
//! whole town view: a draw where there were up to 16), the same triangles in the same order.

pub mod maps;
pub mod pads;
pub mod paths;
pub mod tiles;

use crate::device::{Gpu, wgpu};
use crate::gpu::Core;
use crate::gpu::instances::{InstanceRow, flags};
use crate::gpu::meshes::{MeshRow, NONE, Vertex};
use crate::lot::{Kind, Lot};
use crate::pipelines::Layouts;
use crate::rooms::flags::DIG;
use bytemuck::{Pod, Zeroable};
use client_scene::nature::LandscapeLayout;
use pads::{PadRedraw, Pads};
use std::collections::BTreeMap;
use tiles::{Dirty, TILE_LODS, TileFrame, Tiles, level_index_list, level_sphere, level_vertices};

/// The terrain: not drawn inside a lot's pad (`ground.wgsl` `FLAG_PADS`; instance bits 8 and up are the shading
/// packages').
pub const FLAG_PADS: u32 = 1 << 12;

/// The ground's block (`ground.wgsl` `Ground`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GroundBlock {
    pub pad_area: [f32; 4],
    pub field_area: [f32; 4],
    pub town_area: [f32; 4],
    pub town: [f32; 4],
}

/// What the ground is drawn with: the material slots of the ground's finish and the foundations' stone (made with
/// the lot's scene: `Scene::surface`), the viewed lot's pad (the datum: heights are handed out relative to it), the
/// levels' reach (`OpenWorldQuality.tiles`).
#[derive(Clone, Copy, Debug)]
pub struct Looks {
    pub slot: u16,
    pub stone: u16,
    pub datum: f64,
    pub reach: [f64; 2],
}

/// Tiles across a block (`Block`).
const BLOCK: usize = 4;
/// The level a block draws: the coarsest.
const FAR: usize = 2;

/// A square of tiles whose coarsest levels lie side by side (tile `tiles[t]`'s at `base` + t × its vertices), and the
/// mesh over all of them (their shared indices one tile after another) with its instance: shown, the tiles' hidden,
/// while every tile draws that level (`joined`).
struct Block {
    tiles: Vec<usize>,
    base: u32,
    mesh: u32,
    instance: u32,
    joined: bool,
}

/// The ground on the GPU.
struct OnGpu {
    region: u32,
    /// Each level's shared index range (first, count).
    indices: [(u32, u32); 3],
    /// Each tile's levels' mesh rows, and its instance.
    meshes: Vec<[u32; 3]>,
    instances: Vec<u32>,
    /// The mesh rows let go, to be used again.
    free: Vec<u32>,
    /// The blocks, and each tile's (block, its place in it).
    blocks: Vec<Block>,
    block_of: Vec<(usize, u32)>,
    /// Each pad tile's meshes and instances (slabs, edges).
    pads: BTreeMap<usize, Vec<(u32, u32)>>,
    block: wgpu::Buffer,
    /// The pad mask, the farmland's map and the town's (kept for their views in the group).
    textures: [wgpu::Texture; 3],
    sampler: wgpu::Sampler,
    layout: wgpu::BindGroupLayout,
}

/// The landscape's ground (see the file's comment).
pub struct Ground<'w> {
    pub layout: LandscapeLayout<'w>,
    pub tiles: Tiles,
    pub pads: Pads,
    pub looks: Looks,
    pub block: GroundBlock,
    /// The pad mask (a byte a metre, across, down).
    mask: (Vec<u8>, u32, u32),
    /// The farmland's and the town's maps, as paths until drawn.
    pub maps: maps::Maps,
    gpu: Option<OnGpu>,
    /// The block changed since last written.
    block_dirty: bool,
    /// The path renderer the maps are drawn by (`paths::Painter::start`, with the session's pipelines), and whether
    /// they wait for it.
    painter: paths::Painter,
    maps_waiting: bool,
}

impl<'w> Ground<'w> {
    /// The ground of `layout`'s land: every tile shaded (its two coarser levels made), the pads drawn and their mask,
    /// the maps' paths laid.
    pub fn new(layout: LandscapeLayout<'w>, looks: Looks) -> Ground<'w> {
        Ground::shaded(layout, looks, None)
    }

    /// `new`, its tiles' shading taken from `shaded` (`tiles::shade_all` of the same land, made in a job worker: U-07T)
    /// where it fits, else made here.
    pub fn shaded(layout: LandscapeLayout<'w>, looks: Looks, shaded: Option<&[u8]>) -> Ground<'w> {
        let mut tiles = Tiles::new(&layout, looks.reach);
        if !shaded.is_some_and(|s| tiles.shade_from(s)) {
            for k in 0..tiles.tiles.len() {
                tiles.shade_tile(&layout, k);
            }
        }
        let frame = tiles.frame.expect("laid");
        let mut pads = Pads::default();
        pads.draw(&layout, &frame, &PadRedraw::All, looks.slot, looks.stone);
        let mask = pad_mask(&layout);
        let block = GroundBlock {
            pad_area: [0.0, 0.0, mask.1 as f32, mask.2 as f32],
            ..GroundBlock::default()
        };
        let maps = maps::Maps::lay(&layout);
        Ground {
            layout,
            tiles,
            pads,
            looks,
            block,
            mask,
            maps,
            gpu: None,
            block_dirty: true,
            painter: paths::Painter::default(),
            maps_waiting: false,
        }
    }

    /// A copy off any GPU, as made (before `attach`), for another lot on the same land and reach, with that lot's
    /// `looks` (its slots, its pad): what `shaded` would make for it.
    pub fn unattached(&self, looks: Looks) -> Ground<'w> {
        let mut pads = self.pads.clone();
        if (looks.slot, looks.stone) != (self.looks.slot, self.looks.stone) {
            for t in pads.tiles.values_mut() {
                t.slabs
                    .vertices
                    .iter_mut()
                    .for_each(|v| v.slot = looks.slot);
                t.edges
                    .vertices
                    .iter_mut()
                    .for_each(|v| v.slot = looks.stone);
            }
        }
        Ground {
            layout: self.layout.clone(),
            tiles: self.tiles.clone(),
            pads,
            looks,
            block: self.block,
            mask: self.mask.clone(),
            maps: self.maps.clone(),
            gpu: None,
            block_dirty: true,
            painter: paths::Painter::default(),
            maps_waiting: false,
        }
    }

    fn frame_of(&self) -> TileFrame {
        self.tiles.frame.expect("laid")
    }

    /// The ground put on `lot`'s GPU: its region, the levels' shared indices, a mesh row a level made, an instance
    /// a tile, the pads, the maps drawn by `painter` (once its pipelines are: `frame` draws them then), and the
    /// ground's group 3 (its textures and block).
    pub fn attach(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        layouts: &Layouts,
        painter: &paths::Painter,
    ) {
        self.painter = painter.clone();
        let core = &mut lot.core;
        let f = self.frame_of();
        let (w, d) = tiles::world_size(&self.layout);
        let region = core.draws.add_region([
            w as f32 / 2.0,
            0.0,
            d as f32 / 2.0,
            f.size as f32 * 0.75 + 2000.0,
        ]);
        let indices = [0, 1, 2].map(|q| {
            let list = level_index_list(TILE_LODS[q]);
            let n = list.len() as u32;
            let at = match core.meshes.indices.alloc(n) {
                Some(at) => at,
                None => {
                    assert!(
                        core.meshes.indices.grow(gpu, n),
                        "room for the ground's indices"
                    );
                    core.meshes.indices.alloc(n).expect("grown")
                }
            };
            core.meshes
                .indices
                .write(&gpu.queue, at, bytemuck::cast_slice(&list));
            (at, n)
        });
        let (blocks, block_of) = blocks(core, gpu, &f, region, self.layout.has_pads(), &self.looks);
        let mask = paths::texture(
            gpu,
            "pad mask",
            wgpu::TextureFormat::R8Unorm,
            (self.mask.1, self.mask.2),
            1,
        );
        gpu.queue.write_texture(
            mask.as_image_copy(),
            &self.mask.0,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.mask.1),
                rows_per_image: None,
            },
            mask.size(),
        );
        self.maps_waiting = self.maps.waiting(&self.painter);
        let [field, town] = self.maps.draw(gpu, &self.painter);
        let sampler = gpu.device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ground maps"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let block = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ground block"),
            size: size_of::<GroundBlock>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        self.block.field_area = self.maps.field_area;
        self.block.town_area = self.maps.town_area;
        self.gpu = Some(OnGpu {
            region,
            indices,
            meshes: vec![[NONE; 3]; self.tiles.tiles.len()],
            instances: vec![NONE; self.tiles.tiles.len()],
            free: Vec::new(),
            blocks,
            block_of,
            pads: BTreeMap::new(),
            block,
            textures: [mask, field, town],
            sampler,
            layout: layouts.ground.clone(),
        });
        self.regroup(lot, gpu);
        self.block_dirty = true;
        self.tiles.changed = true;
        self.pads.dirty.extend(self.pads.tiles.keys().copied());
        self.sync(lot, gpu);
    }

    /// The ground's group 3 made (its textures are new, or the lawn's: `Lawn::refresh`): the lawn's maps (R-14: the
    /// lot's lawn's, else none), then its own.
    pub fn regroup(&self, lot: &mut Lot, gpu: &Gpu) {
        let g = self.gpu.as_ref().expect("attached");
        let views: Vec<_> = g
            .textures
            .iter()
            .map(|t| t.create_view(&Default::default()))
            .collect();
        let view = |i: usize| wgpu::BindingResource::TextureView(&views[i]);
        let resources = [
            view(0),
            view(1),
            view(2),
            wgpu::BindingResource::Sampler(&g.sampler),
            g.block.as_entire_binding(),
        ];
        let none;
        let lawn = match &lot.lawn {
            Some(lawn) => &lawn.maps,
            None => {
                let quality = client_base::quality::GrassQuality {
                    radius: 0.0,
                    density: 1.0,
                    nearest: 0.0,
                };
                none = crate::lawn::Maps::new(gpu, None, &quality, 0, None);
                &none
            }
        };
        let mut entries = lawn.entries();
        let first = entries.len() as u32;
        entries.extend(resources.into_iter().enumerate().map(|(i, resource)| {
            wgpu::BindGroupEntry {
                binding: first + i as u32,
                resource,
            }
        }));
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ground"),
            layout: &g.layout,
            entries: &entries,
        });
        lot.ground = Some(group);
        // (The bundles bind it: recorded again.)
        lot.core.cull.generation += 1;
    }

    /// Each frame: the tiles' levels by the camera's target (`x`, `z`, game space) and the town view's share (`town`:
    /// 0 out of it; `radius`: the camera's), the town's map by its blend (`town_map`, 0..1; `?diag=notownground`: 0),
    /// then what changed written. Whether anything did (the lot draws again).
    pub fn frame(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        (x, z): (f64, f64),
        (town, radius): (f64, f64),
        town_map: f64,
    ) -> bool {
        self.tiles.frame_levels(x, z, town, radius);
        if self.maps_waiting && self.painter.ready() {
            // (Drawn once the path renderer's pipelines are made: a frame after the lot, at worst.)
            self.maps_waiting = false;
            let [field, town] = self.maps.draw(gpu, &self.painter);
            if let Some(g) = &mut self.gpu {
                g.textures[1] = field;
                g.textures[2] = town;
            }
            self.regroup(lot, gpu);
            lot.touch();
        }
        let blend = town_map as f32;
        if self.block.town[0] != blend {
            self.block.town[0] = blend;
            self.block_dirty = true;
        }
        self.sync(lot, gpu)
    }

    /// What the tiles and pads changed, written into the core (made, written again, let go, the level drawn), and
    /// the block. Whether anything was.
    pub fn sync(&mut self, lot: &mut Lot, gpu: &Gpu) -> bool {
        let Some(g) = self.gpu.as_mut() else {
            return false;
        };
        let mut any = false;
        if std::mem::take(&mut self.block_dirty) {
            gpu.queue
                .write_buffer(&g.block, 0, bytemuck::bytes_of(&self.block));
            any = true;
        }
        let core = &mut lot.core;
        let datum = -self.looks.datum as f32;
        let rows = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, datum],
            [0.0, 0.0, 1.0, 0.0],
        ];
        if std::mem::take(&mut self.tiles.changed) {
            any = true;
            let f = self.tiles.frame.expect("laid");
            let pads = self.layout.has_pads();
            let mut moved = false;
            for k in 0..self.tiles.tiles.len() {
                for q in 0..3 {
                    let level = self.tiles.tiles[k].levels[q];
                    let id = g.meshes[k][q];
                    match (level, id) {
                        (None, NONE) => {}
                        (None, id) => {
                            let row = *core.meshes.row(id);
                            // (The coarsest level's room is its block's.)
                            if q != FAR {
                                core.meshes.vertices.free(row.base_vertex, row.vertex_count);
                            }
                            core.meshes.table.set(
                                id,
                                MeshRow {
                                    far: NONE,
                                    ..MeshRow::default()
                                },
                            );
                            g.free.push(id);
                            g.meshes[k][q] = NONE;
                        }
                        (Some(l), id) if l.dirty == Dirty::No && id != NONE => {}
                        (Some(l), id) => {
                            let Some(vertices) = self.tiles.level_vertices(k, q, self.looks.slot)
                            else {
                                continue;
                            };
                            let segs = TILE_LODS[q];
                            let heights = self.tiles.tiles[k].heights.as_deref().expect("shaded");
                            // (In the mesh's own space, as the cull reads it through the instance: the datum is the
                            // instance's, and its lift on a datum moved carries the sphere along.)
                            let sphere = level_sphere(&f.grid(k), segs, heights);
                            if id == NONE || l.dirty == Dirty::Made {
                                let at = if q == FAR {
                                    let (b, t) = g.block_of[k];
                                    g.blocks[b].base + t * vertices.len() as u32
                                } else {
                                    alloc(core, gpu, vertices.len() as u32, id)
                                };
                                core.meshes.vertices.write(
                                    &gpu.queue,
                                    at,
                                    bytemuck::cast_slice(&vertices),
                                );
                                let row = MeshRow {
                                    sphere,
                                    first_index: g.indices[q].0,
                                    index_count: g.indices[q].1,
                                    base_vertex: at,
                                    vertex_count: vertices.len() as u32,
                                    far: NONE,
                                    ..MeshRow::default()
                                };
                                let id = match (id, g.free.pop()) {
                                    (NONE, None) => core.meshes.table.push(row),
                                    (NONE, Some(free)) => {
                                        core.meshes.table.set(free, row);
                                        free
                                    }
                                    (id, free) => {
                                        g.free.extend(free);
                                        core.meshes.table.set(id, row);
                                        id
                                    }
                                };
                                g.meshes[k][q] = id;
                            } else if let Dirty::Rows { r0, r1, .. } = l.dirty {
                                let base = core.meshes.row(id).base_vertex;
                                let m = segs + 1;
                                let write = |at: usize, part: &[Vertex]| {
                                    core.meshes.vertices.write(
                                        &gpu.queue,
                                        base + at as u32,
                                        bytemuck::cast_slice(part),
                                    );
                                };
                                write(r0 * m, &vertices[r0 * m..(r1 + 1) * m]);
                                write(m * m, &vertices[m * m..]);
                                core.meshes.table.edit(id).sphere = sphere;
                            }
                            if let Some(level) = &mut self.tiles.tiles[k].levels[q] {
                                level.dirty = Dirty::No;
                            }
                        }
                    }
                }
                // The tile's instance draws its level.
                let Some(q) = self.tiles.drawn(k) else {
                    continue;
                };
                let mesh = g.meshes[k][q];
                if mesh == NONE {
                    continue;
                }
                let inst = g.instances[k];
                if inst == NONE {
                    // (Dug away over a basement in view: `cutaway.wgsl` `dug`.)
                    let f = tile_flags(pads);
                    let id = core.instances.add(InstanceRow::new(rows, mesh, f));
                    core.draws.place(g.region, Kind::Ground as u32, id);
                    g.instances[k] = id;
                } else if core.instances.get(inst).mesh != mesh {
                    core.instances.table.edit(inst).mesh = mesh;
                    moved = true;
                }
            }
            // The blocks whose every tile draws its coarsest level drawn in their stead, their spheres round them.
            for b in &mut g.blocks {
                let tiles = &self.tiles;
                let joined = b.tiles.iter().all(|&k| {
                    tiles.drawn(k) == Some(FAR)
                        && g.meshes[k][FAR] != NONE
                        && g.instances[k] != NONE
                });
                if joined {
                    let spheres: Vec<[f32; 4]> = b
                        .tiles
                        .iter()
                        .map(|&k| core.meshes.row(g.meshes[k][FAR]).sphere)
                        .collect();
                    let sphere = around(&spheres);
                    if core.meshes.row(b.mesh).sphere != sphere {
                        core.meshes.table.edit(b.mesh).sphere = sphere;
                        moved = true;
                    }
                }
                if joined != b.joined {
                    b.joined = joined;
                    core.instances.set_hidden(b.instance, !joined);
                    for &k in &b.tiles {
                        if g.instances[k] != NONE {
                            core.instances.set_hidden(g.instances[k], joined);
                        }
                    }
                }
            }
            if moved {
                core.draws.touch(g.region);
            }
        }
        // The pads drawn again.
        for k in std::mem::take(&mut self.pads.dirty) {
            any = true;
            for (mesh, inst) in g.pads.remove(&k).unwrap_or_default() {
                core.draws.unplace(g.region, inst);
                core.instances.remove(inst);
                core.meshes.remove(mesh, None);
            }
            let Some(p) = self.pads.tiles.get(&k) else {
                continue;
            };
            let mut made = Vec::new();
            for (mesh, kind) in [(&p.slabs, Kind::Ground), (&p.edges, Kind::Opaque)] {
                if mesh.indices.is_empty() {
                    continue;
                }
                let Some(id) =
                    core.meshes
                        .add(gpu, None, &mesh.vertices, &mesh.indices, false, true)
                else {
                    continue;
                };
                // (The slabs dug away with the land; their stone edges are the lot's, drawn as they are.)
                let dig = if kind == Kind::Ground { DIG } else { 0 };
                let inst = core.instances.add(InstanceRow::new(
                    rows,
                    id,
                    flags::SHOWN | flags::NO_LAMPS | dig,
                ));
                core.draws.place(g.region, kind as u32, inst);
                made.push((id, inst));
            }
            g.pads.insert(k, made);
        }
        if any {
            lot.touch();
        }
        any
    }

    /// The datum taken on (`d`: the viewed lot's pad moved, `applyDatum`): the tiles and pads drawn that much lower from
    /// now on, those drawn now moved down with them.
    pub fn set_datum(&mut self, lot: &mut Lot, d: f64) {
        let dy = (self.looks.datum - d) as f32;
        self.looks.datum = d;
        let Some(g) = &self.gpu else { return };
        let ids: Vec<u32> = (g.instances.iter().copied())
            .chain(g.blocks.iter().map(|b| b.instance))
            .chain(g.pads.values().flatten().map(|(_, i)| *i))
            .filter(|i| *i != NONE)
            .collect();
        lot.lift(false, &ids, dy);
        lot.touch();
    }

    /// A brush's stamp over the samples in `rect` (the field changed already): the tiles round it drawn again, only
    /// the level each draws, only the rows of it the stamp reached. Says the tiles it drew again.
    pub fn stamp(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        rect: client_scene::land_bake::SampleRect,
    ) -> Vec<usize> {
        let tiles = self.tiles.reground(&mut self.layout, rect);
        self.sync(lot, gpu);
        tiles
    }

    /// A stroke done over the samples in `rect`: the tiles there shaded again, and the pads where the land moved
    /// them (all of them with `solved`: `take_roads`). Says the box (m) it reached.
    pub fn stroke_done(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        rect: client_scene::land_bake::SampleRect,
        solved: bool,
    ) -> Option<[f64; 4]> {
        let (bx, moved) = self.tiles.land_done(&mut self.layout, rect, solved)?;
        if moved && self.layout.has_pads() {
            let f = self.frame_of();
            let changed = self.pads.changed(&self.layout, &f, None);
            let redraw = pads::pads_to_redraw(&f, (!solved).then_some(bx), changed);
            self.pads
                .draw(&self.layout, &f, &redraw, self.looks.slot, self.looks.stone);
            self.mask_again(lot, gpu);
        }
        self.maps_again(lot, gpu, false);
        self.sync(lot, gpu);
        Some(bx)
    }

    /// Another town on the same land taken on in place (`relay`; step 2's edits): laid out again, the pads drawn again
    /// in the tiles where a lot came, went or moved or the land changed, the tiles there shaded again, the maps made
    /// again. Says the box (m) whose woods and flowers are to be grown again (R-15), or None when nothing changed (or
    /// it cannot be taken on in place: `can_relay`).
    pub fn relay(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        world: &'w client_base::protocol_world::WorldStructure,
    ) -> Option<[f64; 4]> {
        if !self.layout.can_relay(world) {
            return None;
        }
        let changed = self.layout.relayout(world);
        let f = self.frame_of();
        if self.layout.has_pads() {
            let dirty = self.pads.changed(&self.layout, &f, changed.map(|c| c.rect));
            let redraw = dirty.map_or(PadRedraw::All, PadRedraw::Tiles);
            self.pads
                .draw(&self.layout, &f, &redraw, self.looks.slot, self.looks.stone);
            self.mask_again(lot, gpu);
        }
        self.maps_again(lot, gpu, true);
        let out = changed.map(|c| {
            let bx = Tiles::land_box(&self.layout, &c.rect, tiles::LAND_DONE_PAD, 0.0);
            self.tiles.reshade(&self.layout, bx);
            [
                bx[0].min(c.bx[0]),
                bx[1].min(c.bx[1]),
                bx[2].max(c.bx[2]),
                bx[3].max(c.bx[3]),
            ]
        });
        self.sync(lot, gpu);
        out
    }

    /// A height field taken on or let go of (None: the world's own): every tile shaded again, the pads, their mask and
    /// the maps made again (`redrawLand`).
    pub fn set_land(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        land: Option<client_scene::land_bake::HeightField>,
    ) {
        self.layout.set_land(land);
        self.tiles.redraw_land(&self.layout);
        let f = self.frame_of();
        self.pads.draw(
            &self.layout,
            &f,
            &PadRedraw::All,
            self.looks.slot,
            self.looks.stone,
        );
        self.mask_again(lot, gpu);
        self.maps_again(lot, gpu, true);
        self.sync(lot, gpu);
    }

    /// The pad mask made again from the pads as they are now, and written (its size may change: a new texture).
    fn mask_again(&mut self, lot: &mut Lot, gpu: &Gpu) {
        self.mask = pad_mask(&self.layout);
        self.block.pad_area = [0.0, 0.0, self.mask.1 as f32, self.mask.2 as f32];
        self.block_dirty = true;
        let Some(g) = &mut self.gpu else {
            return;
        };
        let t = &g.textures[0];
        if (t.width(), t.height()) != (self.mask.1, self.mask.2) {
            g.textures[0] = paths::texture(
                gpu,
                "pad mask",
                wgpu::TextureFormat::R8Unorm,
                (self.mask.1, self.mask.2),
                1,
            );
        }
        let t = &g.textures[0];
        gpu.queue.write_texture(
            t.as_image_copy(),
            &self.mask.0,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(self.mask.1),
                rows_per_image: None,
            },
            t.size(),
        );
        self.regroup(lot, gpu);
    }

    /// The maps laid again where they changed (the farmland's key and box, the farmland a stroke farmed or cut; with
    /// `town`, the town's too: another town) and drawn.
    fn maps_again(&mut self, lot: &mut Lot, gpu: &Gpu, town: bool) {
        let key = |l: &LandscapeLayout| l.painter().farmland().map(|f| (f.key.clone(), f.bx));
        let field_now = key(&self.layout);
        if !town && field_now == self.maps.field_key {
            return;
        }
        let mut fresh = maps::Maps::lay(&self.layout);
        if !town {
            fresh.town = self.maps.town.take();
            fresh.town_area = self.maps.town_area;
        }
        fresh.field_key = field_now;
        self.maps = fresh;
        self.block.field_area = self.maps.field_area;
        self.block.town_area = self.maps.town_area;
        self.block_dirty = true;
        if self.gpu.is_none() {
            return;
        }
        self.maps_waiting = self.maps.waiting(&self.painter);
        let [field, town_map] = self.maps.draw(gpu, &self.painter);
        if let Some(g) = &mut self.gpu {
            g.textures[1] = field;
            g.textures[2] = town_map;
        }
        self.regroup(lot, gpu);
    }

    /// GPU bytes held: the tiles' levels' vertices (their indices once a level) and the maps.
    pub fn bytes(&self) -> u64 {
        let levels: usize = self
            .tiles
            .tiles
            .iter()
            .flat_map(|t| {
                t.levels
                    .iter()
                    .enumerate()
                    .filter(|(_, l)| l.is_some())
                    .map(|(q, _)| level_vertices(TILE_LODS[q]))
            })
            .sum();
        (levels * size_of::<Vertex>()) as u64 + self.maps.bytes()
    }
}

/// The pad mask of `layout`'s surface now (a byte a metre, across, down; one empty texel without a surface).
fn pad_mask(layout: &LandscapeLayout) -> (Vec<u8>, u32, u32) {
    let (w, d) = tiles::world_size(layout);
    match layout.surface.as_ref() {
        Some(s) => {
            let all = client_scene::roads::pads::pads_of(s, layout.laid_out().plots.len());
            let (cw, cd) = (w.ceil().max(1.0) as u32, d.ceil().max(1.0) as u32);
            (client_scene::roads::pads::pad_mask(&all, w, d), cw, cd)
        }
        None => (vec![0], 1, 1),
    }
}

/// A tile's instance flags (dug away over a basement in view: `cutaway.wgsl` `dug`).
fn tile_flags(pads: bool) -> u32 {
    flags::SHOWN | flags::NO_LAMPS | DIG | if pads { FLAG_PADS } else { 0 }
}

/// The frame's blocks (`Block`) on the core: each its tiles' coarsest levels' room, the mesh over them (the indices of
/// `BLOCK`² tiles laid once, a block taking as many as it has tiles) and its instance in `region`, hidden. Each tile's
/// (block, place).
fn blocks(
    core: &mut Core,
    gpu: &Gpu,
    f: &TileFrame,
    region: u32,
    pads: bool,
    looks: &Looks,
) -> (Vec<Block>, Vec<(usize, u32)>) {
    let segs = TILE_LODS[FAR];
    let per = level_vertices(segs) as u32;
    let one = level_index_list(segs);
    let list: Vec<u32> = (0..(BLOCK * BLOCK) as u32)
        .flat_map(|t| one.iter().map(move |i| i + t * per))
        .collect();
    let first = match core.meshes.indices.alloc(list.len() as u32) {
        Some(at) => at,
        None => {
            assert!(
                core.meshes.indices.grow(gpu, list.len() as u32),
                "room for the ground's indices"
            );
            core.meshes.indices.alloc(list.len() as u32).expect("grown")
        }
    };
    core.meshes
        .indices
        .write(&gpu.queue, first, bytemuck::cast_slice(&list));
    let rows = [
        [1.0, 0.0, 0.0, 0.0],
        [0.0, 1.0, 0.0, -looks.datum as f32],
        [0.0, 0.0, 1.0, 0.0],
    ];
    let across = f.count.div_ceil(BLOCK);
    let mut block_of = vec![(0, 0); f.count * f.count];
    let mut blocks = Vec::with_capacity(across * across);
    for bj in 0..across {
        for bi in 0..across {
            let tiles: Vec<usize> = (0..BLOCK * BLOCK)
                .map(|t| (bi * BLOCK + t % BLOCK, bj * BLOCK + t / BLOCK))
                .filter(|&(i, j)| i < f.count && j < f.count)
                .map(|(i, j)| j * f.count + i)
                .collect();
            for (t, &k) in tiles.iter().enumerate() {
                block_of[k] = (blocks.len(), t as u32);
            }
            let n = tiles.len() as u32;
            let base = alloc(core, gpu, n * per, NONE);
            let mesh = core.meshes.table.push(MeshRow {
                first_index: first,
                index_count: n * one.len() as u32,
                base_vertex: base,
                vertex_count: n * per,
                far: NONE,
                ..MeshRow::default()
            });
            let instance = core.instances.add(InstanceRow::new(
                rows,
                mesh,
                tile_flags(pads) | flags::HIDDEN,
            ));
            core.draws.place(region, Kind::Ground as u32, instance);
            blocks.push(Block {
                tiles,
                base,
                mesh,
                instance,
                joined: false,
            });
        }
    }
    (blocks, block_of)
}

/// A sphere round `spheres`.
pub(crate) fn around(spheres: &[[f32; 4]]) -> [f32; 4] {
    let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for s in spheres {
        for k in 0..3 {
            lo[k] = lo[k].min(s[k] - s[3]);
            hi[k] = hi[k].max(s[k] + s[3]);
        }
    }
    let c: [f32; 3] = std::array::from_fn(|k| (lo[k] + hi[k]) / 2.0);
    let r = spheres.iter().fold(0f32, |r, s| {
        r.max(((s[0] - c[0]).powi(2) + (s[1] - c[1]).powi(2) + (s[2] - c[2]).powi(2)).sqrt() + s[3])
    });
    [c[0], c[1], c[2], r]
}

/// `n` vertices' room in the core's buffer (the level's old room given back first, `old`; grown when full).
fn alloc(core: &mut Core, gpu: &Gpu, n: u32, old: u32) -> u32 {
    if old != NONE {
        let row = *core.meshes.row(old);
        core.meshes.vertices.free(row.base_vertex, row.vertex_count);
    }
    match core.meshes.vertices.alloc(n) {
        Some(at) => at,
        None => {
            // (Grown behind the loading cover: the core's buffer is replaced, its bind groups made again.)
            assert!(
                core.meshes.vertices.grow(gpu, n),
                "room for the ground's vertices"
            );
            core.meshes.vertices.alloc(n).expect("grown")
        }
    }
}

#[cfg(test)]
pub(crate) mod tests;

/// The `land-shade` job (`job_main`'s `run`, U-07T): `input` is `land_world`'s JSON; the answer every ground tile shaded
/// (`tiles::shade_all`), as `Ground::shaded` takes it.
pub fn shade_job(input: &[u8]) -> Result<Vec<u8>, String> {
    let world: client_base::protocol_world::WorldStructure =
        serde_json::from_slice(input).map_err(|e| e.to_string())?;
    let layout = LandscapeLayout::new(&world, client_scene::nature::Growth::default());
    Ok(tiles::shade_all(&layout))
}
