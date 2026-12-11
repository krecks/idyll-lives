//! The street seen each frame: what is in view, joined, lit, counted and settled.

use super::*;

impl Street {
    /// Each frame: the models' groups past `FAR_MODELS` from the camera's target (`x`, `z`) draw their far versions,
    /// and in the nearer groups the copies past `FAR_EYE` from `eye` (as drawn; None in the town view: the target's
    /// rule alone); the far LOD's groups past `far_cull` are left out. Chosen again once the target moved `REFRAME` m
    /// or the eye `REFRAME_EYE` (or the town view came or went). True when that changed what is drawn.
    pub fn frame(&mut self, lot: &mut Lot, x: f64, z: f64, eye: Option<[f64; 3]>) -> bool {
        let mut changed = false;
        let small_hidden = self.small_hidden;
        let moved = match (self.eye, eye) {
            (Some(a), Some(b)) => {
                (0..3).map(|k| (a[k] - b[k]).powi(2)).sum::<f64>() >= REFRAME_EYE * REFRAME_EYE
            }
            (a, b) => a.is_some() != b.is_some(),
        };
        if moved {
            self.eye = eye;
            let before = lot.side_flips();
            for on in self.on.values().filter(|on| on.shown && !on.far_now) {
                Self::show_models(lot, on, self.eye, small_hidden);
            }
            if small_hidden {
                for on in self.on.values().filter(|on| on.shown) {
                    lot.side_hidden(&on.small, true);
                    lot.side_hidden(&on.small_twins, true);
                }
            }
            changed = lot.side_flips() != before;
        }
        if self
            .framed
            .is_some_and(|[fx, fz]| (fx - x).hypot(fz - z) < REFRAME)
        {
            return changed;
        }
        self.framed = Some([x, z]);
        let eye = self.eye;
        for (g, on) in &mut self.on {
            let (cx, cz) = chunk_coords(*g as f64);
            let far = distance_to_rect(
                x,
                z,
                cx * SUPERCHUNK,
                cz * SUPERCHUNK,
                SUPERCHUNK,
                SUPERCHUNK,
            ) > FAR_MODELS;
            if far == on.far_now {
                continue;
            }
            on.far_now = far;
            if on.models.iter().any(|(_, f)| !f.is_empty()) {
                let shown = on.shown;
                Self::show(lot, on, shown, small_hidden, eye);
                changed = true;
            }
        }
        let reach = self.options.far_cull + SUPERCHUNK * 0.71;
        for f in self.far.values_mut() {
            let shown = !self.town_view && (f.centre[0] - x).hypot(f.centre[1] - z) <= reach;
            if shown != f.shown {
                f.shown = shown;
                lot.side_hidden(&f.added.instances, !shown);
                changed = true;
            }
        }
        changed
    }

    /// Each frame, by the main view as last drawn (the town view's too): a group whose cut meshes' squares are all
    /// in view draws them whole, any other square by square; the other lots' gates whole once `JOIN_GATES` of their
    /// squares are. The same triangles in the same order either way: one draw where up to 16 squares were. Asked
    /// again only when the view has moved. True when that changed what is drawn.
    pub fn join(&mut self, lot: &mut Lot) -> bool {
        let planes = lot.main_view().planes;
        // (A lot not drawn yet has no view: every plane takes everything in.)
        if self.join_view == Some(planes) || planes[0] == [0.0, 0.0, 0.0, 1.0] {
            return false;
        }
        self.join_view = Some(planes);
        let mut changed = false;
        let gates = self.lot_share.as_mut().and_then(|l| l.gates.as_mut());
        let cuts = self
            .on
            .values_mut()
            .map(|on| (&mut on.cut, on.shown, 1.0))
            .chain(gates.map(|(_, _, cut)| (cut, true, JOIN_GATES)));
        for (cut, shown, share) in cuts {
            if cut.choose(Some(&planes), share) && shown {
                cut.set(lot);
                changed = true;
            }
        }
        changed
    }

    /// The town view is in: it draws the far lots' houses, so the far LOD's are
    /// hidden; chosen again at the next `frame`.
    pub fn set_town_view(&mut self, on: bool) {
        if on != self.town_view {
            self.town_view = on;
            self.framed = None;
        }
    }

    /// The street's plain finish's material slot (roughness and metal in the vertex alpha): the cars'.
    pub fn plain_slot(&self) -> u16 {
        self.slot_keys.get(PLAIN).copied().unwrap_or(0)
    }

    /// Whether chunk `id` is drawn in full (streamed in, or every chunk is): the town view leaves its houses out.
    pub fn chunk_drawn(&self, id: f64) -> bool {
        self.wanted
            .as_ref()
            .is_none_or(|w| w.contains(&(id as i64)))
    }

    /// The lots' houses the far LOD draws, each with its chunk and how it looks far off (`HousePlanner::far_look`,
    /// the town view's), on its pad; the focus lot's left out. Made again only when the
    /// layout, the focus, the land under the town or the named places' looks change.
    pub fn town_houses(&mut self) -> Rc<Vec<TownLotHouse>> {
        let Some(l) = &mut self.layout else {
            return Rc::default();
        };
        let key = format!(
            "{}|{}|{}|{}",
            l.key,
            self.focus,
            l.town.surface_moves(),
            l.town.dress_key()
        );
        if let Some((k, list)) = &self.town_houses
            && *k == key
        {
            return list.clone();
        }
        let planner = &l._owned.planner;
        let list: Vec<TownLotHouse> = l
            .town
            .town_houses(self.focus)
            .into_iter()
            .map(|(chunk, plot, pad, far, dress)| {
                let look = planner.far_look(&far);
                let tower_end = l.town.church_tower_end(plot.id, dress.as_ref());
                TownLotHouse {
                    id: plot.id,
                    chunk,
                    r#box: look.r#box,
                    storeys: plot.storeys.unwrap_or(1.0),
                    wall: look.wall,
                    roof: look.roof,
                    shape: match look.shape {
                        client_base::content_types_b::RoofShape::Gable => RoofKind::Gable,
                        client_base::content_types_b::RoofShape::Hip => RoofKind::Hip,
                        client_base::content_types_b::RoofShape::Flat => RoofKind::Flat,
                    },
                    parts: look.parts,
                    pad,
                    hours: dress.as_ref().and_then(|d| d.hours.clone()),
                    flats: dress.as_ref().is_some_and(|d| d.flats),
                    look: dress.map(|d| d.look),
                    tower_end,
                }
            })
            .collect();
        let list = Rc::new(list);
        self.town_houses = Some((key, list.clone()));
        list
    }

    /// Who is up in the neighbours' houses (`house_boxes()`' order): only theirs glow at night.
    pub fn set_up(&mut self, up: &[bool]) {
        let now: HashMap<_, _> = self
            .house_boxes()
            .iter()
            .map(house_key)
            .zip(up.iter().copied())
            .collect();
        if now != self.up {
            self.up = now;
            self.windows_due = true;
        }
    }

    /// How many neighbours' houses have panes that glow while someone is up.
    pub fn houses(&self) -> usize {
        self.groups.values().map(|g| g.homes.len()).sum()
    }

    /// The neighbours' houses' wall boxes (x0, z0, x1, z1 on the ground's grid lines), in `set_up`'s order.
    pub fn house_boxes(&self) -> Vec<[f64; 4]> {
        let mut ids: Vec<i64> = self.groups.keys().copied().collect();
        ids.sort_unstable();
        ids.iter()
            .flat_map(|g| self.groups[g].homes.iter().map(|&(_, b)| b))
            .collect()
    }

    /// The groups changed: their panes lit at the next light, not after the second's wait.
    pub(super) fn gather_up(&mut self) {
        self.windows_due = true;
        self.windows_drawn = f64::NEG_INFINITY;
    }

    /// The hour's light: `lamps` (the lighting's lamp level), `glow` (the windows' glow colour, linear), the
    /// `minute` of the day on `weekday` (0 Monday); `now`: the frame's clock (ms). Lamp glass, pools and the lit
    /// glass's glow by the level; the panes lit as the hour has them, a set at a time, at most once a second. True
    /// when the picture changed.
    #[allow(clippy::too_many_arguments)]
    pub fn set_light(
        &mut self,
        lot: &mut Lot,
        gpu: &Gpu,
        lamps: f64,
        glow: [f64; 3],
        minute: f64,
        weekday: f64,
        now: f64,
    ) -> bool {
        let mut changed = false;
        if (lamps - self.lamps).abs() >= 1e-3 {
            changed = true;
            self.lamps = lamps;
            let g = ((lamps - 0.3) / 0.45).clamp(0.0, 1.0);
            // Pale glass by day, a warm glow at night (`LAMP_GLASS` times as bright, to bloom).
            // (Half of it, in linear light, a face: the glass is opaque and shows its front faces; the glow
            // here is added with both faces drawn, and a lantern is closed, so every pixel of it has two.)
            let glass = [0.62 + g * 1.7, 0.62 + g * 0.95, 0.58 + g * 0.2];
            let glass = rgba8(glass.map(|c| c.min(1.0) * 0.5f64.powf(1.0 / 2.2)));
            let strength = glow_extra(0, (1.0 + (crate::units::LAMP_GLASS - 1.0) * g) as f32);
            let pool = rgba8([0.62 * g, 0.46 * g, 0.26 * g]);
            let (mut glows, mut pools): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
            for on in self.on.values().filter(|o| o.shown) {
                glows.extend(&on.glows);
                pools.extend(&on.pools);
            }
            if let Some(l) = &self.lot_share {
                glows.extend(&l.glows);
                pools.extend(&l.pools);
            }
            // (The glows' hidden bit stays: the porch lamps' is the cutaway's.)
            lot.side_tint(&glows, glass, strength);
            // (By day the pools add black: not drawn at all.)
            lot.side_tint(&pools, pool, 0);
            lot.side_hidden(&pools, g <= 0.0);
            let (bits, down) = self.cut;
            self.cut_lot(lot, bits, down);
            // The lit window glass: a warm sheen once the lamps are on.
            let w = ((lamps - 0.35) / 0.5).clamp(0.0, 1.0);
            let k = w * w * 1.6;
            if let Some(&slot) = self.slot_keys.get(LIT_GLASS) {
                lot.set_emissive(gpu, slot, glow.map(|c| (c * k) as f32));
            }
        }
        let night = lamps > 0.0;
        let key = if night {
            minute.floor() as i64 * 7 + weekday as i64
        } else {
            -2
        };
        if key != self.lights_key {
            self.lights_key = key;
            self.windows_due = true;
        }
        if !self.windows_due || now - self.windows_drawn < WINDOWS_EVERY_MS {
            return changed;
        }
        self.windows_drawn = now;
        self.windows_due = false;
        let (Some(&lit), Some(&dark)) = (
            self.slot_keys.get(LIT_GLASS),
            self.slot_keys.get(DARK_GLASS),
        ) else {
            return changed;
        };
        let mut ids: Vec<i64> = self.groups.keys().copied().collect();
        ids.sort_unstable();
        for g in ids {
            let plan = self.groups.get_mut(&g).expect("listed");
            let mut want = vec![false; plan.sets.len()];
            for (h, b) in &plan.homes {
                // (By day every pane is in the lit glass, which has no glow then.)
                want[*h] = !night || self.up.get(&house_key(b)).copied().unwrap_or(true);
            }
            for l in &plan.lights {
                let apart = l.sets.len() > PANE_SETS;
                let place = apart.then_some(LitPart::Place);
                let share = if night {
                    lit_at(&l.building, minute, weekday, place)
                } else {
                    1.0
                };
                let flats = if night && apart {
                    lit_at(&l.building, minute, weekday, Some(LitPart::Flats))
                } else {
                    share
                };
                for (k, &s) in l.sets.iter().enumerate() {
                    want[s] =
                        pane_set_lit(k % PANE_SETS, if k < PANE_SETS { share } else { flats });
                }
            }
            // (A group planned again stays on the GPU as it was planned before until the new one is swapped in: the
            // pane mesh shown is the old plan's. The new plan's sets written into it left its triangles hanging
            // between houses, dark glass by day and glowing by night, or ran past its end into the next mesh. They
            // go into the mesh made of this plan, shown or waiting for the swap; with none yet, the sets keep their
            // state and are uploaded with it.)
            let mesh = self
                .on
                .get(&g)
                .filter(|o| o.key == plan.key)
                .or_else(|| {
                    let new = self.swap.iter().find(|(s, o)| *s == g && o.key == plan.key);
                    new.map(|(_, o)| o)
                })
                .and_then(|o| o.panes);
            for (s, on) in plan.sets.iter_mut().zip(want) {
                if s.lit == on {
                    continue;
                }
                s.lit = on;
                let slot = if on { lit } else { dark };
                for v in &mut s.vertices {
                    v.slot = slot;
                }
                if let Some(mesh) = mesh {
                    lot.side_rewrite(gpu, mesh, s.first, &s.vertices);
                    self.stats.panes_written += 1;
                    changed = true;
                }
            }
        }
        changed
    }

    /// What is drawn now (the bench's `street`).
    pub fn stats(&self) -> Stats {
        let mut s = self.stats;
        s.chunks = self.drawn.len();
        s.groups = self.on.len();
        s.joined = self.on.values().filter(|on| on.cut.joined).count();
        s.far = self.far.values().filter(|f| f.shown).count();
        s.streamed = self.wanted.is_some();
        let groups: usize = self.groups.values().map(|g| g.bytes).sum();
        let kept: usize = self.planned.values().flatten().map(|p| p.bytes).sum();
        let models: usize = self
            .model_parts
            .values()
            .map(|(n, f)| {
                n.iter()
                    .chain(f.iter().flatten())
                    .map(part_bytes)
                    .sum::<usize>()
            })
            .sum();
        s.data_mb = (groups + kept + models) as f64 / 1_048_576.0;
        s
    }

    /// The planning counters (`Stats::planned`, `plan_ms`) start again.
    pub fn new_build(&mut self) {
        self.stats.planned = 0;
        self.stats.plan_ms = 0.0;
    }

    /// Whether every chunk to draw is planned and its group made (`plan` has nothing left).
    pub fn is_planned(&self) -> bool {
        self.todo.is_empty() && self.dirty.is_empty()
    }

    /// Whether nothing is left to plan, put up or swap in and the panes are lit as the hour has them: the street
    /// drawn is the one asked for (the bench's `settle`; a shot within a second of another hour had the last one's
    /// windows).
    pub fn settled(&self) -> bool {
        self.up() && !self.windows_due
    }

    /// Whether nothing is left to plan, put up or swap in (the windows' lights apart: they wait for their second).
    pub fn up(&self) -> bool {
        let up = |(g, p): (&i64, &GroupPlan)| self.on.get(g).is_some_and(|o| o.key == p.key);
        self.is_planned() && self.swap.is_empty() && self.groups.iter().all(up)
    }
}
