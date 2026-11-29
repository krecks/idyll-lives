//! The lots' pads on a land the town follows, as the ground draws them: a port of `nature.ts`' `padDraws`,
//! `padsChanged` and `redrawBuilt`'s choice. Inside a lot the terrain is not drawn (the pad mask, a byte a metre:
//! `client_scene::roads::pads::pad_mask`), and each lot's pad is a slab at its level in the ground's colours, with its
//! retaining edges in the foundations' stone (`pad_geometry`), one mesh of each a ground tile.

use super::tiles::{TILE, TileFrame};
use crate::gpu::meshes::Vertex;
use client_scene::geometry::{Geo, Indices, MeshOptions};
use client_scene::land_bake::SampleRect as LandRect;
use client_scene::nature::LandscapeLayout;
use client_scene::roads::pads::{Pad, pad_geometry, pads_of};
use std::collections::{BTreeMap, BTreeSet, HashSet};

/// Which of the pads' tiles to draw again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PadRedraw {
    All,
    Tiles(BTreeSet<usize>),
}

/// `redrawBuilt`'s choice once roads or lots moved: all the pads where the surface was solved whole (`bx` None:
/// `take_roads`) or nothing is known of what moved (`changed` None), else those round a pad that moved (`changed`,
/// `Pads::changed`) and those over `bx` (where the ground was shaded again, so the slabs take its colours).
pub fn pads_to_redraw(
    frame: &TileFrame,
    bx: Option<[f64; 4]>,
    changed: Option<BTreeSet<usize>>,
) -> PadRedraw {
    match (bx, changed) {
        (Some(bx), Some(mut set)) => {
            set.extend(frame.tiles_in(bx));
            PadRedraw::Tiles(set)
        }
        _ => PadRedraw::All,
    }
}

/// A mesh of the pads, as the core takes it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadMesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
}

/// One tile's pads: its slabs (the ground's material) and its retaining edges (the foundations' stone, both faces).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PadTile {
    pub slabs: PadMesh,
    pub edges: PadMesh,
}

/// The pads as last drawn.
#[derive(Clone, Debug, Default)]
pub struct Pads {
    pub list: Vec<Pad>,
    /// Each ground tile's pads (only tiles with some).
    pub tiles: BTreeMap<usize, PadTile>,
    /// The tiles drawn again since the GPU last caught up (all of `tiles` the first time).
    pub dirty: BTreeSet<usize>,
}

fn key(p: &Pad) -> String {
    format!("{},{},{},{},{}", p.x, p.z, p.w, p.d, p.y)
}

/// `geo` as the core's vertices in material `slot`, both faces with `both`.
fn mesh_of(geo: &Geo, slot: u16, both: bool) -> PadMesh {
    let m = geo.mesh_data(MeshOptions {
        colors: true,
        cut: false,
    });
    let colours = m.colors.unwrap_or_default();
    let count = m.positions.len() / 3;
    let vertex = |i: usize, flip: f32| Vertex {
        position: [
            m.positions[i * 3],
            m.positions[i * 3 + 1],
            m.positions[i * 3 + 2],
        ],
        normal: [0, 1, 2].map(|k| (m.normals[i * 3 + k] * flip * 32767.0).round() as i16),
        slot,
        colour: [0, 1, 2, 3].map(|k| colours.get(i * 4 + k).copied().unwrap_or(255)),
        uv: [m.positions[i * 3], m.positions[i * 3 + 2]],
    };
    let mut vertices: Vec<Vertex> = (0..count).map(|i| vertex(i, 1.0)).collect();
    let mut indices: Vec<u32> = match m.indices {
        Indices::U16(i) => i.into_iter().map(u32::from).collect(),
        Indices::U32(i) => i,
    };
    if both {
        // (The TS's material is double-sided: the back faces as triangles of their own, their normals turned.)
        vertices.extend((0..count).map(|i| vertex(i, -1.0)));
        let back: Vec<u32> = indices
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|t| [t[0], t[2], t[1]].map(|i| i + count as u32))
            .collect();
        indices.extend(back);
    }
    crate::lot::wound(&vertices, &mut indices);
    PadMesh { vertices, indices }
}

impl Pads {
    /// The ground tiles whose pads are to be drawn again for the surface as it is now: those within reach of a lot
    /// whose pad came, went or moved since they were drawn, and those over `land` (where the land changed). None: all
    /// of them (none drawn yet, or no surface).
    pub fn changed(
        &self,
        layout: &LandscapeLayout,
        frame: &TileFrame,
        land: Option<LandRect>,
    ) -> Option<BTreeSet<usize>> {
        let surface = layout.surface.as_ref()?;
        if self.tiles.is_empty() {
            return None;
        }
        let pads = pads_of(surface, layout.laid_out().plots.len());
        let now: HashSet<String> = pads.iter().map(key).collect();
        let was: HashSet<String> = self.list.iter().map(key).collect();
        // (A lot's retaining edges are drawn by the higher of two lots side by side: a pad moved changes its
        // neighbours' too.)
        let reach = 2.0 + pads.iter().map(|p| p.w.max(p.d)).fold(0.0, f64::max);
        let mut out = BTreeSet::new();
        let moved = pads
            .iter()
            .filter(|q| !was.contains(&key(q)))
            .chain(self.list.iter().filter(|q| !now.contains(&key(q))));
        for p in moved {
            out.extend(frame.tiles_in([
                p.x - reach,
                p.z - reach,
                p.x + p.w + reach,
                p.z + p.d + reach,
            ]));
        }
        if let Some(land) = land {
            out.extend(frame.tiles_in(super::tiles::Tiles::land_box(
                layout,
                &land,
                super::tiles::LAND_DONE_PAD,
                0.0,
            )));
        }
        Some(out)
    }

    /// The pads drawn for `layout`'s surface as it is now (nothing without one): the tiles `redraw` says (all: every
    /// tile's again); `slab`, `stone`: the ground's and the foundations' material slots.
    pub fn draw(
        &mut self,
        layout: &LandscapeLayout,
        frame: &TileFrame,
        redraw: &PadRedraw,
        slab: u16,
        stone: u16,
    ) {
        let Some(surface) = layout.surface.as_ref() else {
            return;
        };
        let all = pads_of(surface, layout.laid_out().plots.len());
        let count = frame.count;
        let group_of = |x: f64, z: f64| -> f64 {
            let j = ((z - frame.z0) / TILE)
                .floor()
                .clamp(0.0, (count - 1) as f64);
            let i = ((x - frame.x0) / TILE)
                .floor()
                .clamp(0.0, (count - 1) as f64);
            j * count as f64 + i
        };
        // (For some tiles: the pads within reach of them, whose slabs, edges and neighbours' edges may fall in them.)
        let pads: Vec<Pad> = match redraw {
            PadRedraw::All => all.clone(),
            PadRedraw::Tiles(dirty) => {
                let reach = 2.0 + all.iter().map(|p| p.w.max(p.d)).fold(0.0, f64::max);
                let boxes: Vec<[f64; 4]> = dirty
                    .iter()
                    .map(|&k| {
                        let (_, _, tx, tz) = frame.corner(k);
                        [tx - reach, tz - reach, tx + TILE + reach, tz + TILE + reach]
                    })
                    .collect();
                all.iter()
                    .filter(|p| {
                        boxes.iter().any(|b| {
                            p.x < b[2] && p.x + p.w > b[0] && p.z < b[3] && p.z + p.d > b[1]
                        })
                    })
                    .copied()
                    .collect()
            }
        };
        self.list = all;
        let painter = layout.painter();
        let geos = pad_geometry(
            &|x, z| layout.terrain_at(x, z),
            &pads,
            &group_of,
            &|x, z, y, out| {
                let mut c = client_scene::environment::RGB::default();
                let lawn = painter.terrain_colour(x, z, y, &mut c);
                *out = [c.r, c.g, c.b];
                lawn
            },
            &|x, z| [(x - frame.x0) / frame.size, (z - frame.z0) / frame.size],
        );
        let keys: Vec<usize> = match redraw {
            PadRedraw::All => {
                let mut k: BTreeSet<usize> = self.tiles.keys().copied().collect();
                k.extend(geos.list.iter().map(|(id, _)| *id as usize));
                k.into_iter().collect()
            }
            PadRedraw::Tiles(dirty) => dirty.iter().copied().collect(),
        };
        for k in keys {
            self.tiles.remove(&k);
            self.dirty.insert(k);
            let Some(g) = geos.get(k as f64) else {
                continue;
            };
            self.tiles.insert(
                k,
                PadTile {
                    slabs: mesh_of(&g.slabs, slab, false),
                    edges: mesh_of(&g.edges, stone, true),
                },
            );
        }
    }
}
