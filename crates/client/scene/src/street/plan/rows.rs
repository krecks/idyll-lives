//! The road sides (rows) of the street: their kerb mouths and bays, the taxi ranks and a row's kerb units.

use super::*;

impl<'a> TownStreet<'a> {
    /// The spans along `kerb` (road `r`'s side `side`) kept clear of what stands at the kerb.
    pub(super) fn kerb_mouths(&self, r: usize, side: i8, kerb: &Kerb) -> Vec<(f64, f64)> {
        let world = self.world;
        let mut mouths = Vec::new();
        for (p, road, s) in &self.meeting {
            if *road != r || *s != side {
                continue;
            }
            let corners = [
                [p.x, p.z],
                [p.x + p.w, p.z],
                [p.x, p.z + p.d],
                [p.x + p.w, p.z + p.d],
            ]
            .map(|[x, z]| kerb.along(x, z));
            let swing = if world.cars.is_some() && f64::min(p.w, p.d) >= DRIVEWAY_MIN_WIDTH {
                CAR_SWING
            } else {
                0.0
            };
            mouths.push((
                corners.iter().copied().fold(f64::INFINITY, f64::min) - swing,
                corners.iter().copied().fold(f64::NEG_INFINITY, f64::max) + swing,
            ));
        }
        for [x, z, _] in world.light_poles.iter().flatten() {
            let Some(near) = self.index.nearest(*x, *z, Some(8.0)) else {
                continue;
            };
            if near.road != r || near.side != side {
                continue;
            }
            let s = kerb.along(*x, *z);
            mouths.push((s - POLE_CLEAR, s + POLE_CLEAR));
        }
        for [x, z, half] in self.bays_on(r, side) {
            let s = kerb.along(x, z);
            mouths.push((s - half - BAY_CLEAR, s + half + BAY_CLEAR));
        }
        mouths
    }

    /// The taxi bays on road `r`'s side `side`.
    fn bays_on(&self, r: usize, side: i8) -> Vec<[f64; 3]> {
        if self.bays.borrow().is_none() {
            let mut by: HashMap<RowKey, Vec<[f64; 3]>> = HashMap::new();
            for b in self.world.taxi_bays.iter().flatten() {
                let Some(near) = self.index.nearest(b[0], b[1], Some(8.0)) else {
                    continue;
                };
                by.entry((near.road, near.side)).or_default().push(*b);
            }
            *self.bays.borrow_mut() = Some(by);
        }
        self.bays
            .borrow()
            .as_ref()
            .unwrap()
            .get(&(r, side))
            .cloned()
            .unwrap_or_default()
    }

    /// The taxi ranks at the rows' ends, where they stand: for checks.
    pub fn rank_spots(&self) -> Vec<[f64; 2]> {
        self.ranks.iter().map(|(_, a)| *a).collect()
    }

    /// The taxi rank of road `r`'s `side` and what stands round it along the kerb: for checks.
    pub fn rank_kerb(&mut self, r: usize, side: i8) -> Option<RankKerb> {
        self.kerb_of((r, side), NO_FOCUS).rank.clone()
    }

    /// Which road sides get a taxi rank at their row's end.
    pub(super) fn choose_ranks(&self) -> Vec<(RowKey, [f64; 2])> {
        let mut spots: Vec<(RowKey, String, usize, [f64; 2], f64)> = Vec::new();
        for (key, ids) in &self.rows {
            let at = if ids.is_empty() {
                None
            } else {
                self.rank_spot(key.0, key.1, ids)
            };
            if let Some(at) = at {
                spots.push((
                    *key,
                    format!("{}|{}", key.0, key.1),
                    key.0,
                    at,
                    hash(at[0], at[1], 81.0),
                ));
            }
        }
        spots.sort_by(|a, b| {
            a.4.partial_cmp(&b.4)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    if a.1 < b.1 {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Greater
                    }
                })
        });
        let mut taken: Vec<[f64; 2]> = self
            .world
            .objects
            .iter()
            .filter(|o| o.def == RANK_OBJECT)
            .map(|o| {
                let (x, z) = object_centre(o.x, o.z, o.w, o.d, o.offset);
                [x, z]
            })
            .collect();
        let mut roads = HashSet::new();
        let mut out = Vec::new();
        for (key, _, road, at, _) in spots {
            if roads.contains(&road)
                || taken
                    .iter()
                    .any(|[x, z]| client_base::pmath::hypot(x - at[0], z - at[1]) < RANK_APART)
            {
                continue;
            }
            roads.insert(road);
            taken.push(at);
            out.push((key, at));
        }
        out
    }

    /// Where the taxi rank at the end of road `r`'s row on `side` would stand, if there's room.
    fn rank_spot(&self, r: usize, side: i8, row_ids: &[usize]) -> Option<[f64; 2]> {
        let kerb = Kerb::new(self.road(r), r, side, &self.walk_stops, &self.cuts);
        let spans: Vec<(f64, f64)> = row_ids
            .iter()
            .map(|&i| {
                let l = &self.plots[self.fronting[i].as_ref().unwrap().l];
                let at = |u: f64| town_point(l.turned, u, l.edge);
                let (a, b) = (
                    kerb.along(at(l.plot.x).0, at(l.plot.x).1),
                    kerb.along(at(l.plot.x + l.plot.w).0, at(l.plot.x + l.plot.w).1),
                );
                (f64::min(a, b), f64::max(a, b))
            })
            .collect();
        let first = side > 0;
        let corner = if first {
            spans.iter().map(|s| s.0).fold(f64::INFINITY, f64::min)
        } else {
            spans.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max)
        };
        let cs = corner + if first { -1.0 } else { 1.0 } * RANK_OUT;
        if !(cs > 1.0 && cs < kerb.length - 1.0 && kerb.open(cs)) {
            return None;
        }
        if self
            .kerb_mouths(r, side, &kerb)
            .iter()
            .any(|(a, b)| cs > a - 1.6 && cs < b + 1.6)
        {
            return None;
        }
        let [cx, cz] = kerb.at(cs, -RANK_BACK);
        let shelter = Rect {
            x: cx - 1.6,
            z: cz - 1.6,
            w: 3.2,
            d: 3.2,
        };
        if self.index.on_road(cx, cz, 1.0, Some(r))
            || !self.free(&shelter, 0.2, NO_FOCUS, None, None)
        {
            return None;
        }
        for c in self.plot_grid.borrow_mut().near(&crect(&shelter), 0.0) {
            if overlaps(&shelter, &rect_of(&self.plots[c.l].info), 0.0) {
                return None;
            }
        }
        Some([cx, cz])
    }

    /// A road side's kerbside furniture with lot `focus` in view.
    pub(super) fn kerb_of(&mut self, row: RowKey, focus: f64) -> &KerbOut {
        let v = self.kerb_variant(row, focus);
        &self.kerb_units[&(row, key_of(v))].1
    }

    /// Plans what `kerb_of` gives (if it isn't kept) and says which unit it is: the focus's own, or the plain one.
    pub(super) fn kerb_variant(&mut self, row: RowKey, focus: f64) -> f64 {
        let ids = self
            .rows
            .iter()
            .find(|(k, _)| *k == row)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();
        let row_hash = hd(&ids
            .iter()
            .map(|&i| self.plots[self.fronting[i].as_ref().unwrap().l].base)
            .collect::<Vec<_>>());
        self.kerb_unit(row, &ids, NO_FOCUS, row_hash);
        if focus == NO_FOCUS {
            return NO_FOCUS;
        }
        let on_row = ids
            .iter()
            .any(|&i| self.plots[self.fronting[i].as_ref().unwrap().l].info.id == focus);
        let plain_touched = self.kerb_units[&(row, key_of(NO_FOCUS))]
            .1
            .touched
            .contains(&key_of(focus));
        if on_row || plain_touched {
            self.kerb_unit(row, &ids, focus, row_hash);
            return focus;
        }
        NO_FOCUS
    }

    fn kerb_unit(&mut self, row: RowKey, ids: &[usize], variant: f64, row_hash: i32) {
        let id = (row, key_of(variant));
        if let Some((h, out, _)) = self.kerb_units.get(&id) {
            if *h == self.blockers_hash(&out.cells, variant, row_hash) {
                return;
            }
        }
        let out = self.plan_kerb(row.0, row.1, ids, variant);
        let h = self.blockers_hash(&out.cells, variant, row_hash);
        let carry = self.row_carry(row, variant);
        self.kerb_units.insert(id, (h, out, carry));
    }
}
