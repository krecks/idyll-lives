//! A 64 m chunk planned: what it gathers, its ground and fences, its statics and cars.

use super::*;

impl<'a> TownStreet<'a> {
    fn ground_rects(&mut self) -> &[(String, Vec<PathRect>, &'static str, f64)] {
        if self.ground_rects.is_none() {
            let mut v: Vec<(String, Vec<PathRect>, &'static str, f64)> =
                path_layers(&self.paths, "");
            v.extend(field_layers(&self.fields, ""));
            self.ground_rects = Some(v);
        }
        self.ground_rects.as_ref().unwrap()
    }

    /// Plans the street's own and every road side's kerbside furniture now (else they are planned when first asked for).
    pub fn prepare(&mut self) {
        self.static_parts();
        let rows: Vec<RowKey> = self.rows.iter().map(|(k, _)| *k).collect();
        for r in rows {
            self.kerb_of(r, NO_FOCUS);
        }
    }

    /// Every chunk with something of the street in it.
    pub fn chunk_ids(&mut self) -> Vec<f64> {
        let mut ids: HashSet<i64> = HashSet::new();
        for l in &self.plots {
            ids.insert(key_of(Self::plot_chunk(l)));
        }
        for (id, _) in self.static_parts() {
            ids.insert(*id);
        }
        for (id, _) in self.car_parts() {
            ids.insert(*id);
        }
        let rows: Vec<RowKey> = self.rows.iter().map(|(k, _)| *k).collect();
        for r in rows {
            for (id, ..) in &self.kerb_of(r, NO_FOCUS).chunks {
                ids.insert(*id);
            }
        }
        for f in &self.fields {
            ids.insert(key_of(chunk_at(f.x + f.w / 2.0, f.z + f.d / 2.0)));
        }
        for (id, _) in &self.fences_by_chunk {
            ids.insert(*id);
        }
        if self.options.ground {
            let rects: Vec<PathRect> = self
                .ground_rects()
                .iter()
                .flat_map(|(_, r, ..)| r.clone())
                .collect();
            for r in rects {
                ids.insert(key_of(chunk_at(r.x + r.w / 2.0, r.z + r.d / 2.0)));
            }
        }
        for id in self.ground_tiles.chunks(self.world) {
            ids.insert(key_of(id));
        }
        let mut out: Vec<i64> = ids.into_iter().collect();
        out.sort_unstable();
        out.into_iter().map(|i| i as f64).collect()
    }

    /// The chunk the focus lot's own share is in.
    pub fn focus_chunk(&self, focus: f64) -> Option<f64> {
        self.by_id
            .get(&key_of(focus))
            .map(|&i| Self::plot_chunk(&self.plots[i]))
    }

    fn fence_out(&mut self, k: &FenceKey) -> &Parts {
        let id = key_of(k.id);
        if !matches!(self.fence_units.get(&id), Some((h, _)) if *h == k.hash) {
            let mut parts = Parts::new();
            let post_here = |x: f64, z: f64| self.post_owner.get(&corner(x, z)) == Some(&id);
            let wall_at = |x: f64, z: f64| has_corner(&self.wall_corner_set, x, z);
            let ground_fn = self
                .levels
                .as_ref()
                .map(|lv| move |x: f64, z: f64| lv.at(x, z));
            let ground = ground_fn.as_ref().map(|g| g as &dyn Fn(f64, f64) -> f64);
            let Parts { props, plants, .. } = &mut parts;
            write_fences(
                props,
                &k.list,
                self.options.fence_styles,
                FenceOut {
                    gates: None,
                    hedges: Some(&mut plants[HEDGE]),
                    hedge_boxes: false,
                    posts_from: Some(&k.round),
                    post_here: Some(&post_here),
                    wall_at: Some(&wall_at),
                    ground,
                },
            );
            self.fence_units.insert(id, (k.hash, parts));
        }
        &self.fence_units[&id].1
    }

    /// The street's own by chunk, planned once.
    fn static_parts(&mut self) -> &Vec<(i64, StaticPart)> {
        if self.statics.is_none() {
            let s = self.plan_statics();
            self.statics = Some(s);
        }
        self.statics.as_ref().unwrap()
    }

    /// The world's own cars, parked, in the menus' town, by chunk.
    fn car_parts(&mut self) -> &Vec<(i64, Parts)> {
        if self.cars.is_none() {
            let mut out: Vec<(i64, Parts)> = Vec::new();
            if let (Some(cars), Mode::Town) = (&self.world.cars, self.mode) {
                for c in cars {
                    let id = key_of(chunk_at(c.x, c.z));
                    let i = match out.iter().position(|(k, _)| *k == id) {
                        Some(i) => i,
                        None => {
                            out.push((id, Parts::new()));
                            out.len() - 1
                        }
                    };
                    let y = self.levels.as_ref().map_or(0.0, |l| l.at(c.x, c.z));
                    parked(
                        &mut out[i].1,
                        c.x,
                        c.z,
                        c.yaw,
                        &CARS[c.body as usize % CARS.len()],
                        CAR_PAINT[c.paint as usize % CAR_PAINT.len()],
                        y,
                        car_age(c.age),
                    );
                }
            }
            self.cars = Some(out);
        }
        self.cars.as_ref().unwrap()
    }

    /// A hash of the street's own in chunk `id`, or None if it has none.
    fn static_sig(&mut self, id: f64) -> Option<u32> {
        let k = key_of(id);
        let sig = match self.static_sigs.get(&k) {
            Some(s) => *s,
            None => {
                let sig = self
                    .static_parts()
                    .iter()
                    .find(|(c, _)| *c == k)
                    .map(|(_, st)| {
                        let mut sig = hash_numbers(st.parts.walk.pos(), st.parts.signature());
                        for geo in [&st.road, &st.trail, &st.marks, &st.median] {
                            sig = hash_numbers(geo.pos(), sig);
                        }
                        sig
                    });
                self.static_sigs.insert(k, sig);
                sig
            }
        };
        let cars = self
            .car_parts()
            .iter()
            .find(|(c, _)| *c == k)
            .map(|(_, p)| p.signature());
        match cars {
            Some(c) => Some(c ^ sig.unwrap_or(0x5bd1e995)),
            None => sig,
        }
    }

    /// The named places' lots' looks as a key.
    pub fn dress_key(&self) -> &str {
        &self.dresses_key
    }

    /// How many times the land under the town has moved its roads or pads.
    pub fn surface_moves(&self) -> u32 {
        self.surface().map_or(0, |s| s.moves())
    }

    /// What chunk `id` is planned from with lot `focus` in view, without planning it.
    pub fn chunk_key(&mut self, id: f64, focus: f64) -> String {
        let memo = (key_of(id), key_of(focus));
        let moved = self.surface().map_or(0, |s| s.version(id));
        if let Some((v, m, k)) = self.keys.get(&memo) {
            if *v == self.version && *m == moved {
                return k.clone();
            }
        }
        let g = self.gather(id, focus);
        let key = g.key.clone();
        self.keys.insert(memo, (self.version, moved, key.clone()));
        self.gathered = Some((memo, self.version, g));
        key
    }

    fn gather(&mut self, id: f64, focus: f64) -> Gathered {
        let mut keys: Vec<String> = Vec::new();
        let mut plots = Vec::new();
        for li in self.plots_in(id) {
            let k = self.plot_key(li, focus);
            keys.push(format!("p{}:{}", k.key, k.hash));
            plots.push(k);
        }
        let mut kerbs = Vec::new();
        let rows: Vec<RowKey> = self.rows.iter().map(|(k, _)| *k).collect();
        for r in rows {
            let variant = self.kerb_variant(r, focus);
            let out = &self.kerb_units[&(r, key_of(variant))].1;
            let Some((_, _, sig)) = out.chunks.iter().find(|(c, ..)| *c == key_of(id)) else {
                continue;
            };
            keys.push(format!("k{sig}"));
            kerbs.push((r, variant));
        }
        let fence = self.fence_key(id, focus);
        if let Some(f) = &fence {
            keys.push(format!("e{id}:{}", f.hash));
        }
        if let Some(own) = self.static_sig(id) {
            keys.push(format!("s{own}"));
        }
        let paved = self.ground_tiles.key(
            self.world,
            id,
            if focus >= 0.0 {
                Some(focus as usize)
            } else {
                None
            },
            self.options.ground,
        );
        if !paved.is_empty() {
            keys.push(format!("g{paved}"));
        }
        let mut layers = Vec::new();
        if self.options.ground {
            let f_ = if self.mode == Mode::Game {
                self.by_id
                    .get(&key_of(focus))
                    .map(|&i| self.plots[i].info.clone())
            } else {
                None
            };
            let on_lot = |r: &PathRect| {
                f_.as_ref().is_some_and(|f| {
                    r.x >= f.x && r.z >= f.z && r.x + r.w <= f.x + f.w && r.z + r.d <= f.z + f.d
                })
            };
            let mine =
                |r: &PathRect| chunk_at(r.x + r.w / 2.0, r.z + r.d / 2.0) == id && !on_lot(r);
            for (name, all, material, y) in self.ground_rects().to_vec() {
                let list: Vec<PathRect> = all.into_iter().filter(|r| mine(r)).collect();
                if list.is_empty() {
                    continue;
                }
                let nums: Vec<f64> = list.iter().flat_map(|r| [r.x, r.z, r.w, r.d]).collect();
                keys.push(format!(
                    "{name}:{}:{}",
                    list.len(),
                    hash_numbers(&nums, FNV_OFFSET)
                ));
                layers.push((name, list, material, y));
            }
        }
        let moved = self
            .surface()
            .map_or(String::new(), |s| format!("|h{}", s.chunk_sig(id)));
        Gathered {
            key: format!("{id}|{}{moved}|{}", self.options.lived, keys.join(";")),
            plots,
            kerbs,
            fence,
            layers,
        }
    }

    /// The ground layers of chunk `id` (the game's): the road, trails, markings, medians, then garden paths and fields.
    fn ground_of(
        &mut self,
        id: f64,
        layers: &[(String, Vec<PathRect>, &'static str, f64)],
    ) -> Vec<super::super::GroundLayer> {
        let mut out = Vec::new();
        if !self.options.ground {
            return out;
        }
        let k = key_of(id);
        let st = self
            .static_parts()
            .iter()
            .find(|(c, _)| *c == k)
            .map(|(_, s)| {
                (
                    s.road.clone(),
                    s.trail.clone(),
                    s.marks.clone(),
                    s.median.clone(),
                )
            });
        let layer = |name: &str, material: &str, geo: Geo, paint: bool, toned: bool| {
            super::super::GroundLayer {
                name: name.into(),
                material: material.into(),
                geo,
                paint,
                toned,
            }
        };
        if let Some((road, trail, marks, median)) = st {
            if !road.empty() {
                out.push(layer("streets", "material.road", road, false, true));
            }
            if !trail.empty() {
                out.push(layer("trails", "material.path", trail, false, true));
            }
            if !marks.empty() {
                out.push(layer("roadMarks", "paint", marks, true, false));
            }
            if !median.empty() {
                out.push(layer("medians", MEDIAN_MATERIAL, median, false, true));
            }
        }
        out.extend(self.rect_layers(layers, false));
        out
    }

    /// Ground layers of garden paths and fields (`ground_rects`' lists), laid on the ground as drawn (`flat`: at their
    /// heights alone).
    fn rect_layers(
        &self,
        layers: &[(String, Vec<PathRect>, &'static str, f64)],
        flat: bool,
    ) -> Vec<super::super::GroundLayer> {
        let mut out = Vec::new();
        let terrain = self.terrain_now().filter(|_| !flat);
        let surface = self.surface().filter(|_| !flat);
        let laid_on = match (surface, &terrain) {
            (Some(s), Some(t)) => Some(PathGroundOf {
                surface: s,
                terrain: t,
            }),
            _ => None,
        };
        for (name, list, material, y) in layers {
            let mut geo = Geo::new();
            let toned = is_paths(name, "");
            if toned {
                paved_rects(
                    &mut geo,
                    list,
                    &self.paths,
                    *y,
                    laid_on.as_ref().map(|g| g as &dyn PathGround),
                );
            } else {
                for r in list {
                    geo.poly(
                        &[
                            [r.x, *y, r.z],
                            [r.x + r.w, *y, r.z],
                            [r.x + r.w, *y, r.z + r.d],
                            [r.x, *y, r.z + r.d],
                        ],
                        [0.0, 1.0, 0.0],
                        Some(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
                        None,
                        None,
                    );
                }
                if let Some(lv) = self.levels.as_ref().filter(|_| !flat) {
                    geo.drape(&|x, z| lv.at(x, z));
                }
            }
            out.push(super::super::GroundLayer {
                name: name.clone(),
                material: (*material).into(),
                geo,
                paint: false,
                toned,
            });
        }
        out
    }

    /// The viewed lot's own ground in its chunk (the game's): its garden paths and fields and the town's paving on it (a
    /// place's court, a yard), which the street leaves to the lot.
    fn lot_ground(&mut self, id: f64, focus: f64, flat: bool) -> Vec<super::super::GroundLayer> {
        if !self.options.ground
            || self.mode != Mode::Game
            || self
                .focus_chunk(focus)
                .is_none_or(|c| key_of(c) != key_of(id))
        {
            return Vec::new();
        }
        let Some(f) = self
            .by_id
            .get(&key_of(focus))
            .map(|&i| self.plots[i].info.clone())
        else {
            return Vec::new();
        };
        let on_lot = |r: &PathRect| {
            r.x >= f.x && r.z >= f.z && r.x + r.w <= f.x + f.w && r.z + r.d <= f.z + f.d
        };
        let layers: Vec<_> = self
            .ground_rects()
            .iter()
            .map(|(n, all, m, y)| {
                (
                    n.clone(),
                    all.iter()
                        .filter(|r| on_lot(r))
                        .cloned()
                        .collect::<Vec<_>>(),
                    *m,
                    *y,
                )
            })
            .filter(|(_, l, ..)| !l.is_empty())
            .collect();
        let mut out = self.rect_layers(&layers, flat);
        let lot = self.world.plots.get(focus as usize).map(|l| PavingRect {
            x: l.x,
            z: l.z,
            w: l.w,
            d: l.d,
        });
        if lot.is_some() {
            let terrain = self.terrain_now().filter(|_| !flat);
            out.extend(paving_layers(
                self.world,
                self.ground_tiles.paving,
                lot,
                &LayerOptions {
                    terrain: terrain.as_deref(),
                    tiles_only: true,
                    ..LayerOptions::default()
                },
            ));
        }
        out
    }

    /// The ground as the ground tiles draw it, for the surface as it is now (`Terrain`, made once a move).
    fn terrain_now(&self) -> Option<std::cell::Ref<'_, Terrain>> {
        let s = self.surface()?;
        let stale = !matches!(&*self.terrain.borrow(), Some((m, _)) if *m == s.moves());
        if stale {
            *self.terrain.borrow_mut() = Some((s.moves(), Terrain::of(s, self.world.plots.len())));
        }
        Some(std::cell::Ref::map(self.terrain.borrow(), |t| {
            &t.as_ref().unwrap().1
        }))
    }

    /// Plans chunk `id` with lot `focus` in view (`NO_FOCUS`: none; in the menus' town the player's lot is the focus).
    pub fn chunk(&mut self, id: f64, focus: f64) -> ChunkPlan {
        let memo = (key_of(id), key_of(focus));
        let g = match self.gathered.take() {
            Some((m, v, g)) if m == memo && v == self.version => g,
            _ => self.gather(id, focus),
        };
        let ground = self.ground_of(id, &g.layers);
        let lot_ground = self.lot_ground(id, focus, false);
        let mut menus_ground = if self.options.ground {
            self.rect_layers(&g.layers, true)
        } else {
            Vec::new()
        };
        menus_ground.extend((ground.iter()).filter(|l| l.name == "trails").map(|l| {
            super::super::GroundLayer {
                name: l.name.clone(),
                material: "material.road".into(),
                geo: l.geo.clone(),
                paint: false,
                toned: true,
            }
        }));
        let menus_lot_ground = self.lot_ground(id, focus, true);
        let mut plan = ChunkPlan {
            id,
            key: g.key.clone(),
            silhouettes: SilhouettePlan {
                parts: Vec::new(),
                homes: Vec::new(),
                lamps: Vec::new(),
            },
            specs: Vec::new(),
            walk: Geo::new(),
            props: Geo::new(),
            glow: Geo::new(),
            pools: Geo::new(),
            shadows: Geo::new(),
            lot: None,
            batches: FOLIAGE
                .iter()
                .map(|k| (k.to_string(), Vec::new()))
                .collect(),
            ground,
            lot_ground,
            menus_ground: Vec::new(),
            menus_lot_ground,
            buildings: Vec::new(),
        };
        let k = key_of(id);
        if let Some((_, st)) = self.static_parts().iter().find(|(c, _)| *c == k) {
            merge_parts(&mut plan, &st.parts, 0.0);
        }
        if let Some((_, cars)) = self.car_parts().iter().find(|(c, _)| *c == k) {
            merge_parts(&mut plan, cars, 0.0);
        }
        for pk in &g.plots {
            self.plot_out(pk);
        }
        for pk in &g.plots {
            let dy = self.pad_of(&self.plots[pk.l]);
            let p = &self.plot_units[&pk.id].1;
            if let Some(spec) = &p.spec {
                plan.specs.push(spec.clone());
            }
            if let Some(s) = &p.silhouettes {
                merge_silhouettes(&mut plan.silhouettes, s, dy);
            }
            if let Some(d) = &p.dressed {
                merge_silhouettes(
                    &mut plan.silhouettes,
                    &SilhouettePlan {
                        parts: d.parts.clone(),
                        homes: Vec::new(),
                        lamps: Vec::new(),
                    },
                    0.0,
                );
                plan.buildings.push((d.t.clone(), d.panes.clone()));
            }
            if let Some(lot) = &p.lot {
                plan.lot = Some(lot.clone());
            }
            merge_parts(&mut plan, &p.parts, dy);
        }
        for (rk, variant) in &g.kerbs {
            let unit = &self.kerb_units[&(*rk, key_of(*variant))].1;
            if let Some((_, parts, _)) = unit.chunks.iter().find(|(c, ..)| *c == k) {
                merge_parts(&mut plan, parts, 0.0);
            }
        }
        if let Some(f) = &g.fence {
            self.fence_out(f);
            merge_parts(&mut plan, &self.fence_units[&key_of(f.id)].1, 0.0);
        }
        let terrain = self.terrain_now();
        let adds = self.ground_tiles.plan(
            self.world,
            id,
            terrain.as_deref(),
            if focus >= 0.0 {
                Some(focus as usize)
            } else {
                None
            },
            self.options.ground,
        );
        drop(terrain);
        let focused = (focus >= 0.0).then_some(focus as usize);
        menus_ground.extend(
            (self.ground_tiles)
                .plan(self.world, id, None, focused, self.options.ground)
                .ground,
        );
        plan.menus_ground = menus_ground;
        if !adds.signs.is_empty() {
            let list = batch(&mut plan.batches, PARKING_SIGN);
            for s in adds.signs {
                let i = Inst::new(s[0], s[1], s[2], s[3], s[4]);
                list.push(if s.len() > 5 { i.with_y(s[5]) } else { i });
            }
        }
        plan.ground.extend(adds.ground);
        plan
    }
}
