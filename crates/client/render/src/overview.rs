//! Step 2's painted uses over the town (RUST-PLAN.md 6.5 rows 19 and 20, R-18; today's `pc/useOverlay.ts`): each
//! zoned `USE_CELL` m cell filled in its use's colour, half see-through, with a stronger band round the edge of each
//! patch of one use, and the cells too far from a street to be built on (`hatched`) striped across. Draped over the
//! land `LIFT` m up.
//!
//! The world's cells are cut into square tiles of `TILE` cells, a mesh each. A row's cells of one use are drawn as one
//! strip (a vertex pair at each cell's edge, so it follows the land), and a new layer is compared with the last: only
//! the tiles that hold a changed cell (or a neighbour of one, whose edge band may come or go) are made again, so a
//! brush's stamp costs a tile or four, not the world. From far out the edge bands are kept no thinner on screen than
//! `MIN_EDGE_PX`, by the scale the camera gives (`set_scale`), in steps.
//!
//! This is the CPU rule (`UseOverlay`: each tile's vertices, colours and triangles). shortcut: the tiles are not on
//! the GPU yet (the `use_overlay` row has no caller until step 2 is in `/rs/`, G-14); upload them then.

use client_worldgen::uses::{USE_CELL, USE_COLORS, use_of_code};
use std::collections::BTreeMap;

/// How high over the ground the overlay hangs (m): under step 2's ghosts (0.18).
const LIFT: f64 = 0.12;
/// A tile's side, in cells (256 m).
pub const TILE: i64 = 64;
/// A cell's fill and an edge band's strength (alpha).
const FILL: f64 = 0.36;
const EDGE: f64 = 0.9;
/// A cell too far from a street: its fill fainter, and its stripes (darker) this strong.
const HATCH_FILL: f64 = 0.16;
const STRIPE: f64 = 0.78;
/// How dark a stripe is next to its use's colour (a factor on its channels).
const STRIPE_SHADE: f64 = 0.72;
/// A stripe's reach either side of a cell's diagonal, along a side (m).
const STRIPE_HALF: f64 = 1.0;
/// An edge band's width (m), at least, and the fewest CSS px it is on screen; no wider than this share of a cell.
const EDGE_W: f64 = 0.45;
const MIN_EDGE_PX: f64 = 1.6;
const EDGE_MAX: f64 = 0.4;
/// The scale (m a CSS px) goes in steps of this ratio, only between the scales where the edge bands are `EDGE_W`
/// and `EDGE_MAX` of a cell wide.
const SCALE_STEP: f64 = std::f64::consts::SQRT_2;
const SCALE_LEAST: f64 = EDGE_W / MIN_EDGE_PX;
const SCALE_MOST: f64 = (USE_CELL * EDGE_MAX) / MIN_EDGE_PX;

/// A rectangle of cells: columns `i0` up to (not with) `i1`, rows `j0` up to `j1`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRect {
    pub i0: i64,
    pub j0: i64,
    pub i1: i64,
    pub j1: i64,
}

/// A row's run of one use: `n` cells from column `i`, with its `code`, and whether they are hatched.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UseRun {
    pub i: i64,
    pub n: i64,
    pub code: u8,
    pub hatched: bool,
}

/// The cells that differ between the last codes and hatching (`before`, `had_hatch`; None: none drawn) and the new
/// ones, as the smallest rectangle round them; None where none do. The grids are `cols` wide.
pub fn dirty_rect(
    before: Option<&[u8]>,
    codes: &[u8],
    had_hatch: Option<&[u8]>,
    hatch: Option<&[u8]>,
    cols: i64,
) -> Option<CellRect> {
    let n = codes.len();
    let rows = if cols > 0 {
        (n as i64 + cols - 1) / cols
    } else {
        0
    };
    let Some(before) = before.filter(|b| b.len() == n) else {
        return (n > 0).then_some(CellRect {
            i0: 0,
            j0: 0,
            i1: cols,
            j1: rows,
        });
    };
    let at = |h: Option<&[u8]>, k: usize| h.and_then(|h| h.get(k)).copied().unwrap_or(0);
    let mut r: Option<CellRect> = None;
    for k in 0..n {
        let changed = before[k] != codes[k] || (codes[k] != 0 && at(had_hatch, k) != at(hatch, k));
        if !changed {
            continue;
        }
        let (i, j) = (k as i64 % cols, k as i64 / cols);
        let c = r.get_or_insert(CellRect {
            i0: i,
            j0: j,
            i1: i + 1,
            j1: j + 1,
        });
        c.i0 = c.i0.min(i);
        c.i1 = c.i1.max(i + 1);
        c.j1 = j + 1;
    }
    r
}

/// Row `j`'s runs of one use (none left out) from column `i0` up to `i1`, a new run where the use or the hatching
/// changes. Into `out` (emptied first).
pub fn row_runs(
    codes: &[u8],
    hatch: Option<&[u8]>,
    cols: i64,
    j: i64,
    i0: i64,
    i1: i64,
    out: &mut Vec<UseRun>,
) {
    out.clear();
    let base = j * cols;
    let mut open = false;
    for i in i0..i1 {
        let k = (base + i) as usize;
        let code = codes[k];
        let hatched = code != 0 && hatch.is_some_and(|h| h.get(k).is_some_and(|&v| v != 0));
        if open
            && let Some(run) = out
                .last_mut()
                .filter(|r| r.code == code && r.hatched == hatched)
        {
            run.n += 1;
            continue;
        }
        open = code != 0 && use_of_code(f64::from(code)).is_some();
        if open {
            out.push(UseRun {
                i,
                n: 1,
                code,
                hatched,
            });
        }
    }
}

/// The tiles a rectangle of cells touches, for a grid `cols` × `rows` cells: their indices (row-major in tiles).
pub fn tiles_of(r: CellRect, cols: i64, rows: i64) -> Vec<i64> {
    let up = |a: i64| (a + TILE - 1).div_euclid(TILE);
    let across = up(cols);
    let (t0, u0) = (r.i0.div_euclid(TILE).max(0), r.j0.div_euclid(TILE).max(0));
    let (t1, u1) = (
        across.min(up(cols.min(r.i1))),
        up(rows).min(up(rows.min(r.j1))),
    );
    (u0..u1)
        .flat_map(|u| (t0..t1).map(move |t| u * across + t))
        .collect()
}

/// A tile's mesh: positions (game space), sRGB colours with their alpha, triangles; shown or put out.
#[derive(Clone, Debug, Default)]
pub struct TileMesh {
    pub positions: Vec<[f32; 3]>,
    pub colours: Vec<[u8; 4]>,
    pub indices: Vec<u32>,
    pub shown: bool,
}

impl TileMesh {
    fn vertex(&mut self, x: f64, y: f64, z: f64, rgb: [u8; 3], alpha: f64) -> u32 {
        self.positions.push([x as f32, y as f32, z as f32]);
        self.colours
            .push([rgb[0], rgb[1], rgb[2], (alpha * 255.0).round() as u8]);
        self.positions.len() as u32 - 1
    }
}

/// Each use's colour (sRGB bytes) by code, and its stripes' darker one (index 0: none).
fn palette() -> (Vec<[u8; 3]>, Vec<[u8; 3]>) {
    let mut rgb = vec![[0; 3]];
    let mut shade = vec![[0; 3]];
    for hex in USE_COLORS {
        let c: [u8; 3] = std::array::from_fn(|k| {
            u8::from_str_radix(&hex[1 + 2 * k..3 + 2 * k], 16).unwrap_or(0)
        });
        shade.push(c.map(|v| (f64::from(v) * STRIPE_SHADE).round() as u8));
        rgb.push(c);
    }
    (rgb, shade)
}

/// The overlay as drawn (`useOverlay.ts` `UseOverlayDraw`).
pub struct UseOverlay {
    rgb: Vec<[u8; 3]>,
    shade: Vec<[u8; 3]>,
    /// The tiles by index.
    pub tiles: BTreeMap<i64, TileMesh>,
    /// What is drawn: the codes and hatching, the grid's size, the land's key, the scale and the layer.
    codes: Option<Vec<u8>>,
    hatch: Option<Vec<u8>>,
    cols: i64,
    rows: i64,
    land: Option<String>,
    drawn_scale: f64,
    layer: i64,
    /// M a CSS px where the camera looks, in `SCALE_STEP` steps (0: not given yet).
    scale: f64,
    /// Tiles made again by the last `set` (the benches' and the tests').
    pub remade: u32,
}

impl Default for UseOverlay {
    fn default() -> Self {
        UseOverlay::new()
    }
}

impl UseOverlay {
    pub fn new() -> UseOverlay {
        let (rgb, shade) = palette();
        UseOverlay {
            rgb,
            shade,
            tiles: BTreeMap::new(),
            codes: None,
            hatch: None,
            cols: 0,
            rows: 0,
            land: None,
            drawn_scale: -1.0,
            layer: -1,
            scale: 0.0,
            remade: 0,
        }
    }

    /// How many m a CSS px is where the camera looks. True if that crossed a step: the overlay is to be drawn again.
    pub fn set_scale(&mut self, metres_per_px: f64) -> bool {
        let m = metres_per_px.clamp(SCALE_LEAST, SCALE_MOST);
        let scale = SCALE_STEP.powf((m.ln() / SCALE_STEP.ln() - 1e-9).ceil());
        if scale == self.scale {
            return false;
        }
        self.scale = scale;
        true
    }

    /// Draws `uses` (a layer's cells unpacked, `cols`, `rows`; None: none) with `hatched` (a byte per cell) draped
    /// over `drape`, on `layer`. `land`: a key that changes when the land under it does (every tile draped again).
    /// Only the tiles with a cell changed since the last call are made again.
    pub fn set(
        &mut self,
        uses: Option<(&[u8], i64, i64)>,
        hatched: Option<&[u8]>,
        drape: &dyn Fn(f64, f64) -> f64,
        layer: i64,
        land: &str,
    ) {
        self.remade = 0;
        let Some((codes, cols, rows)) = uses.filter(|u| u.1 > 0 && u.2 > 0) else {
            self.clear();
            return;
        };
        let hatch = hatched.filter(|h| h.len() == codes.len());
        let whole = cols != self.cols
            || rows != self.rows
            || self.land.as_deref() != Some(land)
            || self.scale != self.drawn_scale
            || layer != self.layer;
        let rect = if whole {
            Some(CellRect {
                i0: 0,
                j0: 0,
                i1: cols,
                j1: rows,
            })
        } else {
            dirty_rect(
                self.codes.as_deref(),
                codes,
                self.hatch.as_deref(),
                hatch,
                cols,
            )
        };
        if whole {
            for t in self.tiles.values_mut() {
                t.shown = false;
            }
            (self.cols, self.rows, self.drawn_scale, self.layer) = (cols, rows, self.scale, layer);
            self.land = Some(land.to_string());
        }
        self.codes = Some(codes.to_vec());
        self.hatch = hatch.map(<[u8]>::to_vec);
        let Some(r) = rect else {
            return;
        };
        // (A neighbour of a changed cell may gain or lose its edge band.)
        let grown = CellRect {
            i0: r.i0 - 1,
            j0: r.j0 - 1,
            i1: r.i1 + 1,
            j1: r.j1 + 1,
        };
        for t in tiles_of(grown, cols, rows) {
            self.draw_tile(t, drape);
        }
    }

    /// Nothing drawn; the next `set` draws every tile.
    pub fn clear(&mut self) {
        for t in self.tiles.values_mut() {
            t.shown = false;
        }
        (self.codes, self.hatch) = (None, None);
        (self.cols, self.rows) = (0, 0);
    }

    /// Tile `t` made again from the codes drawn.
    fn draw_tile(&mut self, t: i64, drape: &dyn Fn(f64, f64) -> f64) {
        let codes = self.codes.as_deref().expect("set");
        let hatch = self.hatch.as_deref();
        let (cols, rows) = (self.cols, self.rows);
        let across = (cols + TILE - 1) / TILE;
        let (i0, j0) = ((t % across) * TILE, (t / across) * TILE);
        let (i1, j1) = (cols.min(i0 + TILE), rows.min(j0 + TILE));
        let edge = (USE_CELL * EDGE_MAX).min(EDGE_W.max(MIN_EDGE_PX * self.scale));
        let mut m = TileMesh::default();
        let at = |i: i64, j: i64| {
            if i < 0 || j < 0 || i >= cols || j >= rows {
                0
            } else {
                codes[(j * cols + i) as usize]
            }
        };
        let mut runs = Vec::new();
        let c = USE_CELL;
        for j in j0..j1 {
            let z = j as f64 * c;
            row_runs(codes, hatch, cols, j, i0, i1, &mut runs);
            for run in &runs {
                let rgb = self.rgb[run.code as usize];
                let (x0, x1) = (run.i as f64 * c, (run.i + run.n) as f64 * c);
                let fill = if run.hatched { HATCH_FILL } else { FILL };
                strip(&mut m, [x0, x1], run.n, [z, z + c], rgb, fill, drape);
                if run.hatched {
                    for k in 0..run.n {
                        stripes(
                            &mut m,
                            (run.i + k) as f64 * c,
                            z,
                            self.shade[run.code as usize],
                            drape,
                        );
                    }
                }
                // Edge bands: along the run's top and bottom where the row beyond has another use, and at its ends
                // where the cell beside it has.
                for (dj, za, zb) in [(-1, z, z + edge), (1, z + c - edge, z + c)] {
                    let mut from = -1;
                    for k in 0..=run.n {
                        let open = k < run.n && at(run.i + k, j + dj) != run.code;
                        if open && from < 0 {
                            from = k;
                        }
                        if !open && from >= 0 {
                            let xs = [(run.i + from) as f64 * c, (run.i + k) as f64 * c];
                            strip(&mut m, xs, k - from, [za, zb], rgb, EDGE, drape);
                            from = -1;
                        }
                    }
                }
                if at(run.i - 1, j) != run.code {
                    strip(&mut m, [x0, x0 + edge], 1, [z, z + c], rgb, EDGE, drape);
                }
                if at(run.i + run.n, j) != run.code {
                    strip(&mut m, [x1 - edge, x1], 1, [z, z + c], rgb, EDGE, drape);
                }
            }
        }
        // (An empty tile is put out.)
        m.shown = !m.indices.is_empty();
        if m.shown {
            self.remade += 1;
        }
        self.tiles.insert(t, m);
    }
}

/// A band from `x0` to `x1` m (in `pieces` pieces, so it follows the land) and from `za` to `zb` m, draped.
fn strip(
    m: &mut TileMesh,
    [x0, x1]: [f64; 2],
    pieces: i64,
    [za, zb]: [f64; 2],
    rgb: [u8; 3],
    alpha: f64,
    drape: &dyn Fn(f64, f64) -> f64,
) {
    let first = m.positions.len() as u32;
    for k in 0..=pieces {
        let x = x0 + (x1 - x0) * k as f64 / pieces as f64;
        m.vertex(x, drape(x, za) + LIFT, za, rgb, alpha);
        m.vertex(x, drape(x, zb) + LIFT, zb, rgb, alpha);
    }
    for k in 0..pieces as u32 {
        let a = first + k * 2;
        m.indices.extend([a, a + 2, a + 3, a, a + 3, a + 1]);
    }
}

/// A hatched cell's stripes, from (`x`, `z`): the band along its diagonal and the corners of the bands either side.
fn stripes(m: &mut TileMesh, x: f64, z: f64, rgb: [u8; 3], drape: &dyn Fn(f64, f64) -> f64) {
    let (c, a) = (USE_CELL, STRIPE_HALF);
    let mut v = |u: f64, w: f64| m.vertex(x + u, drape(x + u, z + w) + LIFT, z + w, rgb, STRIPE);
    let hex = [
        v(0.0, 0.0),
        v(a, 0.0),
        v(c, c - a),
        v(c, c),
        v(c - a, c),
        v(0.0, a),
    ];
    let corners = [
        v(c - a, 0.0),
        v(c, 0.0),
        v(c, a),
        v(0.0, c - a),
        v(a, c),
        v(0.0, c),
    ];
    for k in 1..5 {
        m.indices.extend([hex[0], hex[k], hex[k + 1]]);
    }
    m.indices.extend(corners);
}

#[cfg(test)]
mod tests;
