//! Updating the surface after an edit: the land settled under what is built, and the land graded round roads and lots.

use super::*;

impl<'a> BuiltSurface<'a> {
    /// Solves it all again from the land as it is now (after a stroke changed `self.land`): what moved.
    pub fn update(&mut self, _rect: &LandRect) -> SurfaceChange {
        let old_y: Vec<Vec<f32>> = self.profiles.iter().map(|p| p.y.clone()).collect();
        let old_pads = self.pads.clone();
        let old_land = self.conformed.clone();
        self.solve();
        self.sigs = OnceCell::new();
        let mut bumped: Vec<f64> = Vec::new();
        let mut roads: Vec<usize> = Vec::new();
        for (r, p) in self.profiles.iter().enumerate() {
            let mut moved = false;
            for i in 0..p.y.len() {
                if (p.y[i] as f64 - old_y[r][i] as f64).abs() <= MOVED {
                    continue;
                }
                moved = true;
                bumped.push(chunk_at(p.x[i] as f64, p.z[i] as f64));
            }
            if moved {
                roads.push(r);
            }
        }
        let mut plots: Vec<usize> = Vec::new();
        for (i, &y) in self.pads.iter().enumerate() {
            if (y - old_pads[i]).abs() <= MOVED {
                continue;
            }
            plots.push(i);
            let p = &self.plots[i];
            bumped.extend(chunks_in(p.x, p.z, p.x + p.w, p.z + p.d));
        }
        let mut seen: HashSet<i64> = HashSet::new();
        for c in bumped {
            if seen.insert(c as i64) {
                *self.versions.entry(c as i64).or_insert(0) += 1;
            }
        }
        if !roads.is_empty() || !plots.is_empty() {
            self.moved += 1;
        }
        let mut rect: Option<LandRect> = None;
        for k in 0..old_land.len() {
            if (old_land[k] as f64 - self.conformed[k] as f64).abs() <= MOVED {
                continue;
            }
            let (i, j) = ((k % self.cols) as f64, (k / self.cols) as f64);
            rect = Some(match rect {
                Some(r) => LandRect {
                    i0: r.i0.min(i),
                    j0: r.j0.min(j),
                    i1: r.i1.max(i + 1.0),
                    j1: r.j1.max(j + 1.0),
                },
                None => LandRect {
                    i0: i,
                    j0: j,
                    i1: i + 1.0,
                    j1: j + 1.0,
                },
            });
        }
        SurfaceChange { roads, plots, rect }
    }

    /// The land under and round what is built kept within reach of it after the earth brushes changed it in `rect`:
    /// changes `self.land` in place; the samples it changed (None: none) and what moved in all.
    /// `passes`: usually `SETTLE_PASSES`.
    pub fn settle_cuts(
        &mut self,
        rect: &LandRect,
        passes: usize,
        before: Option<&[i16]>,
    ) -> (Option<LandRect>, SurfaceChange) {
        let (cols, rows) = (self.cols as f64, self.rows as f64);
        let mut changed: Option<LandRect> = None;
        let mut window = *rect;
        let mut roads: Vec<usize> = Vec::new();
        let mut plots: Vec<usize> = Vec::new();
        let mut moved: Option<LandRect> = None;
        for pass in 0..=passes {
            let change = self.update(&window);
            roads.extend(change.roads);
            plots.extend(change.plots);
            moved = join_rect(moved, change.rect);
            if pass == passes {
                break;
            }
            let w = window;
            let m = SETTLE_MARGIN;
            let (i0, j0, i1, j1) = (
                jmax(0.0, w.i0 - m),
                jmax(0.0, w.j0 - m),
                jmin(cols, w.i1 + m),
                jmin(rows, w.j1 + m),
            );
            let mut clamped: Option<LandRect> = None;
            let mut j = j0;
            while j < j1 {
                let mut i = i0;
                while i < i1 {
                    let (ii, jj) = (i, j);
                    i += 1.0;
                    let k = (jj * cols + ii) as usize;
                    if wet(&self.land, k) {
                        continue;
                    }
                    let mut reach = if self.deep.as_ref().is_some_and(|d| d[k] != 0) {
                        CUT_MAX_MOTORWAY
                    } else {
                        CUT_MAX
                    };
                    if self.kind[k] == 0 {
                        let mut n = 0;
                        while n < 8 && reach > RETAIN_MAX {
                            let (ni, nj) = (ii + NEAR8[n][0], jj + NEAR8[n][1]);
                            if ni >= 0.0
                                && nj >= 0.0
                                && ni < cols
                                && nj < rows
                                && self.kind[(nj * cols + ni) as usize] == 2
                            {
                                reach = RETAIN_MAX;
                            }
                            n += 1;
                        }
                    }
                    let g = if self.held[k].is_nan() {
                        self.conformed[k]
                    } else {
                        self.held[k]
                    } as f64;
                    let h = self.land.h[k] as f64 / 100.0;
                    let had = before.map_or(0.0, |b| (b[k] as f64 / 100.0 - g).abs());
                    if h <= g + jmax(reach, had) + 0.005 && h >= g - jmax(reach, had) - 0.005 {
                        continue;
                    }
                    let to = jmax(reach * SETTLE_SHORT, had);
                    self.land.h[k] = cm(jmin(g + to, jmax(g - to, h)));
                    clamped = join_rect(
                        clamped,
                        Some(LandRect {
                            i0: ii,
                            j0: jj,
                            i1: ii + 1.0,
                            j1: jj + 1.0,
                        }),
                    );
                }
                j += 1.0;
            }
            let Some(c) = clamped else { break };
            changed = join_rect(changed, Some(c));
            window = join_rect(Some(window), Some(c)).unwrap();
        }
        roads.sort_unstable();
        roads.dedup();
        plots.sort_unstable();
        plots.dedup();
        (
            changed,
            SurfaceChange {
                roads,
                plots,
                rect: moved,
            },
        )
    }
}

impl<'a> BuiltSurface<'a> {
    pub(super) fn solve_land(&mut self) {
        let (cols, rows) = (self.cols, self.rows);
        let (colsf, rowsf) = (cols as f64, rows as f64);
        let n = cols * rows;
        self.built_y.fill(f32::NAN);
        self.kind.fill(0);
        let mut near = vec![f32::INFINITY; n];
        let mut ceiling = vec![f32::INFINITY; n];
        let c = LAND_CELL;
        let mut deep = if self.roads.iter().any(|r| is_separated(r.kind)) {
            Some(vec![0_u8; n])
        } else {
            None
        };
        for (road, r) in self.roads.iter().enumerate() {
            if self.draped(road) {
                continue;
            }
            let ls = &self.lens[road];
            let half = r.width / 2.0;
            let reach = half + c * std::f64::consts::SQRT_2;
            let spans = bridge_spans(r);
            let raised = &self.raised[road];
            let motor = u8::from(is_separated(r.kind));
            let waters: Vec<[f64; 2]> = spans
                .iter()
                .map(|span| {
                    let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
                    let mut s = span[0];
                    while s <= span[1] {
                        let p = point_at(&r.points, s, ls).p;
                        let k = jmin(rowsf - 1.0, jmax(0.0, js::round(p[1] / c))) * colsf
                            + jmin(colsf - 1.0, jmax(0.0, js::round(p[0] / c)));
                        if wet(&self.land, k as usize) {
                            (from, to) = (jmin(from, s), jmax(to, s));
                        }
                        s += 1.0;
                    }
                    if from <= to {
                        [from - DECK_DRY, to + DECK_DRY]
                    } else {
                        [f64::NEG_INFINITY, f64::INFINITY]
                    }
                })
                .collect();
            for k in 0..r.points.len().saturating_sub(1) {
                let (a, b) = (r.points[k], r.points[k + 1]);
                let (ax, az) = (a[0], a[1]);
                let (dx, dz) = (b[0] - ax, b[1] - az);
                let l2 = dx * dx + dz * dz;
                let l = l2.sqrt();
                let i0 = jmax(0.0, ((jmin(ax, b[0]) - reach) / c).ceil());
                let i1 = jmin(colsf - 1.0, ((jmax(ax, b[0]) + reach) / c).floor());
                let j0 = jmax(0.0, ((jmin(az, b[1]) - reach) / c).ceil());
                let j1 = jmin(rowsf - 1.0, ((jmax(az, b[1]) + reach) / c).floor());
                let mut j = j0;
                while j <= j1 {
                    let mut i = i0;
                    while i <= i1 {
                        let (ii, jj) = (i, j);
                        i += 1.0;
                        let px = ii * c - ax;
                        let pz = jj * c - az;
                        let t = if l2 > 0.0 {
                            clamp01((px * dx + pz * dz) / l2)
                        } else {
                            0.0
                        };
                        let ox = px - dx * t;
                        let oz = pz - dz * t;
                        let d = (ox * ox + oz * oz).sqrt();
                        let at = (jj * colsf + ii) as usize;
                        if !raised.is_empty() {
                            let s = ls[k]
                                + (if l2 > 0.0 {
                                    (px * dx + pz * dz) / l2
                                } else {
                                    0.0
                                }) * l;
                            if within(raised, s) {
                                if d <= half + DECK_APRON {
                                    ceiling[at] =
                                        jmin(ceiling[at] as f64, self.road_y(road, s) - DECK_UNDER)
                                            as f32;
                                }
                                continue;
                            }
                        }
                        let under = d <= half;
                        if under {
                            if d >= near[at] as f64 && self.kind[at] != BESIDE {
                                continue;
                            }
                        } else if d > reach
                            || (near[at] < f32::INFINITY && self.kind[at] != BESIDE)
                            || d >= near[at] as f64
                        {
                            continue;
                        }
                        let s = ls[k] + t * l;
                        if spans.iter().any(|sp| s >= sp[0] && s <= sp[1]) {
                            if d <= half + DECK_APRON
                                && spans.iter().zip(&waters).any(|(sp, w)| {
                                    s >= sp[0] && s <= sp[1] && (s < w[0] || s > w[1])
                                })
                            {
                                ceiling[at] =
                                    jmin(ceiling[at] as f64, self.road_y(road, s) - DECK_UNDER)
                                        as f32;
                            }
                            if !under {
                                continue;
                            }
                            near[at] = d as f32;
                            self.built_y[at] = f32::NAN;
                            self.kind[at] = 0;
                            continue;
                        }
                        near[at] = d as f32;
                        self.built_y[at] = self.road_y(road, s) as f32;
                        self.kind[at] = if under { 1 } else { BESIDE };
                        if let Some(deep) = deep.as_mut() {
                            deep[at] = motor;
                        }
                    }
                    j += 1.0;
                }
            }
        }
        let mut boxed = vec![0_u8; n];
        for (pi, p) in self.plots.iter().enumerate() {
            let pad = self.pads[pi];
            let mut j = jmax(0.0, (p.z / c).ceil());
            while j <= jmin(rowsf - 1.0, ((p.z + p.d) / c).floor()) {
                let mut i = jmax(0.0, (p.x / c).ceil());
                while i <= jmin(colsf - 1.0, ((p.x + p.w) / c).floor()) {
                    let at = (j * colsf + i) as usize;
                    self.built_y[at] = if self.kind[at] == 2 {
                        jmax(self.built_y[at] as f64, pad)
                    } else {
                        pad
                    } as f32;
                    self.kind[at] = 2;
                    boxed[at] = 1;
                    i += 1.0;
                }
                j += 1.0;
            }
        }
        let mut skirt = vec![f32::INFINITY; n];
        let mut skirt_y = vec![0.0_f32; n];
        for (pi, p) in self.plots.iter().enumerate() {
            let pad = self.pads[pi];
            let (i0, i1) = (
                jmax(0.0, ((p.x - c) / c).floor() + 1.0),
                jmin(colsf - 1.0, ((p.x + p.w + c) / c).ceil() - 1.0),
            );
            let (j0, j1) = (
                jmax(0.0, ((p.z - c) / c).floor() + 1.0),
                jmin(rowsf - 1.0, ((p.z + p.d + c) / c).ceil() - 1.0),
            );
            let mut j = j0;
            while j <= j1 {
                let mut i = i0;
                while i <= i1 {
                    let at = (j * colsf + i) as usize;
                    let (ii, jj) = (i, j);
                    i += 1.0;
                    if boxed[at] != 0 || self.kind[at] != 0 || wet(&self.land, at) {
                        continue;
                    }
                    let d = pmath::hypot(
                        jmax(jmax(p.x - ii * c, 0.0), ii * c - p.x - p.w),
                        jmax(jmax(p.z - jj * c, 0.0), jj * c - p.z - p.d),
                    );
                    let sk = skirt[at] as f64;
                    if d < sk - 1e-6 || (d <= sk + 1e-6 && pad > skirt_y[at] as f64) {
                        skirt[at] = d as f32;
                        skirt_y[at] = pad as f32;
                    }
                }
                j += 1.0;
            }
        }
        for k in 0..n {
            if skirt[k] == f32::INFINITY
                || (self.land.h[k] as f64 / 100.0 - skirt_y[k] as f64).abs() > SKIRT_MOST
            {
                continue;
            }
            self.built_y[k] = skirt_y[k];
            self.kind[k] = SKIRT;
        }
        let mut hi = vec![0.0_f32; n];
        let mut lo = vec![0.0_f32; n];
        for k in 0..n {
            let b = self.kind[k] != 0 && !wet(&self.land, k);
            hi[k] = if b { self.built_y[k] } else { f32::INFINITY };
            lo[k] = if b {
                self.built_y[k]
            } else {
                f32::NEG_INFINITY
            };
        }
        cones(
            &mut hi,
            &mut lo,
            cols,
            rows,
            self.bank * c,
            self.bank * c * std::f64::consts::SQRT_2,
        );
        for j in 0..rows {
            for i in 0..cols {
                let k = j * cols + i;
                if self.kind[k] != 2 {
                    continue;
                }
                for dj in -1_i64..=1 {
                    for di in -1_i64..=1 {
                        let (ni, nj) = (i as i64 + di, j as i64 + dj);
                        if ni < 0 || nj < 0 || ni >= cols as i64 || nj >= rows as i64 {
                            continue;
                        }
                        let m = nj as usize * cols + ni as usize;
                        if self.kind[m] != 0 {
                            continue;
                        }
                        hi[m] = jmin(hi[m] as f64, self.built_y[k] as f64 + RETAIN_MAX) as f32;
                        lo[m] = jmax(lo[m] as f64, self.built_y[k] as f64 - RETAIN_MAX) as f32;
                    }
                }
            }
        }
        let land = &self.land;
        for k in 0..n {
            let h = land.h[k] as f64 / 100.0;
            let kind = self.kind[k];
            let out = if land.wl[k] != NONE && land.wl[k] > land.h[k] {
                h
            } else if kind == 1 {
                self.built_y[k] as f64 - ROAD_SINK
            } else if kind != 0 {
                self.built_y[k] as f64
            } else if lo[k] > hi[k] {
                (lo[k] as f64 + hi[k] as f64) / 2.0
            } else {
                jmin(hi[k] as f64, jmax(lo[k] as f64, h))
            };
            self.conformed[k] = out as f32;
            self.held[k] = f32::NAN;
            if (kind == 0 || kind == BESIDE) && self.conformed[k] > ceiling[k] && !wet(land, k) {
                self.held[k] = self.conformed[k];
                self.conformed[k] = ceiling[k];
            }
        }
        self.deep = deep;
    }
}

/// Two chamfer passes each way: `hi` the least of every sample's plus `side` a step across or along (`diag` aslant), `lo` the greatest less as much.
fn cones(hi: &mut [f32], lo: &mut [f32], cols: usize, rows: usize, side: f64, diag: f64) {
    let mut relax = |k: usize, n: usize, cost: f64| {
        let up = hi[n] as f64 + cost;
        if up < hi[k] as f64 {
            hi[k] = up as f32;
        }
        let down = lo[n] as f64 - cost;
        if down > lo[k] as f64 {
            lo[k] = down as f32;
        }
    };
    for j in 0..rows {
        let row = j * cols;
        for i in 0..cols {
            let k = row + i;
            if i > 0 {
                relax(k, k - 1, side);
            }
            if j > 0 {
                relax(k, k - cols, side);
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
        let row = j * cols;
        for i in (0..cols).rev() {
            let k = row + i;
            if i < cols - 1 {
                relax(k, k + 1, side);
            }
            if j < rows - 1 {
                relax(k, k + cols, side);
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
