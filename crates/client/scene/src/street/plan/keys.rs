//! What each planned part depends on, as the strings its cache is keyed by.

use super::*;

impl<'a> TownStreet<'a> {
    /// What every kerb and the street's own are planned from beyond their own row.
    pub(super) fn kerbs_key_of(&mut self) -> String {
        if self.kerbs_key.is_none() {
            let w = self.world;
            let text = format!(
                "{:?}",
                (
                    &self.base.walk,
                    &self.base.country,
                    &self.base.trail,
                    &self.junctions,
                    &w.light_poles,
                    &w.taxi_bays,
                    &w.pull_over_streets,
                    w.cars.is_some(),
                    self.w,
                    self.d,
                    self.options.ground,
                    (self.options.has)(prop::FOUNTAIN)
                )
            );
            self.kerbs_key = Some(format!("{:x}", hash_string(&text, FNV_OFFSET)));
        }
        self.kerbs_key.clone().unwrap()
    }

    /// What the static parts are planned from (`plan_statics`): the kerbs' key but for what only the kerbs read (the
    /// light poles, taxi bays and pull-overs, which another town's lots move), and the levels.
    pub(super) fn static_key_of(&mut self) -> String {
        if self.static_key.is_none() {
            let text = format!(
                "{:?}",
                (
                    &self.base.roads,
                    &self.base.walk,
                    &self.base.country,
                    &self.base.trail,
                    &self.junctions,
                    self.w,
                    self.d,
                    self.options.ground,
                    (self.options.has)(prop::FOUNTAIN)
                )
            );
            let k = format!("{:x}|{}", hash_string(&text, FNV_OFFSET), self.levels_key());
            self.static_key = Some(k);
        }
        self.static_key.clone().unwrap()
    }

    /// The heights the street's own stands at.
    fn levels_key(&self) -> String {
        let Some(levels) = &self.levels else {
            return "-".into();
        };
        let mut beds: Vec<f64> = Vec::new();
        for road in &self.base.surfaced {
            for [s0, s1] in bridge_spans(road) {
                let ls = lengths(&road.points);
                let mut u = s0;
                while u <= s1 {
                    let p = point_at(&road.points, u, &ls).p;
                    beds.push(js::round(levels.surface.land_at(p[0], p[1]) * 1000.0));
                    u += 2.0;
                }
            }
            for [s0, s1] in raised_spans(road) {
                let ls = lengths(&road.points);
                let mut u = s0;
                while u <= s1 {
                    let p = point_at(&road.points, u, &ls).p;
                    beds.push(js::round(levels.ground_under(p[0], p[1]) * 1000.0));
                    u += 2.0;
                }
            }
        }
        let jh: Vec<_> = levels
            .surface
            .junction_heights()
            .iter()
            .map(|j| (j.x, j.z, j.y))
            .collect();
        format!(
            "{}|{}|{}",
            levels.surface.roads_sig(),
            hd(&jh),
            hash_numbers(&beds, FNV_OFFSET)
        )
    }

    /// What road side `row`'s kerbside furniture is planned from of its own (with lot `focus` in view).
    pub(super) fn row_carry(&self, row: RowKey, focus: f64) -> String {
        let list: Vec<_> = self
            .rows
            .iter()
            .find(|(k, _)| *k == row)
            .map(|(_, l)| l.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|i| {
                let l = &self.plots[self.fronting[i].as_ref().unwrap().l];
                (
                    l.plot.x,
                    l.plot.z,
                    l.plot.w,
                    l.plot.d,
                    l.turned,
                    l.edge,
                    l.door,
                    l.drive,
                    self.kind_of(l, focus),
                )
            })
            .collect();
        if self.mouths.borrow().is_none() {
            let mut m: HashMap<RowKey, String> = HashMap::new();
            for (p, road, side) in &self.meeting {
                m.entry((*road, *side))
                    .or_default()
                    .push_str(&format!("{},{},{},{};", p.x, p.z, p.w, p.d));
            }
            *self.mouths.borrow_mut() = Some(m);
        }
        let mouths = self
            .mouths
            .borrow()
            .as_ref()
            .unwrap()
            .get(&row)
            .cloned()
            .unwrap_or_default();
        let rank = self
            .ranks
            .iter()
            .find(|(k, _)| *k == row)
            .map(|(_, a)| format!("{},{}", a[0], a[1]))
            .unwrap_or_else(|| "-".into());
        format!(
            "{}|{}|{}",
            hd(&list),
            hash_string(&mouths, FNV_OFFSET),
            rank
        )
    }

    /// What a plot's share is planned from with lot `focus` in view.
    pub(super) fn plot_key(&self, li: usize, focus: f64) -> PlotKey {
        let l = &self.plots[li];
        let deps = self.plots_near(&rect_of(&l.info), 2.0);
        let variant = if deps.iter().any(|&d| self.plots[d].info.id == focus) {
            focus
        } else {
            NO_FOCUS
        };
        let id = (key_of(l.info.id), key_of(variant));
        let at = self
            .by_id
            .get(&key_of(variant))
            .map(|&i| &self.plots[i].info);
        let key = format!(
            "{}|{}",
            place_of(&l.info),
            at.map_or("-".to_string(), place_of)
        );
        let (left, right) = self.sides[li];
        let mut h = hd(&(
            &l.info.house,
            &l.info.roof,
            &l.info.storeys,
            l.info.public,
            left.map(|i| self.plots[i].info.house),
            right.map(|i| self.plots[i].info.house),
        ));
        if let Some((_, dress)) = self.dresses.iter().find(|(p, _)| *p == l.info.id) {
            h = mix(h, hd(dress) as f64);
        }
        h = mix(
            h,
            hd(&(
                l.turned,
                l.front,
                l.edge,
                l.door,
                l.path,
                l.drive,
                l.base,
                l.plot.x,
                l.plot.z,
                l.plot.w,
                l.plot.d,
                l.info.entry,
            )) as f64,
        );
        h = mix(
            mix(h, js::round(self.pad_of(l) * 1000.0)),
            (if self.world.cars.is_some() { 1.0 } else { 2.0 })
                + if self.world.garages.is_some() {
                    4.0
                } else {
                    8.0
                },
        );
        h = self.blockers_hash(
            &[Rect {
                x: l.info.x - 1.0,
                z: l.info.z - 1.0,
                w: l.info.w + 2.0,
                d: l.info.d + 2.0,
            }],
            variant,
            h,
        );
        if self.world.garages.is_none() && l.base == Kind::House {
            let g = self.legacy_garage(li, variant);
            h = mix(
                h,
                g.map_or(7.0, |g| {
                    hash_numbers(&[g.x0, g.z0, g.x1, g.z1], FNV_OFFSET) as f64
                }),
            );
        }
        if let Some([x0, z0, x1, z1]) = l.info.house {
            for i in self.openings_near(x0, z0, x1, z1, 1.0) {
                let o = &self.world.openings[i];
                h = mix(
                    mix(
                        mix(h, o.edge.x),
                        o.edge.z * 7.0 + if o.edge.axis == Axis::H { 1.0 } else { 2.0 },
                    ),
                    if o.kind == client_base::protocol_build::DoorOrWindow::Door {
                        4.0
                    } else {
                        6.0
                    },
                );
            }
            h = mix(h, self.cover_of(l));
            h = mix(h, hd(&self.boxes_of(l)) as f64);
        }
        for p in self.world.porches.iter().flatten() {
            if p.plot == l.info.id {
                h = mix(
                    mix(
                        mix(h, p.x),
                        p.z * 7.0 + if p.axis == Axis::H { 1.0 } else { 2.0 },
                    ),
                    p.out + 3.0,
                );
            }
        }
        for p in self.world.porch_pieces.iter().flatten() {
            if p.plot == l.info.id {
                h = mix(
                    mix(
                        mix(mix(mix(h, p.x), p.z), p.w * 64.0 + p.d * 8.0 + p.rot),
                        hd(&p.kind) as f64,
                    ),
                    if self.backed(p) { 1.0 } else { 0.0 },
                );
            }
        }
        let w = self.w;
        for o in self
            .objects_by_plot
            .get(&key_of(l.info.id))
            .into_iter()
            .flatten()
        {
            h = mix(
                h,
                if self
                    .world
                    .rooms
                    .get((o.z * w + o.x) as usize)
                    .copied()
                    .unwrap_or(0)
                    != 0
                {
                    1.0
                } else {
                    0.0
                },
            );
        }
        PlotKey {
            l: li,
            variant,
            id,
            hash: h,
            key,
        }
    }

    /// The world's fences in chunk `id` with lot `focus` in view.
    pub(super) fn fence_key(&self, id: f64, focus: f64) -> Option<FenceKey> {
        let all = self
            .fences_by_chunk
            .iter()
            .find(|(k, _)| *k == key_of(id))
            .map(|(_, l)| l)?;
        let f_ = if self.mode == Mode::Game {
            self.by_id.get(&key_of(focus)).map(|&i| &self.plots[i].info)
        } else {
            None
        };
        let on_lot = |f: &FenceEdge| {
            f_.is_some_and(|p| {
                f.x >= p.x
                    && f.z >= p.z
                    && f.x + if f.axis == Axis::H { 1.0 } else { 0.0 } <= p.x + p.w
                    && f.z + if f.axis == Axis::V { 1.0 } else { 0.0 } <= p.z + p.d
            })
        };
        let list: Vec<FenceEdge> = all
            .iter()
            .filter(|f| !on_lot(f) && (self.mode == Mode::Town || f.kind != FenceKind::Gate))
            .cloned()
            .collect();
        if list.is_empty() {
            return None;
        }
        let (cx, cz) = chunk_coords(id);
        let mut round: Vec<FenceEdge> = Vec::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let c = key_of(chunk_id(cx + dx as f64, cz + dz as f64));
                if let Some((_, l)) = self.fences_by_chunk.iter().find(|(k, _)| *k == c) {
                    round.extend(l.iter().cloned());
                }
            }
        }
        let edge_h = |h: i32, f: &FenceEdge| {
            mix(
                mix(
                    mix(h, f.x * 2.0 + if f.axis == Axis::H { 1.0 } else { 0.0 }),
                    f.z,
                ),
                f.style.unwrap_or(0.0) * 2.0 + if f.kind == FenceKind::Gate { 1.0 } else { 0.0 },
            )
        };
        let mut h = list.iter().fold(0, edge_h);
        h = round.iter().fold(mix(h, round.len() as f64), edge_h);
        Some(FenceKey {
            id,
            list,
            round,
            hash: h,
        })
    }
}
