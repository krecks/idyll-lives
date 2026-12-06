//! A big world's ground tiles, the CPU side: a port of the tile half of `web/src/render/pc/nature.ts` (`terrainTiles`,
//! `tileFrame`, `tileGrid`, `tilesIn`, `landBox`, `reground`, `tileHeights`, `roadLevels`, `frameLevels`,
//! `refreshLevel`, `redrawTile`, `landDone`'s tiles, `redrawLand`'s, `drawnAt`) and of `writeTileLevel`,
//! `tileIndexBuffer` and `tileBox`.
//!
//! The landscape's square in `TILE` m tiles, each with three levels (64, 32 and 16 quads across) and a skirt hanging
//! from its edges (no cracks where neighbours differ). Only the finest grid is shaded (heights and colours, a ring past
//! the tile for its normals; both kept, the colours as bytes); the coarser take every second and fourth of its points.
//! The finest level is made only for the tiles near enough to draw it (`frame_levels`), and let go again far off.
//!
//! Nothing here touches the GPU: each level says what its GPU copy needs (`Level::dirty`: made, or rows written
//! again), and `ground::Ground` (`mod.rs`) writes that into the core's buffers. Unlike the TS, every level can be
//! written in place (its vertices sit in the core's mega buffer at a known offset), so a stamp never makes a new
//! mesh: there is no "live" level kept on the CPU and no "made anew" on a level's first stamp.

use crate::gpu::meshes::Vertex;
use client_base::noise::smoothstep;
use client_scene::land_bake::rect_box;
use client_scene::land_bake::{CELL as LAND_CELL, SampleRect as LandRect};
use client_scene::nature::{GROUND_TILE, LandscapeLayout};
use client_scene::roads::country_roads::ROAD_VERGE;

/// The tiles' side (m).
pub const TILE: f64 = GROUND_TILE;
/// Each level's quads across (the distances it changes at are the preset's, `OpenWorldQuality.tiles`).
pub const TILE_LODS: [usize; 3] = [64, 32, 16];
/// How far (m) past a stroke's samples the ground is shaded again once it's done: the zones' soft edges and the beach
/// lean on them.
pub const LAND_DONE_PAD: f64 = 16.0;
/// How far past the world's edge a height field's edge carries (`LandscapeLayout.ground`).
pub const LAND_EDGE_FADE_M: f64 = 60.0;

/// The ground tiles' layout: the landscape's square's corner and side, tiles across, and the finest level's quads
/// across (`s`), their size (`c`) and its grid's points across with a ring (`n`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileFrame {
    pub x0: f64,
    pub z0: f64,
    pub size: f64,
    pub count: usize,
    pub s: usize,
    pub c: f64,
    pub n: usize,
}

impl TileFrame {
    /// The frame of `layout`'s terrain square (`terrain_grid`), centred on its world.
    pub fn of(layout: &LandscapeLayout) -> TileFrame {
        let (size, _) = layout.terrain_grid();
        let (w, d) = world_size(layout);
        let s = TILE_LODS[0];
        TileFrame {
            x0: w / 2.0 - size / 2.0,
            z0: d / 2.0 - size / 2.0,
            size,
            count: (size / TILE).ceil() as usize,
            s,
            c: TILE / s as f64,
            n: s + 3,
        }
    }

    /// Tile `k`'s place: across, down, and its corner (m).
    pub fn corner(&self, k: usize) -> (usize, usize, f64, f64) {
        let (i, j) = (k % self.count, k / self.count);
        (i, j, self.x0 + i as f64 * TILE, self.z0 + j as f64 * TILE)
    }

    /// Tile `k`'s finest grid as `write_level` reads it.
    pub fn grid(&self, k: usize) -> TileGrid {
        let (_, _, tx, tz) = self.corner(k);
        TileGrid {
            s: self.s,
            c: self.c,
            n: self.n,
            tx,
            tz,
            x1: self.x0 + self.size,
            z1: self.z0 + self.size,
        }
    }

    /// Tile `k`'s finest grid (x and z; y to be set), a ring of one past it for the normals: (col, row) from -1 to
    /// S + 1, row 0 at its far (max z) edge. The last tiles across and down reach past the landscape's square: their
    /// points past it are drawn in to its edge, so the ground stops there.
    pub fn positions(&self, k: usize) -> Vec<f32> {
        let g = self.grid(k);
        let mut out = vec![0f32; self.n * self.n * 3];
        let mut v = 0;
        for row in -1..=(g.s as i64 + 1) {
            for col in -1..=(g.s as i64 + 1) {
                out[v * 3] = g.x1.min(g.tx + col as f64 * g.c) as f32;
                out[v * 3 + 2] = g.z1.min(g.tz + (g.s as f64 - row as f64) * g.c) as f32;
                v += 1;
            }
        }
        out
    }

    /// The ground tiles a box (m) reaches (their grids' rings too), by index.
    pub fn tiles_in(&self, bx: [f64; 4]) -> Vec<usize> {
        let (x0, z0, count, c) = (self.x0, self.z0, self.count as f64, self.c);
        let i0 = 0f64.max(((bx[0] - c - x0) / TILE).floor());
        let j0 = 0f64.max(((bx[1] - c - z0) / TILE).floor());
        let i1 = (count - 1.0).min(((bx[2] + c - x0) / TILE).floor());
        let j1 = (count - 1.0).min(((bx[3] + c - z0) / TILE).floor());
        let mut out = Vec::new();
        let mut j = j0;
        while j <= j1 {
            let mut i = i0;
            while i <= i1 {
                out.push((j * count + i) as usize);
                i += 1.0;
            }
            j += 1.0;
        }
        out
    }
}

/// Where a ground tile's finest grid lies: `s` quads across, `c` m apart, `n` points across with the ring of one past
/// it, its corner (`tx`, `tz`), and the landscape's square's far edges (`x1`, `z1`), where its points stop. Point
/// (col, row), each from -1, is `(row + 1) * n + col + 1`; row 0 at the tile's far (max z) edge.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileGrid {
    pub s: usize,
    pub c: f64,
    pub n: usize,
    pub tx: f64,
    pub tz: f64,
    pub x1: f64,
    pub z1: f64,
}

/// A level `segs` quads across: its grid's points and then each edge's again for the skirt.
pub const fn level_vertices(segs: usize) -> usize {
    (segs + 1) * (segs + 1) + 4 * (segs + 1)
}

pub const fn level_indices(segs: usize) -> usize {
    segs * segs * 6 + 4 * segs * 12
}

/// The indices of a level `segs` quads across (the same for every tile: one range a level, shared by every tile's).
pub fn level_index_list(segs: usize) -> Vec<u32> {
    let m = (segs + 1) as u32;
    let s = segs as u32;
    let mut idx = Vec::with_capacity(level_indices(segs));
    for row in 0..s {
        for cc in 0..s {
            idx.extend_from_slice(&[
                cc + 1 + (row + 1) * m,
                cc + 1 + row * m,
                cc + row * m,
                cc + (row + 1) * m,
                cc + 1 + (row + 1) * m,
                cc + row * m,
            ]);
        }
    }
    // The skirt: each edge's points again (from `m * m`, an edge after another), joined to the edge both ways round.
    for e in 0..4u32 {
        let low = m * m + e * m;
        for q in 0..s {
            let (a, b) = (edge(e, q, s, m), edge(e, q + 1, s, m));
            let (la, lb) = (low + q, low + q + 1);
            idx.extend_from_slice(&[a, b, lb, a, lb, la, a, lb, b, a, la, lb]);
        }
    }
    idx
}

/// The `q`th point of edge `e` (0 the far row, 1 the near row, 2 the low column, 3 the high column).
fn edge(e: u32, q: u32, segs: u32, m: u32) -> u32 {
    match e {
        0 => q,
        1 => segs * m + q,
        2 => q * m,
        _ => q * m + segs,
    }
}

/// The world's size the layout lays out (m): its width and its ground storey's depth (`groundDepth`).
pub fn world_size(layout: &LandscapeLayout) -> (f64, f64) {
    let w = layout.laid_out();
    (w.width, w.storey_depth.unwrap_or(w.depth))
}

/// A normal as the static vertex stores it.
fn snorm(v: f64) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Writes level `segs` of a tile (every `S / segs`th point of its finest grid `g`, its `heights` and its `colours`)
/// into `out` (its `level_vertices(segs)` vertices, material `slot`): the rows of its grid from `r0` to `r1`, then its
/// skirt, a cell and a metre down from its edges. Normals from the finest heights round each point. Colours only with
/// `colours` (else those in `out` are kept). The uv is the point's x and z (the ground's maps are laid by position).
#[allow(clippy::too_many_arguments)]
pub fn write_level(
    out: &mut [Vertex],
    g: &TileGrid,
    segs: usize,
    heights: &[f32],
    colours: Option<&[u8]>,
    r0: usize,
    r1: usize,
    slot: u16,
) {
    let (s, c, n) = (g.s, g.c, g.n);
    let step = s / segs;
    let m = segs + 1;
    let inv = 1.0 / (2.0 * c);
    let h = |p: usize| f64::from(heights[p]);
    for row in r0..=r1 {
        let fr = row * step;
        let z = g.z1.min(g.tz + (s - fr) as f64 * c);
        for cc in 0..m {
            let fc = cc * step;
            let p = (fr + 1) * n + fc + 1;
            let x = g.x1.min(g.tx + fc as f64 * c);
            // (Rows run towards -z: the slope along z is the other way round.)
            let dx = (h(p + 1) - h(p - 1)) * inv;
            let dz = (h(p - n) - h(p + n)) * inv;
            let l = 1.0 / (dx * dx + 1.0 + dz * dz).sqrt();
            let v = &mut out[row * m + cc];
            v.position = [x as f32, heights[p], z as f32];
            v.normal = [snorm(-dx * l), snorm(l), snorm(-dz * l)];
            v.slot = slot;
            v.uv = [x as f32, z as f32];
            if let Some(cols) = colours {
                v.colour.copy_from_slice(&cols[p * 4..p * 4 + 4]);
            }
        }
    }
    // The skirt: each edge's points again, lower.
    let drop = (c * step as f64 + 1.0) as f32;
    for e in 0..4u32 {
        for q in 0..m {
            let mut v = out[edge(e, q as u32, segs as u32, m as u32) as usize];
            v.position[1] -= drop;
            out[m * m + e as usize * m + q] = v;
        }
    }
}

/// A tile level's bounds sphere: round its square, from its lowest height less the skirt's drop to its highest
/// (`tileBox`).
pub fn level_sphere(g: &TileGrid, segs: usize, heights: &[f32]) -> [f32; 4] {
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for &v in heights {
        lo = lo.min(f64::from(v));
        hi = hi.max(f64::from(v));
    }
    lo -= g.c * (g.s / segs) as f64 + 1.0;
    let (x0, x1) = (g.tx, g.x1.min(g.tx + g.s as f64 * g.c));
    let (z0, z1) = (g.tz, g.z1.min(g.tz + g.s as f64 * g.c));
    let r = ((x1 - x0).powi(2) + (hi - lo).powi(2) + (z1 - z0).powi(2)).sqrt() / 2.0;
    [
        ((x0 + x1) / 2.0) as f32,
        ((lo + hi) / 2.0) as f32,
        ((z0 + z1) / 2.0) as f32,
        r as f32,
    ]
}

/// What a level's GPU copy has to catch up on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dirty {
    /// Nothing.
    No,
    /// Made (a new mesh): all of it written.
    Made,
    /// Rows `r0` to `r1` of its grid (and its skirt) written again, the colours too with `colours`.
    Rows { r0: usize, r1: usize, colours: bool },
}

/// One of a tile's levels, made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Level {
    /// Which making it is (the tiles' count of levels made: a level let go and made again is another).
    pub id: u32,
    /// How often it was written since made (its box with it).
    pub written: u32,
    pub dirty: Dirty,
}

impl Level {
    /// Rows `r0..=r1` written again (all with `r0 == 0` and `r1 == segs`).
    fn rows(&mut self, r0: usize, r1: usize, colours: bool) {
        self.written += 1;
        self.dirty = match self.dirty {
            Dirty::Made => Dirty::Made,
            Dirty::No => Dirty::Rows { r0, r1, colours },
            Dirty::Rows {
                r0: a,
                r1: b,
                colours: c,
            } => Dirty::Rows {
                r0: a.min(r0),
                r1: b.max(r1),
                colours: c || colours,
            },
        };
    }
}

/// A ground tile: where its middle is, the level drawn, its levels (the finest only while it is near enough to draw
/// it), its finest grid's colours as shaded (RGBA bytes, sRGB, its ring too) and heights (m), the levels a brush
/// changed the heights of while another was drawn (a bit each: written when next drawn), and how the roads level the
/// land at each point of its grid, once a brush has reached it.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub x: f64,
    pub z: f64,
    pub lod: usize,
    pub levels: [Option<Level>; 3],
    pub kept: Option<Vec<u8>>,
    pub heights: Option<Vec<f32>>,
    pub stale: u8,
    pub road_levels: Option<Vec<f32>>,
}

/// Colours 0..1 as bytes (a tile's kept colours: 18 KB, not the 72 of floats).
pub fn bytes_of(colors: &[f32]) -> Vec<u8> {
    colors
        .iter()
        .map(|&c| client_base::js::round(f64::from(c) * 255.0).clamp(0.0, 255.0) as u8)
        .collect()
}

/// A grid's heights (the y of its `positions`).
pub fn heights_of(positions: &[f32]) -> Vec<f32> {
    positions.iter().skip(1).step_by(3).copied().collect()
}

/// Every tile of `layout`'s frame shaded (`Tiles::shade_tile`'s numbers): the tiles across (u32), then a tile at a time
/// its colours' bytes (`bytes_of`) and its heights (f32). What the `land-shade` job sends back (U-07T).
pub fn shade_all(layout: &LandscapeLayout) -> Vec<u8> {
    let frame = TileFrame::of(layout);
    let painter = layout.painter();
    let mut out = (frame.count as u32).to_le_bytes().to_vec();
    for k in 0..frame.count * frame.count {
        let mut positions = frame.positions(k);
        let mut colors = vec![0f32; positions.len() / 3 * 4];
        painter.shade_terrain(&mut positions, &mut colors);
        out.extend(bytes_of(&colors));
        out.extend(heights_of(&positions).iter().flat_map(|h| h.to_le_bytes()));
    }
    out
}

/// The ground tiles of a landscape (see the file's comment).
#[derive(Clone, Debug, Default)]
pub struct Tiles {
    pub frame: Option<TileFrame>,
    pub tiles: Vec<Tile>,
    /// The levels made so far (`Level::id`).
    made: u32,
    /// Where `frame_levels` last looked from, and how far into the town view (the radius in 10 m steps; -1 out of it).
    framed_at: client_base::chunks::LookedFrom,
    framed_town: i64,
    /// The finest and middle levels' reach (m): `OpenWorldQuality.tiles`.
    pub reach: [f64; 2],
    /// Something changed since the GPU last caught up (`Ground::sync`).
    pub changed: bool,
}

impl Tiles {
    /// The tiles of `layout`'s square, none made yet (`shade_tile` each); `reach`: the preset's `tiles`.
    pub fn new(layout: &LandscapeLayout, reach: [f64; 2]) -> Tiles {
        let frame = TileFrame::of(layout);
        let tiles = (0..frame.count * frame.count)
            .map(|k| {
                let (_, _, tx, tz) = frame.corner(k);
                Tile {
                    x: tx + TILE / 2.0,
                    z: tz + TILE / 2.0,
                    lod: 1,
                    levels: [None; 3],
                    kept: None,
                    heights: None,
                    stale: 0,
                    road_levels: None,
                }
            })
            .collect();
        Tiles {
            frame: Some(frame),
            tiles,
            made: 0,
            framed_at: Default::default(),
            framed_town: -1,
            reach,
            changed: true,
        }
    }

    fn frame(&self) -> TileFrame {
        self.frame.expect("tiles laid")
    }

    fn make(&mut self, k: usize, q: usize) {
        self.made += 1;
        self.tiles[k].levels[q] = Some(Level {
            id: self.made,
            written: 0,
            dirty: Dirty::Made,
        });
        self.changed = true;
    }

    /// Tile `k` shaded from `layout` (heights and colours of its finest grid, kept) and its two coarser levels made:
    /// `terrainTiles`' work for one tile (the TS's worker shades a few ahead; A-04's job worker will).
    pub fn shade_tile(&mut self, layout: &LandscapeLayout, k: usize) {
        let mut positions = self.frame().positions(k);
        let mut colors = vec![0f32; positions.len() / 3 * 4];
        layout.painter().shade_terrain(&mut positions, &mut colors);
        let t = &mut self.tiles[k];
        t.kept = Some(bytes_of(&colors));
        t.heights = Some(heights_of(&positions));
        self.make(k, 1);
        self.make(k, 2);
    }

    /// Every tile's heights and colours in `shade_all`'s form, for `shade_from` on the same land laid with other
    /// streets (step 2's edits), then only the tiles they change shaded again (`reshade`). None while a tile has none.
    pub fn shaded(&self) -> Option<Vec<u8>> {
        let frame = self.frame?;
        let mut out = (frame.count as u32).to_le_bytes().to_vec();
        for t in &self.tiles {
            out.extend_from_slice(t.kept.as_ref()?);
            out.extend(t.heights.as_ref()?.iter().flat_map(|h| h.to_le_bytes()));
        }
        Some(out)
    }

    /// Every tile's heights and colours as `shade_all` sent them (a job worker's, the same land: U-07T) kept as
    /// `shade_tile` keeps its own, the coarser levels made. False (nothing kept): they are not this frame's tiles.
    pub fn shade_from(&mut self, shaded: &[u8]) -> bool {
        let Some(frame) = self.frame else {
            return false;
        };
        let per = frame.n * frame.n;
        let tiles = frame.count * frame.count;
        if shaded.len() != 4 + tiles * per * 8
            || shaded[..4] != (frame.count as u32).to_le_bytes()
            || self.tiles.len() != tiles
        {
            return false;
        }
        for (k, tile) in shaded[4..].chunks_exact(per * 8).enumerate() {
            let (colours, heights) = tile.split_at(per * 4);
            let t = &mut self.tiles[k];
            t.kept = Some(colours.to_vec());
            t.heights = Some(
                heights
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|h| f32::from_le_bytes(*h))
                    .collect(),
            );
            self.make(k, 1);
            self.make(k, 2);
        }
        true
    }

    /// Tile `k`'s level `q` from its heights and colours as kept now: written into its mesh where it has one, else
    /// made (`refreshLevel`).
    fn refresh_level(&mut self, k: usize, q: usize) {
        let t = &mut self.tiles[k];
        t.stale &= !(1 << q);
        match &mut t.levels[q] {
            Some(level) => level.rows(0, TILE_LODS[q], true),
            None => self.make(k, q),
        }
        self.changed = true;
    }

    /// `frameTiles`' levels: each tile's by distance from the camera's target (`x`, `z`), chosen again once it moves
    /// (in the town view, `town` > 0, from up its radius: `hypot(d, town × radius)`). Its finest made as it comes near
    /// and let go once it is far off; a level a brush changed while another was drawn, written again.
    pub fn frame_levels(&mut self, x: f64, z: f64, town: f64, radius: f64) {
        // (The camera's target still, as far out: nothing changes.)
        let level = if town > 0.0 {
            client_base::js::round(radius / 10.0) as i64
        } else {
            -1
        };
        if !self.framed_at.moved(x, z, 0.5) && level == self.framed_town {
            return;
        }
        self.framed_town = level;
        let [near, mid] = self.reach;
        let lift = town * radius;
        for k in 0..self.tiles.len() {
            let t = &self.tiles[k];
            let d = if town > 0.0 {
                client_base::pmath::hypot3(t.x - x, t.z - z, lift)
            } else {
                client_base::pmath::hypot(t.x - x, t.z - z)
            };
            let lod = if d < near {
                0
            } else if d < mid {
                1
            } else {
                2
            };
            if lod == t.lod {
                continue;
            }
            self.tiles[k].lod = lod;
            self.changed = true;
            let t = &self.tiles[k];
            if t.levels[lod].is_none() && t.heights.is_some() && t.kept.is_some() {
                self.make(k, lod);
            } else if t.stale & (1 << lod) != 0 {
                self.refresh_level(k, lod);
            }
            let t = &mut self.tiles[k];
            if lod == 2 && t.levels[0].is_some() {
                t.levels[0] = None;
                t.stale &= !1;
            }
        }
    }

    /// The level tile `k` draws now (its lod's, or the one it had while that is not made).
    pub fn drawn(&self, k: usize) -> Option<usize> {
        let t = &self.tiles[k];
        if t.levels[t.lod].is_some() {
            return Some(t.lod);
        }
        (0..3).rev().find(|&q| t.levels[q].is_some())
    }

    /// The box (m) round the samples in `rect` the land's drawing leans on, `pad` m out, and on past the world's edge
    /// where it reaches it (and `along` m more each way there).
    pub fn land_box(layout: &LandscapeLayout, rect: &LandRect, pad: f64, along: f64) -> [f64; 4] {
        let field = layout.height_field().expect("a height field");
        let (w, d) = world_size(layout);
        let mut bx = rect_box(rect, pad);
        let fade = LAND_EDGE_FADE_M + pad;
        if rect.i0 <= 0.0 || rect.j0 <= 0.0 || rect.i1 >= field.cols || rect.j1 >= field.rows {
            bx = [bx[0] - along, bx[1] - along, bx[2] + along, bx[3] + along];
        }
        if rect.i0 <= 0.0 {
            bx[0] = bx[0].min(-fade);
        }
        if rect.j0 <= 0.0 {
            bx[1] = bx[1].min(-fade);
        }
        if rect.i1 >= field.cols {
            bx[2] = bx[2].max(w.max(field.cols * LAND_CELL) + fade);
        }
        if rect.j1 >= field.rows {
            bx[3] = bx[3].max(d.max(field.rows * LAND_CELL) + fade);
        }
        bx
    }

    /// Tile `k`'s heights at the points of its finest grid in `bx` (m) worked out again from the land as it is (all
    /// of them the first time); says the rows of its grid (from 0, its ring's -1 to `S + 1`) they are in.
    fn tile_heights(&mut self, layout: &LandscapeLayout, k: usize, bx: [f64; 4]) -> (i64, i64) {
        let frame = self.frame();
        let g = frame.grid(k);
        let (s, c, n) = (g.s as i64, g.c, g.n);
        let t = &mut self.tiles[k];
        let (mut c0, mut c1, mut r0, mut r1) = (-1i64, s + 1, -1i64, s + 1);
        if t.heights.is_some() {
            // (A point past the landscape's square stands on its edge: in the box if the edge is.)
            c0 = (-1i64).max(((bx[0] - g.tx) / c).ceil() as i64);
            c1 = if bx[2] >= g.x1 {
                s + 1
            } else {
                (s + 1).min(((bx[2] - g.tx) / c).floor() as i64)
            };
            r0 = if bx[3] >= g.z1 {
                -1
            } else {
                (-1i64).max((s as f64 - (bx[3] - g.tz) / c).ceil() as i64)
            };
            r1 = (s + 1).min((s as f64 - (bx[1] - g.tz) / c).floor() as i64);
        } else {
            t.heights = Some(vec![0.0; n * n]);
        }
        if c1 < c0 || r1 < r0 {
            return (1, 0);
        }
        // (`heightAt`, the roads' levelling kept by point: the roads don't move as the land is shaped.)
        if !layout.has_pads() && t.road_levels.is_none() {
            t.road_levels = Some(road_levels(layout, &frame.positions(k)));
        }
        let levels = if layout.has_pads() {
            None
        } else {
            t.road_levels.as_deref()
        };
        let h = t.heights.as_mut().expect("made above");
        for row in r0..=r1 {
            let z = g.z1.min(g.tz + (s - row) as f64 * c);
            for col in c0..=c1 {
                let x = g.x1.min(g.tx + col as f64 * c);
                let p = ((row + 1) * n as i64 + col + 1) as usize;
                h[p] = match levels {
                    None => layout.terrain_at(x, z) as f32,
                    Some(lv) => {
                        let gr = layout.ground(x, z);
                        (gr + (f64::from(lv[p * 2 + 1]) - gr) * f64::from(lv[p * 2])) as f32
                    }
                };
            }
        }
        (r0 + 1, r1 + 1)
    }

    /// A height field's samples in `rect` changed (a brush's stamp): the ground tiles there drawn again from it, with
    /// the colours they had (`kept`; shaded again once the stroke is done, `land_done`). Only the heights of the
    /// tiles' points in the stamp's box are worked out again, and only the level each tile draws is written, the rows
    /// of it they are in (the others are written when the tile next draws them, `frame_levels`, or when the stroke is
    /// done). Says the tiles it drew again. (The grass's ground and the water there: R-14, R-16, from the same box,
    /// `land_box(rect, LAND_CELL, 0)`.)
    pub fn reground(&mut self, layout: &mut LandscapeLayout, rect: LandRect) -> Vec<usize> {
        if layout.height_field().is_none() || self.frame.is_none() {
            return Vec::new();
        }
        // (On a land its town follows, drawn from the field there until the stroke is done: `landChanged`.)
        layout.land_stamped(rect);
        let bx = Self::land_box(layout, &rect, LAND_CELL, 0.0);
        let tiles = self.frame().tiles_in(bx);
        let rows: Vec<(i64, i64)> = tiles
            .iter()
            .map(|&k| self.tile_heights(layout, k, bx))
            .collect();
        for (&k, &(r0, r1)) in tiles.iter().zip(&rows) {
            let t = &self.tiles[k];
            if t.kept.is_none() || t.heights.is_none() {
                continue;
            }
            // (The rows of the level drawn whose points, or their neighbours for the normals, moved.)
            let lod = t.lod;
            let step = (TILE_LODS[0] / TILE_LODS[lod]) as f64;
            let lo = 0f64.max(((r0 - 1) as f64 / step).ceil()) as i64;
            let hi = (TILE_LODS[lod] as f64).min(((r1 + 1) as f64 / step).floor()) as i64;
            match &mut self.tiles[k].levels[lod] {
                Some(level) if hi >= lo => {
                    level.rows(lo as usize, hi as usize, false);
                    self.changed = true;
                }
                _ => self.refresh_level(k, lod),
            }
            let t = &mut self.tiles[k];
            for q in 0..TILE_LODS.len() {
                if q != lod && t.levels[q].is_some() {
                    t.stale |= 1 << q;
                }
            }
        }
        tiles
    }

    /// The tiles of `bx` (m) shaded again from `layout` (heights and colours, kept) and their levels written again
    /// (`landDone`'s and `relay`'s tiles, `redrawTile`).
    pub fn reshade(&mut self, layout: &LandscapeLayout, bx: [f64; 4]) -> Vec<usize> {
        let Some(frame) = self.frame else {
            return Vec::new();
        };
        let tiles = frame.tiles_in(bx);
        for &k in &tiles {
            self.redraw_tile(layout, k);
        }
        tiles
    }

    /// Tile `k` shaded again: its heights and colours kept, and its levels drawn again from them (the finest only if
    /// it has one).
    pub fn redraw_tile(&mut self, layout: &LandscapeLayout, k: usize) {
        let mut positions = self.frame().positions(k);
        let mut colors = vec![0f32; positions.len() / 3 * 4];
        layout.painter().shade_terrain(&mut positions, &mut colors);
        let t = &mut self.tiles[k];
        t.kept = Some(bytes_of(&colors));
        t.heights = Some(heights_of(&positions));
        for q in 0..TILE_LODS.len() {
            if self.tiles[k].levels[q].is_some() {
                self.refresh_level(k, q);
            }
        }
    }

    /// A stroke of the brushes done over the samples in `rect`: the land's water, top and zones measured again
    /// (`LandscapeLayout::land_changed`), then the ground tiles there shaded again (their colours too). Says the box
    /// (m) it reached and whether the roads or lots moved (`built_moved`: their pads drawn again, `pads`). The grass,
    /// the flow map and the sheet over that box: R-14, R-16.
    pub fn land_done(
        &mut self,
        layout: &mut LandscapeLayout,
        rect: LandRect,
        solved: bool,
    ) -> Option<([f64; 4], bool)> {
        layout.height_field()?;
        self.frame?;
        let exits = layout.land_exits().to_vec();
        let changed = layout.land_changed(rect, solved);
        let mut bx = Self::land_box(
            layout,
            &changed,
            LAND_DONE_PAD,
            client_scene::land_bake::ROUND_REACH,
        );
        // (A river drawn out to the edge, or away from it: the valley past the edge came, went or moved with it.)
        if let Some(v) = layout.valleys_moved(&exits) {
            bx = [
                bx[0].min(v[0]),
                bx[1].min(v[1]),
                bx[2].max(v[2]),
                bx[3].max(v[3]),
            ];
        }
        // (The fields the stroke reached are farmed or not, and cut, a whole field at once: up to 2.16 of the
        // patchwork's sizes across, their hedges' shade 3.1 m past their edges.)
        let size = layout.painter().patchwork().map_or(0.0, |p| p.grid.size);
        let fields = if size > 0.0 { 2.16 * size + 3.1 } else { 0.0 };
        if fields > 0.0 {
            bx = [
                bx[0] - fields,
                bx[1] - fields,
                bx[2] + fields,
                bx[3] + fields,
            ];
        }
        self.reshade(layout, bx);
        let moved = std::mem::take(&mut layout.built_moved);
        Some((bx, moved))
    }

    /// The land drawn again whole (a height field taken on or let go of): every tile shaded again, its stale bits
    /// cleared, its levels written again (`redrawLand`'s tiles).
    pub fn redraw_land(&mut self, layout: &LandscapeLayout) {
        for k in 0..self.tiles.len() {
            self.tiles[k].stale = 0;
            self.redraw_tile(layout, k);
        }
    }

    /// The terrain's height as drawn now at (`x`, `z`): between the points of its tile's finest grid (None: no tile
    /// there, or not shaded yet).
    pub fn drawn_at(&self, x: f64, z: f64) -> Option<f64> {
        let f = self.frame?;
        let (ti, tj) = (((x - f.x0) / TILE).floor(), ((z - f.z0) / TILE).floor());
        if ti < 0.0 || tj < 0.0 || ti >= f.count as f64 || tj >= f.count as f64 {
            return None;
        }
        let k = tj as usize * f.count + ti as usize;
        let h = self.tiles.get(k)?.heights.as_ref()?;
        let (_, _, tx, tz) = f.corner(k);
        let s = f.s as f64;
        let (fc, fr) = ((x - tx) / f.c, s - (z - tz) / f.c);
        let (c0, r0) = ((s - 1.0).min(fc.floor()), (s - 1.0).min(fr.floor()));
        let (u, v) = (fc - c0, fr - r0);
        let at = |cc: f64, rr: f64| f64::from(h[((rr + 1.0) as usize) * f.n + cc as usize + 1]);
        Some(
            (at(c0, r0) * (1.0 - u) + at(c0 + 1.0, r0) * u) * (1.0 - v)
                + (at(c0, r0 + 1.0) * (1.0 - u) + at(c0 + 1.0, r0 + 1.0) * u) * v,
        )
    }

    /// Level `q` of tile `k` as vertices (for its GPU copy): from its heights and colours as kept now.
    pub fn level_vertices(&self, k: usize, q: usize, slot: u16) -> Option<Vec<Vertex>> {
        let t = &self.tiles[k];
        let (heights, kept) = (t.heights.as_ref()?, t.kept.as_ref()?);
        let segs = TILE_LODS[q];
        let mut out = vec![Vertex::default(); level_vertices(segs)];
        write_level(
            &mut out,
            &self.frame().grid(k),
            segs,
            heights,
            Some(kept),
            0,
            segs,
            slot,
        );
        Some(out)
    }
}

/// How the roads level the land at each point of a tile's grid (`heightAt`): how much of the way (0..1) to the height
/// it is levelled to (a pair a point).
pub fn road_levels(layout: &LandscapeLayout, positions: &[f32]) -> Vec<f32> {
    let mut out = vec![0f32; positions.len() / 3 * 2];
    for (p, q) in positions
        .as_chunks::<3>()
        .0
        .iter()
        .zip(out.as_chunks_mut::<2>().0)
    {
        let Some(road) = layout.roads.near(f64::from(p[0]), f64::from(p[2])) else {
            continue;
        };
        q[0] = (1.0
            - smoothstep(
                road.width / 2.0 + 0.4,
                road.width / 2.0 + ROAD_VERGE,
                road.dist,
            )) as f32;
        q[1] = (road.h - 0.02) as f32;
    }
    out
}
