//! The rest of a layout's town: the buildings along its roads (the dense pass), the blocks filled in, the outdoor spots
//! and their trails, and the town put together.

use super::*;

impl Laying<'_> {
    /// The town's buildings, as the generator lays them (the dense pass).
    pub(in super::super) fn town_buildings(&mut self) {
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let mask = self.mask;
        let roads: &[RoadPlan] = &self.draft.roads;
        let area_rects = self.area_rects;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
        let code_at = |x: f64, z: f64| code_in(mask, cols, rows, x, z);
        let kinds_at = |p: Pt| buildings(code_at(p[0], p[1]));
        let Laying {
            ref mut pass,
            ref fronted_roads,
            ref built_along,
            ref lens,
            ..
        } = *self;
        // ---- the town's buildings, as the generator lays them (the dense pass) ----
        for &r in fronted_roads {
            if !built_along.contains(&r) {
                continue;
            }
            let road = &roads[r];
            let a = road.area.map_or_else(
                || {
                    let ls = &lens[&r];
                    nearest_area(point_at(&road.points, ls[road.points.len() - 1] / 2.0, ls).p)
                },
                |x| x as usize,
            );
            let mut rr = stream(mix(seed, &["rows", &road_key(road)]));
            pass.rows_along(
                a,
                r,
                &[1, -1],
                &mut rr,
                None,
                &RowLimits {
                    kinds_at: Some(&kinds_at),
                    ..Default::default()
                },
            );
        }
    }

    /// The blocks filled in.
    pub(in super::super) fn infill(&mut self) {
        let t = self.t;
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let draft = self.draft;
        let mask = self.mask;
        let area_rects = self.area_rects;
        let pass_from = self.pass_from;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
        let code_at = |x: f64, z: f64| code_in(mask, cols, rows, x, z);
        let kinds_at = |p: Pt| buildings(code_at(p[0], p[1]));
        let Laying {
            ref mut pass,
            ref placers,
            ..
        } = *self;
        // The blocks filled in.
        let built_cells: Vec<Vec<usize>> = draft
            .slots
            .iter()
            .chain(new_slots(pass_from, placers, &[], pass).iter())
            .map(|s| rect_cells(&plot_rect(t, s), cols, rows))
            .collect();
        let spots = infill_spots(mask, cols, rows, &built_cells);
        let area_at = |p: Pt| {
            area_rects
                .iter()
                .position(|q| off_rect(q, p) == 0.0)
                .unwrap_or_else(|| nearest_area(p))
        };
        let mut infill_rand = stream(mix(seed, &["infill"]));
        for p in spots {
            let mut done = false;
            for [dx, dz] in INFILL_NUDGE {
                if !pass
                    .fill_points(
                        area_at(p),
                        &[[p[0] + dx, p[1] + dz]],
                        &mut infill_rand,
                        &kinds_at,
                    )
                    .is_empty()
                {
                    done = true;
                    break;
                }
            }
            if done {
                continue;
            }
            let kinds = shuffled(&kinds_at(p).unwrap_or_default(), &mut infill_rand);
            'kinds: for k in kinds {
                let only = |q: Pt| kinds_at(q).filter(|l| l.contains(&k)).map(|_| vec![k]);
                for [dx, dz] in INFILL_NUDGE {
                    if !pass
                        .fill_points(
                            area_at(p),
                            &[[p[0] + dx, p[1] + dz]],
                            &mut infill_rand,
                            &only,
                        )
                        .is_empty()
                    {
                        break 'kinds;
                    }
                }
            }
        }
    }

    /// Each green with no frontage near a town or village with no outdoor spot on it, then each patch of green the lots
    /// left with none on it: an outdoor spot, a trail to it from the area's streets.
    pub(in super::super) fn outdoor_spots(&mut self) {
        let t = self.t;
        let content = self.content;
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let w = self.w;
        let d = self.d;
        let draft = self.draft;
        let open = self.open;
        let mask = self.mask;
        let roads: &[RoadPlan] = &self.draft.roads;
        let areas = self.areas;
        let area_rects = self.area_rects;
        let pass_from = self.pass_from;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
        let grid = Grid {
            codes: mask,
            cols,
            rows,
        };
        let Laying {
            ref mut pass,
            ref mut placers,
            ref spec,
            ..
        } = *self;
        // Each green with no frontage near a town or village with no outdoor spot on it, then each patch of green the lots
        // left with none on it: an outdoor spot, a trail to it from the area's streets.
        let mut land: Option<Cells> = None;
        let mut water: Option<Vec<u8>> = None;
        let mut trails: Vec<RoadPlan> = Vec::new();
        let mut names: Vec<String> = roads
            .iter()
            .map(|r| r.name.clone().unwrap_or_default())
            .collect();
        let reach = road_reach(draft);
        let outdoor: Vec<&PublicTemplate> = t
            .parks
            .iter()
            .filter(|p| p.kind == Some(PublicKind::Outdoor))
            .collect();
        let mut spot_ids: Vec<String> = Vec::new();
        for id in spec
            .spots
            .iter()
            .cloned()
            .chain(outdoor.iter().map(|p| p.id.clone()))
        {
            if !spot_ids.contains(&id) && outdoor.iter().any(|p| p.id == id) {
                spot_ids.push(id);
            }
        }
        let green_code = code(UseKind::Green);
        let lot_cells = |placers: &[LotPlacer], pass: &DensePass| -> Vec<usize> {
            draft
                .slots
                .iter()
                .chain(new_slots(pass_from, placers, &[], pass).iter())
                .flat_map(|s| rect_cells(&plot_rect(t, s), cols, rows))
                .collect()
        };
        struct Patch {
            cells: Vec<usize>,
            centre: Pt,
            area: usize,
            far: bool,
        }
        let mut patches: Vec<Patch> = green_spots(draft)
            .into_iter()
            .map(|g| Patch {
                cells: g.cells,
                centre: g.centre,
                area: g.area,
                far: true,
            })
            .collect();
        {
            let mut taken = lot_cells(placers, pass);
            for g in &draft.greens {
                taken.extend(poly_cells(g, cols, rows));
            }
            for cells in green_patches(mask, cols, rows, &taken) {
                if cells.len() < SPOT_LEAST || !cells.iter().any(|&k| reach[k] as f64 <= SPOT_NEAR)
                {
                    continue;
                }
                let n = cells.len() as f64;
                let centre = cells.iter().fold([0.0, 0.0], |m, &k| {
                    let c = cell_mid(k, cols);
                    [m[0] + c[0] / n, m[1] + c[1] / n]
                });
                let area = nearest_area(centre);
                patches.push(Patch {
                    cells,
                    centre,
                    area,
                    far: false,
                });
            }
        }
        let mut spots_in = vec![0usize; areas.len()];
        for spot in &patches {
            if !spot.cells.iter().any(|&k| mask[k] == green_code) {
                continue;
            }
            let kept = draft
                .slots
                .iter()
                .chain(new_slots(pass_from, placers, &[], pass).iter())
                .any(|s| {
                    s.kind == SlotKind::Outdoor
                        && rect_cells(&plot_rect(t, s), cols, rows)
                            .iter()
                            .any(|k| spot.cells.contains(k))
                });
            if kept {
                continue;
            }
            let mut rand = stream(mix(
                seed,
                &[
                    "spot",
                    &num(js::round(spot.centre[0])),
                    &num(js::round(spot.centre[1])),
                ],
            ));
            if water.is_none() {
                water = Some(unrle(&open.water, (w * d) as usize));
            }
            if land.is_none() {
                land = open.land.as_ref().map(cells8);
            }
            let Some(cells8_) = land.as_ref() else { break };
            let water_ref = water.as_ref().unwrap();
            let home = middle(&area_rects[spot.area]);
            let first = spots_in[spot.area];
            spots_in[spot.area] += 1;
            let mut site: Option<(&PublicTemplate, (f64, f64, Facing))> = None;
            for k in 0..spot_ids.len() {
                let id = &spot_ids[(first + k) % spot_ids.len()];
                let place = *outdoor.iter().find(|p| &p.id == id).unwrap();
                if let Some(at) = site_in(
                    place,
                    &spot.cells,
                    home,
                    cells8_,
                    water_ref,
                    &pass.lots.ground,
                    t,
                    &grid,
                    w,
                    d,
                    spot.far.then_some(reach.as_slice()),
                ) {
                    site = Some((place, at));
                    break;
                }
            }
            let Some((place, (x, z, facing))) = site else {
                continue;
            };
            let frame = place.lot.unwrap_or(t.plot);
            let mut placer = placer_on(content, t, roads);
            let area = &areas[spot.area];
            let u = Unplaced {
                kind: SlotKind::Outdoor,
                area: Some(spot.area as f64),
                template: place.id.clone(),
                name: format!("{} {}", area.name, place.name),
                lot: Some(LotSize::Medium),
                w: Some(frame.width),
                d: Some(frame.depth),
                garden: None,
                anchor: None,
                farm: None,
                dress: None,
                upper: None,
            };
            lend(pass, &mut placer);
            let i = placer.put(
                &u,
                crate::town::At {
                    x,
                    z,
                    facing,
                    anchor: None,
                },
                None,
                None,
                &mut rand,
            );
            lend(pass, &mut placer);
            let slot = placer.slots[i].clone();
            let area_roads: Vec<usize> = (0..roads.len())
                .filter(|&i| {
                    roads[i].area == Some(spot.area as f64)
                        && !matches!(
                            roads[i].kind,
                            Some(RoadKind::Trail) | Some(RoadKind::Country)
                        )
                })
                .collect();
            let plan_a = AreaPlan {
                name: area.name.clone(),
                rect: area_rect(area),
                centre: home,
                roads: area_roads.clone(),
                greens: Vec::new(),
                spec: spec.town.clone(),
                ports: Vec::new(),
            };
            let mut others: Vec<PlotSlot> = draft.slots.clone();
            others.extend(new_slots(pass_from, placers, &[], pass));
            others.push(slot.clone());
            let all_roads: Vec<RoadPlan> = roads.iter().chain(&trails).cloned().collect();
            let trail = if area_roads.is_empty() {
                None
            } else {
                trail_to(
                    &slot, &plan_a, &all_roads, &others, water_ref, cells8_, t, w, d,
                )
            };
            let Some(trail) = trail else { continue };
            let mut name = format!("{} Trail", slot.name);
            if names.contains(&name) {
                name = format!("{} Path", slot.name);
            }
            let mut k = 2;
            while names.contains(&name) {
                name = format!("{} Trail {k}", slot.name);
                k += 1;
            }
            names.push(name.clone());
            for &[px, pz] in &trail.points {
                pass.lots
                    .ground
                    .take(&rect(px.floor() - 1.0, pz.floor() - 1.0, 3.0, 3.0), 0.0);
            }
            trails.push(RoadPlan {
                name: Some(name),
                area: Some(spot.area as f64),
                ..trail
            });
            placers.push(placer);
        }
        self.trails = trails;
    }

    /// The town put together: the new lots and trails added to the draft, what stands over them, their names.
    pub(in super::super) fn into_next(self) -> NeighbourhoodDraft {
        let t = self.t;
        let content = self.content;
        let seed = self.seed;
        let draft = self.draft;
        let open = self.open;
        let roads: &[RoadPlan] = &self.draft.roads;
        let pass_from = self.pass_from;
        let Laying {
            pass,
            placers,
            trails,
            ..
        } = self;
        let first_new = draft.slots.len();
        let added: Vec<PlotSlot> = new_slots(pass_from, &placers, &[], &pass)
            .into_iter()
            .enumerate()
            .map(|(k, s)| PlotSlot {
                index: (first_new + k) as f64,
                ..s
            })
            .collect();
        drop(pass);
        let mut all_roads = roads.to_vec();
        all_roads.extend(trails);
        let mut pads = draft.open.as_ref().unwrap().pads.clone();
        for s in &added {
            let Some(l) = open.land.as_ref().filter(|_| s.kind == SlotKind::Outdoor) else {
                continue;
            };
            let r = plot_rect(t, s);
            let h = js::round(height_at(l, r.x + r.w / 2.0, r.z + r.d / 2.0) * 10.0) / 10.0;
            pads.insert(s.index as u32, if h == 0.0 || h.is_nan() { 0.0 } else { h });
        }
        let mut next = draft.clone();
        next.roads = all_roads.clone();
        next.slots.extend(added);
        next.open.as_mut().unwrap().pads = pads;
        // (What stands over the new places, the new flats buildings' names, and every new public lot given its place.)
        next = with_buildings(&next, t, content, first_new, mix(seed, &["names"]));
        next
    }
}
