//! The street planned a chunk and a group at a time, and the plans kept and evicted.

use super::*;

impl Street {
    /// Every chunk to draw to be looked at again; those no longer drawn go.
    pub(super) fn queue(&mut self) {
        let Some(l) = &mut self.layout else {
            return;
        };
        let mut all: Vec<i64> = l.town.chunk_ids().into_iter().map(|i| i as i64).collect();
        all.sort_unstable();
        let wanted = &self.wanted;
        let gone: Vec<i64> = self
            .drawn
            .keys()
            .copied()
            .filter(|id| {
                wanted.as_ref().is_some_and(|w| !w.contains(id)) || all.binary_search(id).is_err()
            })
            .collect();
        for id in gone {
            self.drawn.remove(&id);
            self.dirty.insert(group_of(id as f64) as i64);
        }
        self.todo = all
            .into_iter()
            .rev()
            .filter(|id| wanted.as_ref().is_none_or(|w| w.contains(id)))
            .collect();
    }

    /// Plans the chunks waiting for it, then makes their groups' parts, while `more()` says the slice lasts
    /// (`material`: a manifest material by key; `clock`: ms, for the stats). True when work is left: call again
    /// after a turn.
    pub fn plan(
        &mut self,
        material: &dyn Fn(&str) -> Option<MaterialEntry>,
        clock: &dyn Fn() -> f64,
        more: &mut dyn FnMut() -> bool,
    ) -> bool {
        let Some(layout) = &mut self.layout else {
            return false;
        };
        let focus = self.focus;
        while let Some(&id) = self.todo.last() {
            let key = layout.town.chunk_key(id as f64, focus);
            if self.drawn.get(&id) != Some(&key) {
                let kept = self.planned.entry(id).or_default();
                let at = kept.iter().position(|p| p.key == key);
                if at.is_none_or(|i| kept[i].parts.is_none()) {
                    let t0 = clock();
                    let plan = layout.town.chunk(id as f64, focus);
                    let made = Self::planned_of(
                        &mut self.surfaces,
                        &mut self.slot_keys,
                        self.options,
                        material,
                        plan,
                        &key,
                    );
                    self.stats.planned += 1;
                    self.stats.plan_ms = self.stats.plan_ms.max(clock() - t0);
                    match at {
                        Some(i) => kept[i] = made,
                        None => kept.insert(0, made),
                    }
                }
                let i = kept
                    .iter()
                    .position(|p| p.key == key)
                    .expect("planned above");
                let p = kept.remove(i);
                kept.insert(0, p);
                kept.truncate(PLANS_KEPT);
                self.drawn.insert(id, key);
                self.dirty.insert(group_of(id as f64) as i64);
            }
            self.clock += 1;
            if let Some(p) = self.planned.get_mut(&id).and_then(|k| k.first_mut()) {
                p.drawn_at = self.clock;
            }
            self.todo.pop();
            if !more() {
                return true;
            }
        }
        // (The plots' and fences' planned parts are kept for the chunks drawn.)
        layout.town.keep_units(self.wanted.as_ref(), focus);
        let mut dirty: Vec<i64> = self.dirty.iter().copied().collect();
        dirty.sort_unstable();
        for g in dirty {
            self.dirty.remove(&g);
            match self.group_plan(g) {
                Some(plan) => self.groups.insert(g, plan),
                None => self.groups.remove(&g),
            };
            if !self.dirty.is_empty() && !more() {
                return true;
            }
        }
        self.evict();
        false
    }

    /// Lets go of the parts of the plans not drawn past `DATA_KEPT`, least recently drawn first.
    fn evict(&mut self) {
        let mut spare: Vec<(u64, i64, usize, usize)> = Vec::new();
        for (id, list) in &self.planned {
            let drawn = self.drawn.get(id);
            for (i, p) in list.iter().enumerate() {
                if p.parts.is_some() && drawn != Some(&p.key) {
                    spare.push((p.drawn_at, *id, i, p.bytes));
                }
            }
        }
        let mut total: usize = spare.iter().map(|s| s.3).sum();
        if total <= DATA_KEPT {
            return;
        }
        spare.sort_unstable();
        for (_, id, i, bytes) in spare {
            if total <= DATA_KEPT {
                break;
            }
            total -= bytes;
            let p = &mut self.planned.get_mut(&id).expect("listed")[i];
            p.parts = None;
            p.bytes = 0;
        }
    }

    /// The street's slot for surface `key` (made with `make` the first time; equal surfaces share a slot).
    fn slot(
        surfaces: &mut Vec<Surface>,
        keys: &mut HashMap<String, u16>,
        key: &str,
        make: impl FnOnce() -> Surface,
    ) -> u16 {
        if let Some(&s) = keys.get(key) {
            return s;
        }
        let s = make();
        let at = surfaces.iter().position(|x| *x == s).unwrap_or_else(|| {
            surfaces.push(s);
            surfaces.len() - 1
        }) as u16;
        keys.insert(key.to_string(), at);
        at
    }

    /// A chunk's plan as kept: its parts in the street's slots (how each mesh is drawn).
    fn planned_of(
        surfaces: &mut Vec<Surface>,
        keys: &mut HashMap<String, u16>,
        options: Options,
        material: &dyn Fn(&str) -> Option<MaterialEntry>,
        plan: ChunkPlan,
        key: &str,
    ) -> Planned {
        let layers = options.layers;
        let of = |e: Option<&MaterialEntry>| {
            e.map_or(Surface::plain(1.0, 0.0), |e| Surface::of(e, layers))
        };
        // (The slots made of no manifest entry first: the plain finish, unlit, the window glass lit and dark.)
        let plain = Self::slot(surfaces, keys, PLAIN, || {
            let mut s = Surface::plain(1.0, 0.0);
            s.flags = mat::PLAIN | mat::FINISH_IN_ALPHA;
            s
        });
        let unlit = Self::slot(surfaces, keys, UNLIT, || Surface::plain(1.0, 0.0));
        let glass = material(materials::GLASS);
        let dark = Self::slot(surfaces, keys, DARK_GLASS, || of(glass.as_ref()));
        Self::slot(surfaces, keys, LIT_GLASS, || {
            let mut s = of(glass.as_ref());
            s.flags |= mat::EMISSIVE;
            s
        });
        let mut slot_of = |key: &str| -> (u16, f64) {
            let entry = material(key);
            let alpha = entry.as_ref().and_then(|e| e.alpha).unwrap_or(1.0);
            (
                Self::slot(surfaces, keys, key, || of(entry.as_ref())),
                alpha,
            )
        };
        // A house part as the viewed house's are drawn, roofs too (a neighbour's walls are always up).
        let house_part =
            |part: &HousePart, slot_of: &mut dyn FnMut(&str) -> (u16, f64)| -> Option<Part> {
                let (slot, alpha, kind) = match &part.surface {
                    HouseSurface::Surface { key, .. } => {
                        let (s, a) = slot_of(key);
                        (s, a, Kind::Opaque)
                    }
                    HouseSurface::Glass { .. } => {
                        let (s, a) = slot_of(materials::CLEAR_GLASS);
                        (s, a, Kind::Glass)
                    }
                    HouseSurface::ContactShadow => (unlit, 1.0, Kind::Contact),
                    HouseSurface::NeighbourGlass { .. } => (dark, 1.0, Kind::Opaque),
                };
                let kind = match (part.cut, kind) {
                    (true, Kind::Glass) => Kind::HouseGlass,
                    (true, Kind::Contact) => Kind::HouseContact,
                    (true, _) => Kind::House,
                    (false, k) => k,
                };
                part_of(&part.geo, kind, slot, true, alpha)
            };
        let cast = if options.shadows { "|cast" } else { "" };
        let mut parts: Vec<(String, Part)> = Vec::new();
        for p in &plan.silhouettes.parts {
            let name = format!(
                "{}{}{}",
                p.name,
                if p.shadow_only { "|shadow" } else { "" },
                if p.cast { cast } else { "" }
            );
            if let Some(part) = house_part(p, &mut slot_of) {
                parts.push((name, part));
            }
        }
        let walk = slot_of("material.sidewalk").0;
        let own = [
            (
                WALK.to_string(),
                part_of(&plan.walk, Kind::Opaque, walk, true, 1.0),
            ),
            (
                format!("{PROPS}{cast}"),
                part_of(&plan.props, Kind::Opaque, plain, true, 1.0),
            ),
            (
                LAMPS.into(),
                part_of(&plan.glow, Kind::Glow, unlit, false, 1.0),
            ),
            (
                POOLS.into(),
                part_of(&plan.pools, Kind::Pool, unlit, false, 1.0),
            ),
            (
                SHADOWS.into(),
                part_of(&plan.shadows, Kind::Contact, unlit, true, 1.0),
            ),
        ];
        parts.extend(own.into_iter().filter_map(|(n, p)| Some((n, p?))));
        // The ground layers as the lot draws its own; road paint in the plain finish over the road.
        let mut ground_part = |g: &client_scene::street::GroundLayer| {
            let (kind, slot) = if g.paint {
                (Kind::Decal, plain)
            } else {
                (Kind::Opaque, slot_of(&g.material).0)
            };
            part_of(&g.geo, kind, slot, g.paint || g.toned, 1.0)
        };
        // (A layer the menus' town lays flat is drawn on the land out of it only; its flat twin in it only.)
        let flat: std::collections::HashSet<&str> = (plan.menus_ground.iter())
            .chain(&plan.menus_lot_ground)
            .map(|g| g.name.as_str())
            .collect();
        let mode = |g: &client_scene::street::GroundLayer| {
            if flat.contains(g.name.as_str()) {
                "|game"
            } else {
                ""
            }
        };
        for g in &plan.ground {
            if let Some(p) = ground_part(g) {
                parts.push((format!("ground|{}|{}{}", g.name, g.material, mode(g)), p));
            }
        }
        for g in &plan.menus_ground {
            if let Some(p) = ground_part(g) {
                parts.push((format!("ground|{}|{}|menus", g.name, g.material), p));
            }
        }
        // (The viewed lot's own goes with its share: the lot draws its paths and the town's paving on it.)
        let lot_flags = |suffix: &str| name_flags(&format!("ground|{suffix}"));
        let mut lot_ground: Vec<(Part, u32)> = Vec::new();
        for g in &plan.lot_ground {
            if let Some(p) = ground_part(g) {
                lot_ground.push((p, lot_flags(mode(g))));
            }
        }
        for g in &plan.menus_lot_ground {
            if let Some(p) = ground_part(g) {
                lot_ground.push((p, lot_flags("|menus")));
            }
        }
        let panes = |g: &Geo| panes_of(g, dark);
        let homes = plan
            .silhouettes
            .homes
            .iter()
            .map(|(s, g)| ([s.x0, s.z0, s.x1, s.z1], panes(g)))
            .collect();
        let buildings = plan
            .buildings
            .iter()
            .map(|(t, sets)| (t.clone(), sets.iter().map(panes).collect()))
            .collect();
        let mut lot = plan.lot.map(|lot| {
            let mut parts: Vec<Part> = lot
                .silhouettes
                .parts
                .iter()
                .filter_map(|p| house_part(p, &mut slot_of))
                .collect();
            parts.extend(part_of(&lot.props, Kind::Opaque, plain, true, 1.0));
            parts.extend(part_of(&lot.glow, Kind::Glow, unlit, false, 1.0));
            parts.extend(part_of(&lot.pools, Kind::Pool, unlit, false, 1.0));
            let porches = lot
                .porches
                .iter()
                .map(|p| {
                    let mut l = Vec::new();
                    l.extend(part_of(&p.props, Kind::Opaque, plain, true, 1.0));
                    l.extend(part_of(&p.glow, Kind::Glow, unlit, false, 1.0));
                    l.extend(part_of(&p.pools, Kind::Pool, unlit, false, 1.0));
                    (p.look, l)
                })
                .collect();
            LotShare {
                parts,
                porches,
                ground: Vec::new(),
            }
        });
        if !lot_ground.is_empty() {
            lot.get_or_insert_default().ground = lot_ground;
        }
        let bytes = parts.iter().map(|(_, p)| part_bytes(p)).sum();
        Planned {
            key: key.to_string(),
            parts: Some(parts),
            bytes,
            drawn_at: 0,
            homes,
            buildings,
            batches: plan.batches,
            lot,
        }
    }

    /// Group `g`'s plan from its drawn chunks, or the one it has if they are the same (None: none drawn).
    fn group_plan(&mut self, g: i64) -> Option<GroupPlan> {
        let mut members: Vec<i64> = self
            .drawn
            .keys()
            .copied()
            .filter(|&id| group_of(id as f64) as i64 == g)
            .collect();
        if members.is_empty() {
            return None;
        }
        members.sort_unstable();
        let plans: Vec<&Planned> = members
            .iter()
            .map(|id| {
                let key = &self.drawn[id];
                self.planned[id]
                    .iter()
                    .find(|p| &p.key == key)
                    .expect("a drawn chunk's plan is kept")
            })
            .collect();
        let key = plans
            .iter()
            .map(|p| p.key.as_str())
            .collect::<Vec<_>>()
            .join("|");
        if self.groups.get(&g).is_some_and(|p| p.key == key) {
            return self.groups.remove(&g);
        }
        // The parts by draw name, in the first chunk's order, then what the others add.
        let mut names: Vec<String> = Vec::new();
        for p in &plans {
            for (n, _) in parts_of(p) {
                if !names.contains(n) {
                    names.push(n.clone());
                }
            }
        }
        let members: Vec<(i64, String)> = members
            .iter()
            .zip(&plans)
            .map(|(id, p)| (*id, p.key.clone()))
            .collect();
        // The panes: the homes', then each building's sets, each a range of one mesh.
        let home_sets: Vec<&([f64; 4], Panes)> = plans.iter().flat_map(|p| &p.homes).collect();
        let building_sets: Vec<&Panes> = plans
            .iter()
            .flat_map(|p| p.buildings.iter().flat_map(|(_, l)| l))
            .collect();
        let (sets, pane_indices) = pane_mesh(
            home_sets
                .iter()
                .map(|(_, p)| p)
                .chain(building_sets.iter().copied()),
        );
        let homes: Vec<(usize, [f64; 4])> = home_sets
            .iter()
            .enumerate()
            .map(|(i, (b, _))| (i, *b))
            .collect();
        let mut next = home_sets.len();
        let mut lights = Vec::new();
        for (t, list) in plans.iter().flat_map(|p| &p.buildings) {
            lights.push(Lights {
                building: t.clone(),
                sets: (next..next + list.len()).collect(),
            });
            next += list.len();
        }
        // The models' copies, by model in the chunks' order.
        let mut models: Vec<(String, Vec<[f32; 16]>, bool)> = Vec::new();
        for p in &plans {
            for (k, list) in &p.batches {
                if list.is_empty() {
                    continue;
                }
                let at = match models.iter().position(|m| &m.0 == k) {
                    Some(i) => i,
                    None => {
                        models.push((
                            k.clone(),
                            Vec::new(),
                            casts_shadow(k) && self.options.shadows,
                        ));
                        models.len() - 1
                    }
                };
                let flat = k == FOLIAGE[HEDGE];
                for it in list {
                    let mut m = [0.0f32; 16];
                    instance_matrix(it, flat, &mut m);
                    models[at].1.push(m);
                }
            }
        }
        let pane_vertices: usize = sets.iter().map(|s| s.vertices.len()).sum();
        let bytes = plans.iter().map(|p| p.bytes).sum::<usize>()
            + pane_vertices * (size_of::<Vertex>() + 4)
            + pane_indices.len() * 4;
        let (cx, cz) = chunk_coords(g as f64);
        Some(GroupPlan {
            key,
            members,
            names,
            pane_indices,
            sets,
            homes,
            lights,
            models,
            centre: [(cx + 0.5) * SUPERCHUNK, (cz + 0.5) * SUPERCHUNK],
            bytes,
        })
    }
}
