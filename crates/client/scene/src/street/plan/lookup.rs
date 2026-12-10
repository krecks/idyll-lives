//! Where the plots stand: which plot a point is in, what is free around it and which openings are near.

use super::*;

impl<'a> TownStreet<'a> {
    pub(super) fn plot_at_tile(&self, x: f64, z: f64) -> Option<usize> {
        for c in self.plot_grid.borrow_mut().near(
            &CRect {
                x: x + 0.5,
                z: z + 0.5,
                w: 0.0,
                d: 0.0,
            },
            0.0,
        ) {
            let r = &self.plots[c.l].info;
            if x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d {
                return Some(c.l);
            }
        }
        None
    }

    pub(super) fn gone(&self, b: &Blocker, focus: f64) -> bool {
        b.plot == focus
            && focus != NO_FOCUS
            && (b.kind == BlockerKind::LegacyGarage
                || (b.kind == BlockerKind::Thing && self.mode == Mode::Game))
    }

    pub(super) fn kind_of(&self, l: &PlotLayout, focus: f64) -> Kind {
        if l.info.id == focus {
            Kind::Home
        } else {
            l.base
        }
    }

    /// The plot under a ground point, or the nearest within `reach` m.
    pub fn plot_near(&self, x: f64, z: f64, reach: f64) -> Option<PlotInfo> {
        let mut best: Option<PlotInfo> = None;
        let mut best_d = reach;
        for c in self.plot_grid.borrow_mut().near(
            &CRect {
                x,
                z,
                w: 0.0,
                d: 0.0,
            },
            reach,
        ) {
            let r = &self.plots[c.l].info;
            let d = distance_to_rect(x, z, r.x, r.z, r.w, r.d);
            if d <= best_d {
                (best, best_d) = (Some(r.clone()), d);
            }
        }
        best
    }

    /// Whether a rectangle is clear of the street's blockers.
    pub(super) fn free(
        &self,
        r: &Rect,
        m: f64,
        focus: f64,
        mut touched: Option<&mut HashSet<i64>>,
        cells: Option<&mut Vec<Rect>>,
    ) -> bool {
        let game = self.mode == Mode::Game;
        if let Some(c) = cells {
            c.push(Rect {
                x: r.x - m,
                z: r.z - m,
                w: r.w + 2.0 * m,
                d: r.d + 2.0 * m,
            });
        }
        let mut clear = true;
        for b in self.blocked.borrow_mut().near(&crect(r), m) {
            if !overlaps(r, &b.r, m) {
                continue;
            }
            if let Some(t) = touched.as_deref_mut() {
                if b.plot >= 0.0 {
                    t.insert(key_of(b.plot));
                }
            }
            if self.gone(b, focus) {
                continue;
            }
            clear = false;
        }
        if game {
            for c in self.plot_grid.borrow_mut().near(&crect(r), 0.0) {
                let info = &self.plots[c.l].info;
                if !overlaps(r, &rect_of(info), 0.0) {
                    continue;
                }
                if let Some(t) = touched.as_deref_mut() {
                    t.insert(key_of(info.id));
                }
                if info.id == focus {
                    clear = false;
                }
            }
        }
        clear
    }

    /// A hash of the blockers in rectangles (those of the focus lot left out in the game).
    pub(super) fn blockers_hash(&self, rects: &[Rect], focus: f64, mut h: i32) -> i32 {
        for r in rects {
            for b in self.blocked.borrow_mut().near(&crect(r), 0.0) {
                if self.gone(b, focus) {
                    continue;
                }
                h = mix(h, b.hash as f64);
                h = mix(h, b.r.w * 31.0 + b.r.d);
            }
        }
        h
    }

    pub(super) fn plots_near(&self, r: &Rect, m: f64) -> Vec<usize> {
        self.plot_grid
            .borrow_mut()
            .near(&crect(r), m)
            .into_iter()
            .filter(|c| overlaps(r, &rect_of(&self.plots[c.l].info), m))
            .map(|c| c.l)
            .collect()
    }

    /// A plot's pad (m): the level its share of the street stands at (0 without a surface).
    pub(super) fn pad_of(&self, l: &PlotLayout) -> f64 {
        let Some(levels) = &self.levels else {
            return 0.0;
        };
        match self.plot_index.get(&key_of(l.info.id)) {
            None => levels.at(l.info.x + l.info.w / 2.0, l.info.z + l.info.d / 2.0),
            Some(&i) => levels.surface.pad_y(i),
        }
    }

    pub(super) fn plot_chunk(l: &PlotLayout) -> f64 {
        chunk_at(l.info.x + l.info.w / 2.0, l.info.z + l.info.d / 2.0)
    }

    pub(super) fn plots_by_chunk(&mut self) -> &[(i64, Vec<usize>)] {
        if self.by_chunk.is_none() {
            let mut out: Vec<(i64, Vec<usize>)> = Vec::new();
            for (i, l) in self.plots.iter().enumerate() {
                let id = key_of(Self::plot_chunk(l));
                match out.iter_mut().find(|(k, _)| *k == id) {
                    Some((_, list)) => list.push(i),
                    None => out.push((id, vec![i])),
                }
            }
            self.by_chunk = Some(out);
        }
        self.by_chunk.as_ref().unwrap()
    }

    pub(super) fn plots_in(&mut self, id: f64) -> Vec<usize> {
        self.plots_by_chunk()
            .iter()
            .find(|(k, _)| *k == key_of(id))
            .map(|(_, l)| l.clone())
            .unwrap_or_default()
    }

    /// Whether a wall (or a door or a window in one) stands on an edge.
    pub(super) fn walled(&self, axis: Axis, x: f64, z: f64) -> bool {
        if self.wall_edges.borrow().is_none() {
            let mut set = HashSet::new();
            for e in &self.world.walls {
                set.insert(edge(e.axis, e.x, e.z));
            }
            for o in &self.world.openings {
                set.insert(edge(o.edge.axis, o.edge.x, o.edge.z));
            }
            *self.wall_edges.borrow_mut() = Some(set);
        }
        self.wall_edges
            .borrow()
            .as_ref()
            .unwrap()
            .contains(&edge(axis, x, z))
    }

    pub(super) fn backed(&self, p: &PorchPieceInfo) -> bool {
        p.kind == client_base::protocol_world::PorchPieceKind::Canopy
            && canopy_back(p)
                .iter()
                .any(|(axis, x, z)| self.walled(*axis, *x, *z))
    }

    pub(super) fn openings_near(&self, x0: f64, z0: f64, x1: f64, z1: f64, m: f64) -> Vec<usize> {
        self.opening_grid
            .borrow_mut()
            .near(
                &CRect {
                    x: x0,
                    z: z0,
                    w: x1 - x0,
                    d: z1 - z0,
                },
                m,
            )
            .into_iter()
            .map(|c| c.i)
            .collect()
    }
}
