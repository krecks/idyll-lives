//! The street seen from far: a chunk's far buildings and the town's houses.

use super::*;

impl<'a> TownStreet<'a> {
    /// Chunk `id` far off: its houses as boxes with their roofs, the focus lot's left out, with what it was made from.
    pub fn far_chunk(&mut self, id: f64, focus: f64) -> Option<(String, &Geo)> {
        let list = self.plots_in(id);
        let moved = self.surface().map_or(0, |s| s.version(id));
        let here = if list.iter().any(|&i| self.plots[i].info.id == focus) {
            focus
        } else {
            NO_FOCUS
        };
        let k = key_of(id);
        let fresh = !matches!(self.far_memo.get(&k), Some((v, m, f, _)) if *v == self.version && *m == moved && *f == here);
        if fresh {
            let far = self.far_of(id, &list, here);
            self.far_memo.insert(k, (self.version, moved, here, far));
        }
        self.far_memo[&k]
            .3
            .as_ref()
            .map(|(key, geo)| (key.clone(), geo))
    }

    fn far_of(&mut self, id: f64, list: &[usize], focus: f64) -> Option<(String, Geo)> {
        let houses: Vec<usize> = list
            .iter()
            .copied()
            .filter(|&i| {
                let l = &self.plots[i];
                l.info.house.is_some()
                    && l.info.id != focus
                    && (l.base == Kind::House || l.base == Kind::Shop)
            })
            .collect();
        if houses.is_empty() {
            return None;
        }
        let plots: Vec<FarPlot> = houses
            .iter()
            .map(|&i| self.far_plot(&self.plots[i]))
            .collect();
        let mut key = format!("{id}|");
        for (n, &i) in houses.iter().enumerate() {
            let l = &self.plots[i];
            let dress = self
                .dresses
                .iter()
                .find(|(p, _)| *p == l.info.id)
                .map(|(_, d)| format!(":{}", hd(d)))
                .unwrap_or_default();
            key.push_str(&format!(
                "{}{}:{:?}{dress}",
                if n > 0 { ";" } else { "" },
                l.info.id,
                plots[n]
            ));
        }
        if let Some(s) = self.surface() {
            key.push_str(&format!("|v{}", s.version(id)));
        }
        let k = key_of(id);
        if let Some((ck, cg)) = self.far.get(&k) {
            if *ck == key {
                return Some((ck.clone(), cg.clone()));
            }
        }
        let mut geo = Geo::new();
        for (n, &i) in houses.iter().enumerate() {
            let l = &self.plots[i];
            if let Some((_, dress)) = self.dresses.iter().find(|(p, _)| *p == l.info.id) {
                far_building(&mut geo, &self.lot_building(l, dress));
                continue;
            }
            let dy = self.pad_of(l);
            if dy != 0.0 {
                let mut into = Geo::new();
                self.planner.far_house(&mut into, &plots[n]);
                geo.merge(&into, dy);
            } else {
                self.planner.far_house(&mut geo, &plots[n]);
            }
        }
        self.far.insert(k, (key.clone(), geo.clone()));
        Some((key, geo))
    }

    /// Every lot's house the far LOD draws, with its chunk, pad and far plot.
    pub fn town_houses(
        &mut self,
        focus: f64,
    ) -> Vec<(f64, PlotInfo, f64, FarPlot, Option<LotDress>)> {
        let by = self.plots_by_chunk().to_vec();
        let mut out = Vec::new();
        for (chunk, list) in by {
            for i in list {
                let l = &self.plots[i];
                if l.info.house.is_none()
                    || l.info.id == focus
                    || (l.base != Kind::House && l.base != Kind::Shop)
                {
                    continue;
                }
                let dress = self
                    .dresses
                    .iter()
                    .find(|(p, _)| *p == l.info.id)
                    .map(|(_, d)| d.clone());
                out.push((
                    chunk as f64,
                    l.info.clone(),
                    self.pad_of(l),
                    self.far_plot(l),
                    dress,
                ));
            }
        }
        out
    }

    /// The end (`-1.0` / `1.0`) a church's tower stands at on plot `plot_id`, matching its dressed near version.
    pub fn church_tower_end(&self, plot_id: f64, dress: Option<&LotDress>) -> Option<f64> {
        let dress =
            dress.filter(|d| d.look.use_ == client_base::protocol_town::BuildingUse::Church)?;
        let l = self.plots.iter().find(|l| l.info.id == plot_id)?;
        l.info.house?;
        self.lot_building(l, dress).tower_end
    }

    fn far_plot(&self, l: &PlotLayout) -> FarPlot {
        let garage = if l.base == Kind::House && !self.dresses.iter().any(|(p, _)| *p == l.info.id)
        {
            self.garages.get(&key_of(l.info.id)).copied().flatten()
        } else {
            None
        };
        FarPlot {
            x: l.info.x,
            z: l.info.z,
            house: l.info.house.unwrap(),
            roof: l.info.roof,
            storeys: l.info.storeys,
            cover: Some(self.cover_of(l)),
            boxes: Some(self.boxes_of(l)),
            garage,
        }
    }

    pub(super) fn boxes_of(&self, l: &PlotLayout) -> Vec<Vec<WallBox>> {
        self.planner.storey_boxes(
            &self.world.rooms,
            self.world.width,
            &layout_of(self.world),
            l.info.house.unwrap(),
            l.info.storeys.unwrap_or(1.0),
        )
    }

    pub(super) fn cover_of(&self, l: &PlotLayout) -> f64 {
        l.info.house.map_or(0.0, |h| {
            self.planner.exterior_cover(
                &self.world.walls,
                &layout_of(self.world),
                h,
                l.info.storeys.unwrap_or(1.0),
            )
        })
    }
}
