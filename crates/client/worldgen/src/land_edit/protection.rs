//! The built land the brushes keep off: where a lot or a road stands, and how far the editor may change each sample.

use super::*;

// ---- Built land: what the brushes keep off --------------------------------------------------

/// The flat ground round what is built before the brushes may change the land at all (m), and over how far they come in fully.
pub const APRON: f64 = 6.0;
pub const APRON_FADE: f64 = 8.0;
/// Water keeps this far off a lot (m), and this much more than half its width off a road.
pub const LOT_SHORE: f64 = 3.0;
pub const ROAD_SHORE: f64 = 2.0;
/// What counts as built round a road: half its width and this verge (m).
const ROAD_VERGE: f64 = 2.0;

/// A world's built land: its size, its lots (x, z, w, d), its roads and trails.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct BuiltLand {
    pub width: f64,
    pub depth: f64,
    pub plots: Vec<[f64; 4]>,
    pub roads: Vec<RoadPlan>,
}

/// The built land of a world as the game or the menus' preview has it.
pub fn built_of(world: &WorldStructure) -> BuiltLand {
    BuiltLand {
        width: world.width,
        depth: world.depth,
        plots: world.plots.iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
        roads: world
            .meta
            .as_ref()
            .and_then(|m| m.roads.clone())
            .unwrap_or_default(),
    }
}

/// What the brushes may do where, from a world's built land, per sample.
#[derive(Clone, Debug, PartialEq)]
pub struct Protection {
    pub cols: usize,
    pub rows: usize,
    /// Each sample's distance (m) from what is built (two chamfer passes).
    pub dist: Vec<f32>,
    /// 1 where water is refused.
    pub dry: Vec<u8>,
    /// 1 where water is refused but for the roads.
    pub dry_lots: Vec<u8>,
}

impl Protection {
    pub fn new(cols: usize, rows: usize, built: Option<&BuiltLand>) -> Self {
        let mut me = Protection {
            cols,
            rows,
            dist: vec![1e9; cols * rows],
            dry: vec![0; cols * rows],
            dry_lots: vec![0; cols * rows],
        };
        if let Some(b) = built {
            me.survey(b);
        }
        me
    }

    /// How far sample (i, j) may change (0..1).
    pub fn free(&self, i: f64, j: f64) -> f64 {
        let d = self.dist[(j * self.cols as f64 + i) as usize] as f64;
        if d >= APRON + APRON_FADE {
            1.0
        } else {
            smoothstep(APRON, APRON + APRON_FADE, d)
        }
    }

    /// Whether sample (i, j) may be under water.
    pub fn wettable(&self, i: f64, j: f64) -> bool {
        self.dry[(j * self.cols as f64 + i) as usize] == 0
    }

    /// Whether sample (i, j) may be under water if the roads there are bridged: off lots and buildings.
    pub fn bridgeable(&self, i: f64, j: f64) -> bool {
        self.dry_lots[(j * self.cols as f64 + i) as usize] == 0
    }

    fn survey(&mut self, built: &BuiltLand) {
        let (cols, rows) = (self.cols, self.rows);
        let c = LAND_CELL;
        let span = |lo: f64, hi: f64, n: usize| {
            (
                jmax(0.0, (lo / c).ceil()),
                jmin(n as f64 - 1.0, (hi / c).floor()),
            )
        };
        fn mark<T: Copy>(
            into: &mut [T],
            value: T,
            cols: usize,
            (i0, i1): (f64, f64),
            (j0, j1): (f64, f64),
        ) {
            let mut j = j0;
            while j <= j1 {
                let mut i = i0;
                while i <= i1 {
                    into[(j * cols as f64 + i) as usize] = value;
                    i += 1.0;
                }
                j += 1.0;
            }
        }
        for &[x, z, w, d] in &built.plots {
            mark(
                &mut self.dist,
                0.0,
                cols,
                span(x, x + w, cols),
                span(z, z + d, rows),
            );
            let (sx, sz) = (
                span(x - LOT_SHORE, x + w + LOT_SHORE, cols),
                span(z - LOT_SHORE, z + d + LOT_SHORE, rows),
            );
            mark(&mut self.dry, 1, cols, sx, sz);
            mark(&mut self.dry_lots, 1, cols, sx, sz);
        }
        for r in &built.roads {
            let reach = r.width / 2.0 + ROAD_VERGE.max(ROAD_SHORE);
            for n in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[n], r.points[n + 1]);
                let (dx, dz) = (bx - ax, bz - az);
                let l2 = dx * dx + dz * dz;
                let l2 = if l2 == 0.0 { 1.0 } else { l2 };
                let (i0, i1) = span(jmin(ax, bx) - reach, jmax(ax, bx) + reach, cols);
                let (j0, j1) = span(jmin(az, bz) - reach, jmax(az, bz) + reach, rows);
                let mut j = j0;
                while j <= j1 {
                    let mut i = i0;
                    while i <= i1 {
                        let (px, pz) = (i * c - ax, j * c - az);
                        let t = jmax(0.0, jmin(1.0, (px * dx + pz * dz) / l2));
                        let d = pmath::hypot(px - dx * t, pz - dz * t) - r.width / 2.0;
                        let k = (j * cols as f64 + i) as usize;
                        if d <= ROAD_VERGE {
                            self.dist[k] = 0.0;
                        }
                        if d <= ROAD_SHORE {
                            self.dry[k] = 1;
                        }
                        i += 1.0;
                    }
                    j += 1.0;
                }
            }
        }
        let dist = &mut self.dist;
        let diag = c * std::f64::consts::SQRT_2;
        let mut relax = |k: usize, n: usize, cost: f64| {
            if (dist[n] as f64) + cost < dist[k] as f64 {
                dist[k] = (dist[n] as f64 + cost) as f32;
            }
        };
        for j in 0..rows {
            for i in 0..cols {
                let k = j * cols + i;
                if i > 0 {
                    relax(k, k - 1, c);
                }
                if j > 0 {
                    relax(k, k - cols, c);
                    if i > 0 {
                        relax(k, k - cols - 1, diag);
                    }
                    if i < cols - 1 {
                        relax(k, k - cols + 1, diag);
                    }
                }
            }
        }
        for j in (0..rows).rev() {
            for i in (0..cols).rev() {
                let k = j * cols + i;
                if i < cols - 1 {
                    relax(k, k + 1, c);
                }
                if j < rows - 1 {
                    relax(k, k + cols, c);
                    if i < cols - 1 {
                        relax(k, k + cols + 1, diag);
                    }
                    if i > 0 {
                        relax(k, k + cols - 1, diag);
                    }
                }
            }
        }
    }
}
