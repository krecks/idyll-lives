//! The town a layout builds, before its land is settled.

use super::*;

/// The town `plan` (step 2's layout) builds, before its land is settled. `base`: the
/// proposal it was laid out from (None: everything zoned is built from the uses).
pub fn lay_out_uses(
    base: Option<&Proposal>,
    plan: &NeighbourhoodDraft,
    t: &Templates,
    content: &Content,
    seed: f64,
) -> NeighbourhoodDraft {
    let Some(open) = plan.open.as_ref().filter(|o| !o.areas.is_empty()) else {
        return plan.clone();
    };
    let (w, d) = (plan.width, plan.depth);
    let layer = uses_of_draft(plan);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let painted0 = unpack_uses(&layer);
    // (Land zoned too far from a road builds nothing, but a green that becomes an outdoor spot.)
    let mut codes = painted0.clone();
    let far = hatched(plan);
    for k in 0..codes.len() {
        if far[k] != 0 {
            codes[k] = 0;
        }
    }
    let full = base.is_none() || seed != PROPOSAL_SEED;
    let town = base.map(|b| without_uses(b.built_plan.as_ref().unwrap_or(&b.built)));

    // ---- what is built again ----
    let mut dirty = vec![0u8; codes.len()];
    let mut zoned: Option<Vec<u8>> = None;
    if full {
        dirty.fill(1);
        zoned = Some(painted0.iter().map(|&c| (c != 0) as u8).collect());
    } else {
        let was = unpack_uses(&uses_of_draft(&base.unwrap().plan));
        for k in 0..codes.len() {
            if painted0[k] != was[k] {
                dirty[k] = 1;
            }
        }
        dirty = grown(&dirty, cols, rows, DIRTY_GROW);
    }

    // ---- what of the proposal's town stays ----
    let mut draft_open = open.clone();
    draft_open.places = Some(Vec::new());
    draft_open.parking = Vec::new();
    draft_open.car_parks = Some(Vec::new());
    draft_open.pads = Default::default();
    let mut draft = NeighbourhoodDraft {
        slots: Vec::new(),
        households: Vec::new(),
        open: Some(draft_open),
        diagnostics: Some(Diagnostics {
            dropped: Vec::new(),
            roads: plan.diagnostics.as_ref().and_then(|g| g.roads.clone()),
            villages: None,
            pieces: None,
            slopes: None,
            motorway: None,
        }),
        ..plan.clone()
    };
    let mut touched: BTreeSet<i64> = BTreeSet::new();
    let mut cleared: Vec<PlotSlot> = Vec::new();
    if let Some(town) = town.as_ref().filter(|t| t.open.is_some()) {
        let tops = town.open.as_ref().unwrap();
        let area_map: Vec<i64> = tops
            .areas
            .iter()
            .map(|a| {
                open.areas
                    .iter()
                    .position(|b| b.name == a.name)
                    .map_or(-1, |i| i as i64)
            })
            .collect();
        let (gone_lots, gone_trails) =
            cleared_for(town, plan, t, &dirty, zoned.as_deref(), &area_map);
        let amap = |a: f64| area_map[a as usize];
        for &i in &gone_lots {
            touched.insert(amap(town.slots[i].area.unwrap_or(0.0)));
        }
        cleared.extend(gone_lots.iter().map(|&i| PlotSlot {
            area: Some(amap(town.slots[i].area.unwrap_or(0.0)) as f64),
            ..town.slots[i].clone()
        }));
        // (The land what was cleared stood on is built again too.)
        if !full {
            for &i in &gone_lots {
                for k in rect_cells(&plot_rect(t, &town.slots[i]), cols, rows) {
                    dirty[k] = 1;
                }
            }
        }
        let left = remove_lots(town, &gone_lots);
        let lo = left.open.as_ref().unwrap();
        // (Its car parks whose area stays and whose bays are all clear of the layout's roads, each whole.)
        let ground = Ground::new(w as usize, d as usize, &plan.roads, &plan.greens);
        let drop: Vec<usize> = (0..lo.parking.len())
            .filter(|&i| {
                amap(lo.parking[i].area) < 0
                    || !ground.free(
                        &bay_rect(lo.parking[i].x, lo.parking[i].z, lo.parking[i].yaw),
                        0.0,
                        false,
                    )
            })
            .collect();
        let (kept_bays, kept_parks) = without_bays(&lo.parking, lo.car_parks.as_deref(), drop);
        let parking: Vec<ParkingBay> = kept_bays
            .into_iter()
            .map(|p| ParkingBay {
                area: amap(p.area) as f64,
                ..p
            })
            .collect();
        let car_parks: Vec<CarPark> = kept_parks
            .unwrap_or_default()
            .into_iter()
            .map(|p| CarPark {
                area: amap(p.area) as f64,
                ..p
            })
            .collect();
        let roads: Vec<RoadPlan> = plan
            .roads
            .iter()
            .enumerate()
            .filter(|(i, _)| !gone_trails.contains(i))
            .map(|(_, r)| r.clone())
            .collect();
        draft.roads = roads;
        draft.slots = left
            .slots
            .iter()
            .map(|s| PlotSlot {
                area: Some(amap(s.area.unwrap_or(0.0)) as f64),
                ..s.clone()
            })
            .collect();
        let o = draft.open.as_mut().unwrap();
        o.places = Some(
            lo.places
                .clone()
                .unwrap_or_default()
                .into_iter()
                .map(|p| client_base::protocol_town::TownPlace {
                    area: amap(p.area) as f64,
                    ..p
                })
                .collect(),
        );
        o.pads = lo.pads.clone();
        o.parking = parking;
        o.car_parks = Some(car_parks);
    }
    touched.remove(&-1);

    // ---- the areas, and the stretches to fill ----
    let base_ids: BTreeSet<String> = town
        .as_ref()
        .map_or(BTreeSet::new(), |t| t.roads.iter().map(road_id).collect());
    let fresh: BTreeSet<usize> = (0..draft.roads.len())
        .filter(|&i| !base_ids.contains(&road_id(&draft.roads[i])))
        .collect();
    let (made_draft, made_villages) = areas_for(&draft, content, seed, Some(&dirty), Some(&fresh));
    draft = made_draft;
    let areas: Vec<TownArea> = draft.open.as_ref().unwrap().areas.clone();
    let area_rects: Vec<Rect> = areas.iter().map(area_rect).collect();
    let nearest_area = |p: Pt| {
        (0..area_rects.len()).fold(0, |k, i| {
            if off_rect(&area_rects[i], p) < off_rect(&area_rects[k], p) {
                i
            } else {
                k
            }
        })
    };
    let mut stretches: Vec<(crate::proposal::Stretch, usize)> =
        stretches_of(&draft, Some(&dirty), Some(&fresh))
            .into_iter()
            .filter(|st| st.dirty)
            .map(|st| {
                let a = draft.roads[st.road]
                    .area
                    .map_or_else(|| nearest_area(st.mid), |a| a as usize);
                (st, a)
            })
            .collect();
    stretches.sort_by(|x, y| {
        x.1.cmp(&y.1).then_with(|| {
            let dx =
                dist(x.0.mid, middle(&area_rects[x.1])) - dist(y.0.mid, middle(&area_rects[y.1]));
            dx.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal)
        })
    });
    for (_, a) in &stretches {
        touched.insert(*a as i64);
    }
    for &i in &fresh {
        if let Some(a) = draft.roads.get(i).and_then(|r| r.area) {
            touched.insert(a as i64);
        }
    }
    for &v in &made_villages {
        touched.insert(v as i64);
    }
    if full {
        for a in 0..areas.len() {
            touched.insert(a as i64);
        }
    }

    // (Each changed area's parking is laid again after.)
    {
        let o = draft.open.as_ref().unwrap();
        let drop: Vec<usize> = (0..o.parking.len())
            .filter(|&i| touched.contains(&(o.parking[i].area as i64)))
            .collect();
        let o2 = open_without_bays(o, drop);
        draft.open = Some(o2);
    }

    // ---- where new things go: the land painted a use, and to be built again ----
    let mask: Vec<u8> = (0..codes.len())
        .map(|k| if dirty[k] != 0 { codes[k] } else { 0 })
        .collect();
    let grid = Grid {
        codes: &mask,
        cols,
        rows,
    };
    let code_at = |x: f64, z: f64| {
        let (ci, cj) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
        if ci >= 0.0 && cj >= 0.0 && ci < cols as f64 && cj < rows as f64 {
            mask[(cj * cols as f64 + ci) as usize]
        } else {
            0
        }
    };
    let roads: Vec<RoadPlan> = draft.roads.clone();
    let behind = |r: usize, p: Pt, n: Pt, kind: UseKind| {
        let half = roads[r].width / 2.0;
        PROBES
            .iter()
            .any(|&b| code_at(p[0] + n[0] * (half + b), p[1] + n[1] * (half + b)) == code(kind))
    };
    let kinds_at = |p: Pt| buildings(code_at(p[0], p[1]));

    // ---- the frontage, area by area ----
    let spec = spec_for(&draft);
    let fronted_roads: Vec<usize> = (0..roads.len()).filter(|&i| fronted(&roads[i])).collect();
    let town_fronts: Vec<usize> = fronted_roads
        .iter()
        .copied()
        .filter(|&r| roads[r].kind != Some(RoadKind::Country))
        .collect();
    let meets: HashMap<usize, Vec<f64>> = meets_of(&roads, town_fronts.iter().copied());
    let off_corners = corners_of(&roads, &town_fronts, CORNER, &meets);
    let lens: HashMap<usize, Vec<f64>> = fronted_roads
        .iter()
        .map(|&r| (r, lengths(&roads[r].points)))
        .collect();
    let corners = |f: &Frontage| {
        let r = f.road as usize;
        if roads[r].kind == Some(RoadKind::Country) {
            straight_around(&roads[r].points, f.s, BEND, BEND_MOST, &lens[&r])
        } else {
            off_corners(f)
        }
    };
    let mut by_area: Vec<Vec<Frontage>> = vec![Vec::new(); areas.len()];
    for f in frontage_of(&roads, Some(&fronted_roads), [0.0, 0.0], &mut || 0.0) {
        let half = roads[f.road as usize].width / 2.0;
        if PROBES
            .iter()
            .any(|&b| code_at(f.p[0] + f.n[0] * (half + b), f.p[1] + f.n[1] * (half + b)) != 0)
        {
            let a = roads[f.road as usize]
                .area
                .map_or_else(|| nearest_area(f.p), |a| a as usize);
            by_area[a].push(f);
        }
    }
    // (The roads with land painted along them, either side.)
    let built_along: BTreeSet<usize> = fronted_roads
        .iter()
        .copied()
        .filter(|&r| {
            let road = &roads[r];
            let ls = lengths(&road.points);
            let mut s = 2.0;
            while s < ls[ls.len() - 1] {
                let pa = point_at(&road.points, s, &ls);
                let nn = left_of(pa.t);
                for side in [1.0, -1.0] {
                    if PROBES.iter().any(|&b| {
                        code_at(
                            pa.p[0] + nn[0] * side * (road.width / 2.0 + b),
                            pa.p[1] + nn[1] * side * (road.width / 2.0 + b),
                        ) != 0
                    }) {
                        return true;
                    }
                }
                s += 4.0;
            }
            false
        })
        .collect();
    for (a, list) in by_area.iter_mut().enumerate() {
        let mut rand = stream(mix(seed, &["frontage", &areas[a].name]));
        let mid = middle(&area_rects[a]);
        for f in list.iter_mut() {
            f.far = dist(f.p, mid) + rand() * 10.0;
        }
        list.sort_by(|x, y| {
            x.far
                .partial_cmp(&y.far)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let heart_of = |a: usize| -> Pt {
        let c = draft
            .open
            .as_ref()
            .unwrap()
            .centre
            .as_ref()
            .and_then(|cs| cs.iter().find(|q| q.area == a as f64 && q.poly.len() >= 3));
        c.map_or_else(|| middle(&area_rects[a]), |c| centroid(&c.poly))
    };
    let wanted = |a: usize| !by_area[a].is_empty() && (full || touched.contains(&(a as i64)));

    // ---- the lots, area by area as the generator lays them ----
    let ground = town_ground(&draft, t, None);
    let mask_ref = &mask;
    let mut pass = DensePass::of_draft(DenseDraft {
        draft: &draft,
        t,
        content,
        ground,
    });
    pass.allow = Some(Box::new(move |r: &Rect, u: BuildingUse| {
        use_of(u)
            .is_some_and(|kind| painted(mask_ref, &poly_cells(&rect_poly(r), cols, rows), kind))
    }));
    let pass_from = pass.count();
    let mut placers: Vec<LotPlacer> = Vec::new();
    let new_slots =
        |placers: &[LotPlacer], current: &[&LotPlacer], pass: &DensePass| -> Vec<PlotSlot> {
            let mut out: Vec<PlotSlot> = placers
                .iter()
                .flat_map(|p| p.slots.iter().cloned())
                .collect();
            for p in current {
                out.extend(p.slots.iter().cloned());
            }
            out.extend(pass.lots.slots[pass_from..].iter().cloned());
            out
        };
    // A park on each green the roads go round that is painted green, changed and has none.
    let mut green_parks: BTreeSet<usize> = BTreeSet::new();
    for (gi, poly) in draft.greens.iter().enumerate() {
        let cells = poly_cells(poly, cols, rows);
        if !cells.iter().any(|&k| dirty[k] != 0) || !painted(&codes, &cells, UseKind::Green) {
            continue;
        }
        let bx = bounds_of(poly);
        let taken = draft
            .slots
            .iter()
            .chain(new_slots(&placers, &[], &pass).iter())
            .any(|s| {
                let r = plot_rect(t, s);
                r.x < bx.x + bx.w && bx.x < r.x + r.w && r.z < bx.z + bx.d && bx.z < r.z + r.d
            });
        if taken {
            continue;
        }
        let c = centroid(poly);
        let area = nearest_area(c);
        let Some(u) = public_lot(t, GREEN_LOTS[0], area) else {
            continue;
        };
        let mut placer = placer_on(content, t, &roads);
        let mut rand = stream(mix(seed, &["green", &num(gi as f64)]));
        lend(&mut pass, &mut placer);
        let left = placer.place(
            &[u],
            &[],
            std::slice::from_ref(poly),
            c,
            Some(area as f64),
            true,
            &mut rand,
        );
        lend(&mut pass, &mut placer);
        if left.is_empty() {
            green_parks.insert(area);
        }
        placers.push(placer);
    }
    // (The cells painted terraces and flats now, to be built, that the proposal had painted otherwise or not at all.)
    let mut fresh_rows = vec![0.0; areas.len()];
    {
        let was = base.map(|b| unpack_uses(&uses_of_draft(&b.plan)));
        for k in 0..mask.len() {
            if mask[k] == code(UseKind::Rows)
                && was.as_ref().is_none_or(|w| w[k] != code(UseKind::Rows))
            {
                fresh_rows[nearest_area(cell_mid(k, cols))] += 1.0;
            }
        }
    }
    // A farm shop by every farm of an area built again that has none within `FARM_SHOP_REACH` m.
    {
        let mut farm_rand = stream(mix(seed, &["farm shops"]));
        let mut placer = placer_on(content, t, &roads);
        let mid_of = |s: &PlotSlot| middle(&plot_rect(t, s));
        let farm_shop = |s: &PlotSlot| {
            s.kind == SlotKind::Shop
                && place_of_template(&s.template) == Some(PlaceWhat::Zone(ZoneKind::Farm))
        };
        for s in &draft.slots {
            let a = s.area.unwrap_or(0.0) as usize;
            if s.lot != Some(LotSize::Farm) || !(full || touched.contains(&(a as i64))) {
                continue;
            }
            let at = mid_of(s);
            let others = new_slots(&placers, &[&placer], &pass);
            if draft
                .slots
                .iter()
                .chain(others.iter())
                .any(|q| farm_shop(q) && dist(mid_of(q), at) <= FARM_SHOP_REACH)
            {
                continue;
            }
            let road = entry_of(&draft, t, s).road;
            if road < 0 {
                continue;
            }
            let near: Vec<Frontage> =
                frontage_of(&roads, Some(&[road as usize]), at, &mut farm_rand)
                    .into_iter()
                    .filter(|f| f.far < FARM_SHOP_REACH)
                    .collect();
            let Ok(mut u) = place_unit(
                t,
                PlaceWhat::Zone(ZoneKind::Farm),
                draft_area_size(&draft, a as f64),
                &mut farm_rand,
                false,
            ) else {
                continue;
            };
            u.area = Some(a as f64);
            u.name = format!("{} Shop", s.name);
            lend(&mut pass, &mut placer);
            place_named(
                &mut placer,
                &mut farm_rand,
                t,
                &roads,
                &[u],
                &near,
                &grid,
                UseKind::Shops,
                false,
            );
            lend(&mut pass, &mut placer);
        }
        placers.push(placer);
    }
    for a in 0..by_area.len() {
        if !wanted(a) {
            continue;
        }
        let fronts = by_area[a].clone();
        let mut rand = stream(mix(seed, &["lots", &areas[a].name]));
        let mut placer = placer_on(content, t, &roads);
        let lots: Vec<Frontage> = fronts.iter().filter(|f| corners(f)).cloned().collect();
        let along = |kind: UseKind, list: &[Frontage]| -> Vec<Frontage> {
            list.iter()
                .filter(|f| behind(f.road as usize, f.p, f.n, kind))
                .cloned()
                .collect()
        };
        let mut named = placer_on(content, t, &roads);
        let mut named_rand = stream(mix(seed, &["named", &areas[a].name]));
        let heart = heart_of(a);
        let near_heart = |list: Vec<Frontage>| {
            let mut l = list;
            l.sort_by(|x, y| {
                dist(x.p, heart)
                    .partial_cmp(&dist(y.p, heart))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            l
        };
        let place_size = draft_area_size(&draft, a as f64);
        let size = if a == 0 {
            SizeSpec {
                lots: 0.0,
                farms: Some([0.0, 0.0]),
                ..spec.town.clone()
            }
        } else {
            SizeSpec {
                box_: spec.hamlet.box_,
                lots: 0.0,
                scale: spec.hamlet.scale,
                extend: None,
                fill: None,
                places: Some(spec.hamlet.places),
                farms: Some([0.0, 0.0]),
                avenue: None,
                oneway: None,
            }
        };
        let mut has: Vec<String> = Vec::new();
        for s in draft
            .slots
            .iter()
            .chain(new_slots(&placers, &[&placer, &named], &pass).iter())
        {
            if s.area.unwrap_or(0.0) == a as f64
                && s.kind != SlotKind::House
                && !has.contains(&s.template)
            {
                has.push(s.template.clone());
            }
        }
        if green_parks.contains(&a) && !has.iter().any(|h| h == GREEN_LOTS[0]) {
            has.push(GREEN_LOTS[0].into());
        }
        let (shops, greens) = (along(UseKind::Shops, &lots), along(UseKind::Green, &lots));
        let mut all: Vec<Unplaced> = cleared
            .iter()
            .filter(|s| {
                s.area == Some(a as f64) && s.kind != SlotKind::House && s.kind != SlotKind::Outdoor
            })
            .filter_map(|s| public_lot(t, &s.template, a))
            .collect();
        let avoid: Vec<String> = if a == 0 {
            Vec::new()
        } else {
            vec!["market".into()]
        };
        all.extend(wanted_lots(
            content,
            t,
            &spec,
            &size,
            &mut rand,
            a == 0,
            &avoid,
        ));
        lend(&mut pass, &mut placer);
        for u in all {
            if u.kind == SlotKind::House || has.contains(&u.template) {
                continue;
            }
            let kind = if u.kind == SlotKind::Shop || u.template == "market" {
                UseKind::Shops
            } else {
                UseKind::Green
            };
            let one = Unplaced {
                area: Some(a as f64),
                ..u.clone()
            };
            if place_painted(
                &mut placer,
                &mut rand,
                t,
                &roads,
                &[one],
                if kind == UseKind::Shops {
                    &shops
                } else {
                    &greens
                },
                &grid,
                kind,
            ) > 0
            {
                has.push(u.template.clone());
            }
        }
        lend(&mut pass, &mut placer);
        // The civic places it lacks, in the generator's order, on the public frontage.
        let public_front = near_heart(along(UseKind::Public, &fronts));
        if !public_front.is_empty() {
            let mut civic_rand = stream(mix(seed, &["civic", &areas[a].name]));
            let mut with = draft.clone();
            with.slots
                .extend(new_slots(&placers, &[&placer, &named], &pass));
            let mut lacking: Vec<_> = civic_choices(&with, a as f64)
                .into_iter()
                .filter(|c| a == 0 || !civic_too_big(&CIVIC[c.index], TownSize::Hamlet))
                .collect();
            lacking.sort_by_key(|c| c.index);
            let civic: Vec<Unplaced> = lacking
                .iter()
                .filter_map(|c| {
                    place_unit(
                        t,
                        PlaceWhat::Civic(c.index),
                        place_size,
                        &mut civic_rand,
                        false,
                    )
                    .ok()
                })
                .map(|u| Unplaced {
                    area: Some(a as f64),
                    ..u
                })
                .collect();
            lend(&mut pass, &mut named);
            place_named(
                &mut named,
                &mut named_rand,
                t,
                &roads,
                &civic,
                &public_front,
                &grid,
                UseKind::Public,
                true,
            );
            lend(&mut pass, &mut named);
        }
        lend(&mut pass, &mut placer);
        // (Shops painted and no shop lot: one, the area's grocer, baker or café.)
        if !shops.is_empty() && !has.iter().any(|id| SHOP_LOTS.contains(&id.as_str())) {
            let pick = SHOP_LOTS[(rand() * SHOP_LOTS.len() as f64).floor() as usize];
            if let Some(u) = public_lot(t, pick, a) {
                place_painted(
                    &mut placer,
                    &mut rand,
                    t,
                    &roads,
                    &[u],
                    &shops,
                    &grid,
                    UseKind::Shops,
                );
            }
        }
        // (Each green stretch painted along a road with room for one more: a park or a playground.)
        for (st, sa) in &stretches {
            if *sa != a || st.kind != UseKind::Green {
                continue;
            }
            let pick = GREEN_LOTS[(rand() * GREEN_LOTS.len() as f64).floor() as usize];
            if let Some(u) = public_lot(t, pick, a) {
                let on: Vec<Frontage> = greens
                    .iter()
                    .filter(|f| {
                        f.road as usize == st.road
                            && f.side == st.side
                            && f.s >= st.s0
                            && f.s <= st.s1
                    })
                    .cloned()
                    .collect();
                place_painted(
                    &mut placer,
                    &mut rand,
                    t,
                    &roads,
                    &[u],
                    &on,
                    &grid,
                    UseKind::Green,
                );
            }
        }
        // Terraces: rows of terraced houses along the land painted terraces and flats (off the centre).
        let row_fronts: Vec<Frontage> = along(UseKind::Rows, &fronts)
            .into_iter()
            .filter(|f| !in_centre(&draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]))
            .collect();
        let row_spec = if spec.rows[1] >= 2.0 {
            spec.rows
        } else {
            [2.0, 4.0]
        };
        let standing = draft
            .slots
            .iter()
            .filter(|s| s.lot == Some(LotSize::Terrace) && s.area.unwrap_or(0.0) == a as f64)
            .count() as f64;
        let drawn = if a == 0 {
            spec.terraces[0] + (rand() * (spec.terraces[1] - spec.terraces[0] + 1.0)).floor()
        } else {
            0.0
        };
        let gone = cleared
            .iter()
            .filter(|s| s.lot == Some(LotSize::Terrace) && s.area == Some(a as f64))
            .count() as f64;
        let mut left = 0f64.max(drawn - standing).max(gone)
            + js::round((fresh_rows[a] * USE_CELL * USE_CELL * TERRACE_SHARE) / TERRACE_LOT);
        let mut k = 0;
        while k < 400 && left >= 2.0 && !row_fronts.is_empty() {
            let mut n = row_spec[0] + (rand() * (row_spec[1] - row_spec[0] + 1.0)).floor();
            n = n.min(left - if left - n == 1.0 { 1.0 } else { 0.0 });
            let units = terrace_units(t, n.max(2.0) as usize, a, &mut rand);
            if units.len() < 2 {
                break;
            }
            let mut laid: Vec<usize> = Vec::new();
            let mut m = units.len();
            while m >= 2 && laid.is_empty() {
                laid = row_along(&mut placer, t, &roads, &units[..m], &row_fronts, &grid);
                m -= 1;
            }
            if laid.is_empty() {
                break;
            }
            left -= laid.len() as f64;
            k += 1;
        }
        // Houses: one of the place's lot mix at a time while one fits, on the land painted homes.
        let homes: Vec<Frontage> = along(UseKind::Homes, &lots)
            .into_iter()
            .filter(|f| !in_centre(&draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]))
            .collect();
        let one = SizeSpec {
            lots: 1.0,
            places: Some([0.0, 0.0]),
            farms: Some([0.0, 0.0]),
            ..spec.town.clone()
        };
        let (mut k, mut missed) = (0, 0);
        while k < 600 && missed < HOUSE_MISSES && !homes.is_empty() {
            if missed > 0 && !room_along(&placer, &roads, &homes, &grid) {
                break;
            }
            let u: Vec<Unplaced> = wanted_lots(content, t, &spec, &one, &mut rand, false, &[])
                .into_iter()
                .map(|w| Unplaced {
                    area: Some(a as f64),
                    ..w
                })
                .collect();
            missed = if place_painted(
                &mut placer,
                &mut rand,
                t,
                &roads,
                &u,
                &homes,
                &grid,
                UseKind::Homes,
            ) > 0
            {
                0
            } else {
                missed + 1
            };
            k += 1;
        }
        lend(&mut pass, &mut placer);
        // The town's shops and work along its roads (the dense pass), on the land painted shops and work, before its
        // named places.
        for &r in &fronted_roads {
            let ra = roads[r].area.map_or_else(
                || {
                    let ls = lengths(&roads[r].points);
                    nearest_area(
                        point_at(&roads[r].points, ls[roads[r].points.len() - 1] / 2.0, &ls).p,
                    )
                },
                |x| x as usize,
            );
            if !built_along.contains(&r) || ra != a {
                continue;
            }
            let mut rr = stream(mix(seed, &["shop rows", &road_key(&roads[r])]));
            let only = |p: Pt| {
                if code_at(p[0], p[1]) == code(UseKind::Shops) {
                    kinds_at(p)
                } else {
                    None
                }
            };
            pass.rows_along(
                a,
                r,
                &[1, -1],
                &mut rr,
                None,
                &RowLimits {
                    kinds_at: Some(&only),
                    ..Default::default()
                },
            );
        }
        // Its named shops, cafés, restaurants, offices and workshops (`ZONE`), on the shops frontage nearest its heart.
        let shop_front = near_heart(along(UseKind::Shops, &fronts));
        if !shop_front.is_empty() {
            let mut zone_rand = stream(mix(seed, &["zone", &areas[a].name]));
            let zone_of = |s: &PlotSlot| -> Option<ZoneKind> {
                match (s.kind == SlotKind::Shop)
                    .then(|| place_of_template(&s.template))
                    .flatten()
                {
                    Some(PlaceWhat::Zone(z)) => Some(z),
                    _ => None,
                }
            };
            let standing: Vec<Option<ZoneKind>> = draft
                .slots
                .iter()
                .chain(new_slots(&placers, &[&placer, &named], &pass).iter())
                .filter(|s| s.area.unwrap_or(0.0) == a as f64)
                .map(zone_of)
                .collect();
            let mut of = |k: ZoneKind| -> Vec<Unplaced> {
                let [lo, hi] = if a == 0 {
                    zone(k).lots[place_size as usize]
                } else {
                    zone(k).around
                };
                let drawn = lo + (zone_rand() * (hi - lo + 1.0)).floor();
                let gone = cleared
                    .iter()
                    .filter(|s| s.area == Some(a as f64) && zone_of(s) == Some(k))
                    .count() as f64;
                let n =
                    (drawn - standing.iter().filter(|z| **z == Some(k)).count() as f64).max(gone);
                (0..n.max(0.0) as usize)
                    .filter_map(|_| {
                        place_unit(t, PlaceWhat::Zone(k), place_size, &mut zone_rand, a == 0).ok()
                    })
                    .map(|u| Unplaced {
                        area: Some(a as f64),
                        ..u
                    })
                    .collect()
            };
            let restaurants = of(ZoneKind::Restaurant);
            let shop_units = of(ZoneKind::Shop);
            let cafes = of(ZoneKind::Cafe);
            let offices = of(ZoneKind::Office);
            let workshops = of(ZoneKind::Workshop);
            let mut list = restaurants;
            let mixed: Vec<Unplaced> = shop_units.into_iter().chain(cafes).collect();
            list.extend(shuffled(&mixed, &mut zone_rand));
            list.extend(offices);
            list.extend(workshops);
            lend(&mut pass, &mut named);
            place_named(
                &mut named,
                &mut named_rand,
                t,
                &roads,
                &list,
                &shop_front,
                &grid,
                UseKind::Shops,
                false,
            );
            lend(&mut pass, &mut named);
        }
        placers.push(placer);
        placers.push(named);
    }
    // ---- the town's buildings, as the generator lays them (the dense pass) ----
    for &r in &fronted_roads {
        if !built_along.contains(&r) {
            continue;
        }
        let road = &roads[r];
        let a = road.area.map_or_else(
            || {
                let ls = lengths(&road.points);
                nearest_area(point_at(&road.points, ls[road.points.len() - 1] / 2.0, &ls).p)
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
    // The blocks filled in.
    let built_cells: Vec<Vec<usize>> = draft
        .slots
        .iter()
        .chain(new_slots(&placers, &[], &pass).iter())
        .map(|s| rect_cells(&plot_rect(t, s), cols, rows))
        .collect();
    let spots = infill_spots(&mask, cols, rows, &built_cells);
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
    // Each green with no frontage near a town or village with no outdoor spot on it, then each patch of green the lots
    // left with none on it: an outdoor spot, a trail to it from the area's streets.
    let mut land: Option<Cells> = None;
    let mut water: Option<Vec<u8>> = None;
    let mut trails: Vec<RoadPlan> = Vec::new();
    let mut names: Vec<String> = roads
        .iter()
        .map(|r| r.name.clone().unwrap_or_default())
        .collect();
    let reach = road_reach(&draft);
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
            .chain(new_slots(placers, &[], pass).iter())
            .flat_map(|s| rect_cells(&plot_rect(t, s), cols, rows))
            .collect()
    };
    struct Patch {
        cells: Vec<usize>,
        centre: Pt,
        area: usize,
        far: bool,
    }
    let mut patches: Vec<Patch> = green_spots(&draft)
        .into_iter()
        .map(|g| Patch {
            cells: g.cells,
            centre: g.centre,
            area: g.area,
            far: true,
        })
        .collect();
    {
        let mut taken = lot_cells(&placers, &pass);
        for g in &draft.greens {
            taken.extend(poly_cells(g, cols, rows));
        }
        for cells in green_patches(&mask, cols, rows, &taken) {
            if cells.len() < SPOT_LEAST || !cells.iter().any(|&k| reach[k] as f64 <= SPOT_NEAR) {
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
            .chain(new_slots(&placers, &[], &pass).iter())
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
        let mut placer = placer_on(content, t, &roads);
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
        lend(&mut pass, &mut placer);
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
        lend(&mut pass, &mut placer);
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
        others.extend(new_slots(&placers, &[], &pass));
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
    let first_new = draft.slots.len();
    let added: Vec<PlotSlot> = new_slots(&placers, &[], &pass)
        .into_iter()
        .enumerate()
        .map(|(k, s)| PlotSlot {
            index: (first_new + k) as f64,
            ..s
        })
        .collect();
    drop(pass);
    let mut all_roads = roads.clone();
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
    // ---- parking in each area changed; a village with too few lots goes with the nearest area ----
    let mut villages: Vec<usize> = made_villages.clone();
    villages.extend(
        touched
            .iter()
            .filter(|&&a| a > 0 && !made_villages.contains(&(a as usize)))
            .map(|&a| a as usize),
    );
    villages.sort();
    let touched_u: BTreeSet<usize> = touched
        .iter()
        .filter(|&&a| a >= 0)
        .map(|&a| a as usize)
        .collect();
    next = fold_small_villages(
        &parked_again(&next, t, content, &touched_u, seed),
        &villages,
        t,
    );
    // ---- the houses numbered along every street ----
    let every: Vec<i64> = (0..next.roads.len() as i64).collect();
    renumber(&next, t, &every)
}
