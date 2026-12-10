//! What a solved surface answers: heights, probes, signatures, the graded land.

use super::*;

impl<'a> BuiltSurface<'a> {
    // ---- what it answers ----------------------------------------------------------------------

    /// Road `road`'s height (m) `s` m along it (its ends' past them).
    pub fn road_y(&self, road: usize, s: f64) -> f64 {
        match self.profiles.get(road) {
            Some(p) => profile_y(p, s),
            None => 0.0,
        }
    }

    /// Whether grid sample `k` lies directly under a ground road (not on a bridge or overpass).
    pub fn under_road(&self, k: usize) -> bool {
        if self.kind.get(k).copied() == Some(1) {
            return true;
        }
        let x = (k % self.cols) as f64 * LAND_CELL;
        let z = (k / self.cols) as f64 * LAND_CELL;
        self.road_at(x, z)
            .is_some_and(|(r, s)| !self.draped(r) && !self.on_deck(r, s))
    }

    /// Lot `plot`'s pad (m).
    pub fn pad_y(&self, plot: usize) -> f64 {
        self.pads.get(plot).copied().unwrap_or(0.0)
    }

    /// The height (m) of lot `plot`'s road where its way in meets it; a lot off any road: its pad.
    pub fn entry_y(&self, plot: usize) -> f64 {
        let e = self.entries[plot];
        if e.is_finite() { e } else { self.pad_y(plot) }
    }

    /// The surface (m) at (`x`, `z`): a lot's pad, a road's height on a road, else the graded land.
    pub fn at(&self, x: f64, z: f64) -> f64 {
        if let Some(pad) = self.pad_at(x, z) {
            return pad;
        }
        if let Some((road, s)) = self.road_at(x, z) {
            return self.road_y(road, s);
        }
        self.land_at(x, z)
    }

    /// The pad (m) of the lot at (`x`, `z`), the highest where two touch; None: on no lot.
    pub fn pad_at(&self, x: f64, z: f64) -> Option<f64> {
        let mut pad = f64::NEG_INFINITY;
        for &i in self.lots_at(x, z) {
            if on_pad(&self.plots[i], x, z) {
                pad = jmax(pad, self.pads[i]);
            }
        }
        if pad > f64::NEG_INFINITY {
            Some(pad)
        } else {
            None
        }
    }

    fn lots_at(&self, x: f64, z: f64) -> &[usize] {
        self.lot_grid
            .get(&cell_key((x / LOT_CELL).floor(), (z / LOT_CELL).floor()))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// The graded land (m) at (`x`, `z`), between the samples round it.
    pub fn land_at(&self, x: f64, z: f64) -> f64 {
        let (cols, rows) = (self.cols as f64, self.rows as f64);
        let c = &self.conformed;
        let fx = jmin(cols - 1.0, jmax(0.0, x / LAND_CELL));
        let fz = jmin(rows - 1.0, jmax(0.0, z / LAND_CELL));
        let i = jmin(fx.floor(), jmax(0.0, cols - 2.0));
        let j = jmin(fz.floor(), jmax(0.0, rows - 2.0));
        let (tx, tz) = (fx - i, fz - j);
        let (i1, j1) = (jmin(i + 1.0, cols - 1.0), jmin(j + 1.0, rows - 1.0));
        let at = |j: f64, i: f64| c[(j * cols + i) as usize] as f64;
        let top = at(j, i) * (1.0 - tx) + at(j, i1) * tx;
        let bottom = at(j1, i) * (1.0 - tx) + at(j1, i1) * tx;
        top * (1.0 - tz) + bottom * tz
    }

    /// The road (and how far along it) whose surface holds (`x`, `z`): of those that do, the one whose middle is nearest.
    pub fn road_at(&self, x: f64, z: f64) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in self.index.around(x, z, self.widest / 2.0) {
            if m.dist > self.roads[road].width / 2.0 || best.is_some_and(|b| b.2 <= m.dist) {
                continue;
            }
            if !self.raised[road].is_empty() && within(&self.raised[road], m.s) {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        best.map(|b| (b.0, b.1))
    }

    /// Whether road `road` is on a deck `s` m along it: over water or over the land.
    pub fn on_deck(&self, road: usize, s: f64) -> bool {
        self.decks
            .get(road)
            .is_some_and(|d| !d.is_empty() && within(d, s))
    }

    /// Whether road `road` is on an overpass `s` m along it.
    pub fn raised_at(&self, road: usize, s: f64) -> bool {
        self.raised
            .get(road)
            .is_some_and(|d| !d.is_empty() && within(d, s))
    }

    /// The ground (m) at (`x`, `z`) with every deck taken away: a lot's pad, a road's height where it lies on the land, else the graded land.
    pub fn ground_under(&self, x: f64, z: f64) -> f64 {
        if let Some(pad) = self.pad_at(x, z) {
            return pad;
        }
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in self.index.around(x, z, self.widest / 2.0) {
            if m.dist > self.roads[road].width / 2.0
                || best.is_some_and(|b| b.2 <= m.dist)
                || self.on_deck(road, m.s)
            {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        match best {
            Some((road, s, _)) => self.road_y(road, s),
            None => self.land_at(x, z),
        }
    }

    /// Every road passing over another on a deck, and how high each stands there.
    pub fn overpasses(&self) -> Vec<SurfaceCrossing> {
        self.overs
            .iter()
            .map(|o| {
                let p = point_at(&self.roads[o.road].points, o.s, &self.lens[o.road]).p;
                SurfaceCrossing {
                    over: o.road,
                    s: o.s,
                    under: o.under,
                    s_under: o.s_under,
                    x: p[0],
                    z: p[1],
                    y_over: self.road_y(o.road, o.s),
                    y_under: self.road_y(o.under, o.s_under),
                }
            })
            .collect()
    }

    /// The junctions (three or more ways for cars meeting), each at its one height.
    pub fn junction_heights(&self) -> Vec<SurfaceJunction> {
        self.nodes
            .iter()
            .filter(|n| n.hold)
            .map(|n| SurfaceJunction {
                x: n.x,
                z: n.z,
                y: n.y,
                arms: n
                    .atts
                    .iter()
                    .filter(|a| a.from >= 0)
                    .map(|a| SurfaceArm {
                        road: a.road,
                        from: self.profiles[a.road].s[a.from as usize] as f64,
                        to: self.profiles[a.road].s[a.to as usize] as f64,
                    })
                    .collect(),
            })
            .collect()
    }

    /// The heights road `road` was solved at (m), every `PROFILE_STEP` m along it from its start, its end last: (s, y).
    pub fn profile(&self, road: usize) -> (&[f32], &[f32]) {
        let p = &self.profiles[road];
        (&p.s, &p.y)
    }

    /// Whether `other` is this surface as solved (the same land, roads, pads and graded land): a clone
    /// solved apart from it is told by what it holds.
    pub fn solved_same(&self, other: &BuiltSurface) -> bool {
        fn bits<T: Copy + Into<f64>>(a: &[T], b: &[T]) -> bool {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| (*x).into().to_bits() == (*y).into().to_bits())
        }
        self.roads == other.roads
            && self.land.h == other.land.h
            && bits(&self.pads, &other.pads)
            && bits(&self.entries, &other.entries)
            && bits(&self.conformed, &other.conformed)
            && self.roads_sig() == other.roads_sig()
    }

    /// How many updates have moved a road or a pad.
    pub fn moves(&self) -> u32 {
        self.moved
    }

    /// How many times the roads or the pads in street chunk `chunk` have moved (`update`).
    pub fn version(&self, chunk: f64) -> u32 {
        self.versions.get(&(chunk as i64)).copied().unwrap_or(0)
    }

    /// A hash of every height street chunk `chunk` stands on, to the millimetre.
    pub fn chunk_sig(&self, chunk: f64) -> u32 {
        self.sigs
            .get_or_init(|| self.chunk_sigs())
            .get(&(chunk as i64))
            .copied()
            .unwrap_or(0)
    }

    /// A hash of every road's heights (to the millimetre).
    pub fn roads_sig(&self) -> u32 {
        let mut h = 0x811c_9dc5_u32 as i32;
        for p in &self.profiles {
            h = js::imul(h ^ p.y.len() as i32, 16777619);
            for &y in &p.y {
                h = js::imul(h ^ js::to_int32(js::round(y as f64 * 1000.0)), 16777619);
            }
        }
        h as u32
    }

    fn chunk_sigs(&self) -> HashMap<i64, u32> {
        let mut out: HashMap<i64, i32> = HashMap::new();
        let fnv = 0x811c_9dc5_u32 as i32;
        let add = |out: &mut HashMap<i64, i32>, c: f64, v: f64| {
            let e = out.entry(c as i64).or_insert(fnv);
            *e = js::imul(*e ^ js::to_int32(js::round(v * 1000.0)), 16777619);
        };
        let reach = self.widest / 2.0 + PROFILE_STEP;
        for p in &self.profiles {
            for i in 0..p.y.len() {
                let (x, z) = (p.x[i] as f64, p.z[i] as f64);
                for c in chunks_in(x - reach, z - reach, x + reach, z + reach) {
                    add(&mut out, c, p.y[i] as f64);
                }
            }
        }
        for (i, p) in self.plots.iter().enumerate() {
            for c in chunks_in(
                p.x - LAND_CELL,
                p.z - LAND_CELL,
                p.x + p.w + LAND_CELL,
                p.z + p.d + LAND_CELL,
            ) {
                add(&mut out, c, self.pads[i]);
            }
        }
        let (cols, rows) = (self.cols as i64, self.rows as i64);
        let per = (CHUNK / LAND_CELL) as i64;
        let mut cj = 0;
        while cj * per < rows {
            let mut ci = 0;
            while ci * per < cols {
                let c = chunk_at((ci as f64) * CHUNK, (cj as f64) * CHUNK);
                let mut h = out.get(&(c as i64)).copied().unwrap_or(fnv);
                for j in 0.max(cj * per - 1)..=(rows - 1).min((cj + 1) * per + 1) {
                    for i in 0.max(ci * per - 1)..=(cols - 1).min((ci + 1) * per + 1) {
                        let k = (j * cols + i) as usize;
                        h = js::imul(
                            h ^ js::to_int32(js::round(self.conformed[k] as f64 * 1000.0)),
                            16777619,
                        );
                    }
                }
                out.insert(c as i64, h);
                ci += 1;
            }
            cj += 1;
        }
        out.into_iter().map(|(c, h)| (c, h as u32)).collect()
    }

    /// The land with the built land graded into it (cm, as `Land.h`); water left as it is.
    pub fn graded(&self) -> Vec<i16> {
        let n = self.cols * self.rows;
        let mut out = vec![0_i16; n];
        for (k, o) in out.iter_mut().enumerate() {
            *o = if wet(&self.land, k) {
                self.land.h[k]
            } else {
                cm(if self.kind[k] != 0 {
                    self.built_y[k] as f64
                } else if self.held[k].is_nan() {
                    self.conformed[k] as f64
                } else {
                    self.held[k] as f64
                })
            };
        }
        out
    }
}
