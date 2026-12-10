//! The world's zones (water, hills, fields, meadow, woods, orchards), a shaped land graded under what is built, and the
//! draft all of it makes.

use super::*;

/// Zones: the woods the town clears, the hills, the farmland round each area and farmstead, the meadow, each as an
/// outline of the cells it covers.
pub(super) fn land_cover(dr: &mut Draft) {
    let (t, spec) = (dr.t, dr.spec);
    let (gw, gd, n_cells, nseed, valley) = (dr.gw, dr.gd, dr.n_cells, dr.nseed, dr.valley);
    let land = &dr.land;
    let (plans, slots, orchards, world_roads, farm_middles, area_block, car_parks, water_polys) = (
        &dr.plans,
        &dr.slots,
        &dr.orchards,
        &dr.world_roads,
        &dr.farm_middles,
        &dr.area_block,
        &dr.car_parks,
        &dr.water_polys,
    );
    let rect_of = |s: &PlotSlot| plot_rect(t, s);
    let clear_around = |mask: &mut [u8], r: &Rect, grow: f64| {
        let mut z = ((r.z - grow) / CELL).floor();
        while z <= ((r.z + r.d + grow) / CELL).floor() {
            let mut x = ((r.x - grow) / CELL).floor();
            while x <= ((r.x + r.w + grow) / CELL).floor() {
                if x >= 0.0 && z >= 0.0 && x < gw as f64 && z < gd as f64 {
                    mask[z as usize * gw + x as usize] = 0;
                }
                x += 1.0;
            }
            z += 1.0;
        }
    };
    let mut woods = land.woods.clone();
    // (Where the town clears the woods, for a shaped land's cover.)
    let mut wild = vec![1u8; n_cells];
    let mut clear_woods = |r: &Rect, grow: f64| {
        clear_around(&mut woods, r, grow);
        clear_around(&mut wild, r, grow);
    };
    for (a, plan) in plans.iter().enumerate() {
        if spec.wild_boxes.is_none() || (a == 0 && spec.wild_boxes == Some(WildBoxes::Hamlets)) {
            clear_woods(&plan.rect, 10.0);
        }
    }
    for s in slots {
        clear_woods(&rect_of(s), 4.0);
    }
    for r in orchards {
        clear_woods(r, 4.0);
    }
    // (A motorway's and a ramp's kept land wider: its embankment, no trees on it.)
    for road in world_roads {
        for i in (0..road.points.len()).step_by(3) {
            clear_woods(
                &rect(road.points[i][0], road.points[i][1], 0.0, 0.0),
                road.width / 2.0 + f64::max(3.0, keep_of(road.kind, road.width)),
            );
        }
    }
    let hc = hill_cut(land, valley);
    let mut hills = vec![0u8; n_cells];
    let mut meadow = vec![0u8; n_cells];
    let mut fields = vec![0u8; n_cells];
    // Farmland: round each area's box (as far as `spec.fields` past it) and each farmstead.
    let reach = spec.fields.unwrap_or(0.0);
    let near_farmland = |p: Pt| {
        plans.iter().any(|a| off_rect(&a.rect, p) < reach)
            || farm_middles.iter().any(|&m| dist(m, p) < reach * 1.1)
    };
    let has_fields = spec.fields.is_some_and(|f| f != 0.0 && !f.is_nan());
    for i in 0..n_cells {
        if land.water[i] != 0 {
            continue;
        }
        let [x, z] = land.centre(i);
        if land.height[i] > hc {
            hills[i] = 1;
        }
        if woods[i] == 0
            && area_block[i] == 0
            && fbm(x / 70.0, z / 70.0, nseed + 11.0, 3, 0.0) > spec.meadow_cut.unwrap_or(0.58)
        {
            meadow[i] = 1;
        }
        if has_fields
            && woods[i] == 0
            && area_block[i] == 0
            && meadow[i] == 0
            && near_farmland([x, z])
            && fbm(x / 110.0, z / 110.0, nseed + 13.0, 3, 0.0) > spec.fields_cut
        {
            fields[i] = 1;
        }
    }
    for plan in plans {
        clear_around(&mut hills, &plan.rect, 0.0);
    }
    for road in world_roads {
        for i in (0..road.points.len()).step_by(3) {
            let at = rect(road.points[i][0], road.points[i][1], 0.0, 0.0);
            let keep = keep_of(road.kind, road.width);
            clear_around(&mut fields, &at, road.width / 2.0 + f64::max(2.0, keep));
            clear_around(&mut meadow, &at, road.width / 2.0 + f64::max(1.0, keep));
        }
    }
    for r in slots
        .iter()
        .map(rect_of)
        .chain(orchards.iter().cloned())
        .chain(car_parks.iter().map(|p| bounds_of(&p.poly)))
    {
        clear_around(&mut fields, &r, 2.0);
        clear_around(&mut meadow, &r, 2.0);
    }
    let zone_of = |kind: WorldZoneKind, mask: &[u8], least: f64| -> Vec<WorldZone> {
        outlines(mask, gw, gd, least, CELL, f64::INFINITY)
            .into_iter()
            .map(|poly| WorldZone { kind, poly })
            .collect()
    };
    let mut zones: Vec<WorldZone> = water_polys
        .iter()
        .map(|poly| WorldZone {
            kind: WorldZoneKind::Water,
            poly: poly.clone(),
        })
        .collect();
    zones.extend(zone_of(WorldZoneKind::Hill, &hills, 12.0));
    zones.extend(zone_of(WorldZoneKind::Fields, &fields, 10.0));
    zones.extend(zone_of(WorldZoneKind::Meadow, &meadow, 6.0));
    zones.extend(zone_of(WorldZoneKind::Woods, &woods, 8.0));
    zones.extend(orchards.iter().map(|r| WorldZone {
        kind: WorldZoneKind::Orchard,
        poly: vec![
            [r.x, r.z],
            [r.x + r.w, r.z],
            [r.x + r.w, r.z + r.d],
            [r.x, r.z + r.d],
        ],
    }));
    dr.zones = zones;
    dr.wild = wild;
    dr.fields = fields;
}

/// A shaped land: graded and cleared under what is built, the town's farmland on it, its water and cover the zones.
pub(super) fn shaped_land(dr: &mut Draft) {
    let (t, shaped) = (dr.t, dr.shaped);
    let (w, d) = (dr.w, dr.d);
    let land = &dr.land;
    let (slots, orchards, world_roads, area_block, kept_water, wild, fields) = (
        &dr.slots,
        &dr.orchards,
        &dr.world_roads,
        &dr.area_block,
        &dr.kept_water,
        &dr.wild,
        &dr.fields,
    );
    let mut zones = std::mem::take(&mut dr.zones);
    let rect_of = |s: &PlotSlot| plot_rect(t, s);
    let mut laid_land: Option<Land> = None;
    if let Some(s) = shaped {
        let built = BuiltLand {
            width: w,
            depth: d,
            plots: slots
                .iter()
                .map(rect_of)
                .chain(orchards.iter().cloned())
                .map(|r| [r.x, r.z, r.w, r.d])
                .collect(),
            roads: world_roads.clone(),
        };
        let laid = settle_town(s, &built, &mut |out| {
            town_cover(out, land, wild, fields, area_block)
        });
        let own: Vec<WorldZone> = if kept_water.is_empty() {
            land_zones(&laid, true, true)
        } else {
            let mut own: Vec<WorldZone> = kept_water
                .iter()
                .map(|poly| WorldZone {
                    kind: WorldZoneKind::Water,
                    poly: poly.clone(),
                })
                .collect();
            own.extend(land_zones(&laid, false, true));
            own
        };
        let order = [
            WorldZoneKind::Water,
            WorldZoneKind::Hill,
            WorldZoneKind::Fields,
            WorldZoneKind::Meadow,
            WorldZoneKind::Woods,
            WorldZoneKind::Orchard,
        ];
        zones = order
            .iter()
            .flat_map(|&kind| {
                let from = if kind == WorldZoneKind::Hill || kind == WorldZoneKind::Orchard {
                    &zones
                } else {
                    &own
                };
                from.iter()
                    .filter(|z| z.kind == kind)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect();
        laid_land = Some(laid);
    }
    dr.zones = zones;
    dr.laid_land = laid_land;
}

/// The world's draft: its areas, landscape, relief and heights, its roads cut to it with each bridge's deck over its
/// water.
pub(super) fn draft_of(dr: Draft) -> NeighbourhoodDraft {
    let Draft {
        step,
        t,
        spec,
        seed,
        shaped,
        lay,
        plan,
        tagline,
        w,
        d,
        land,
        massif,
        water_side: water_side_,
        ox,
        oz,
        reachable,
        unreached,
        no_motorway,
        missing,
        failed,
        world_roads,
        plans,
        slots,
        dropped,
        parking,
        car_parks,
        pads,
        places,
        zones,
        laid_land,
        centre,
        all_greens,
        water_mask,
        main_spec,
        main_name,
        world_rand,
        ..
    } = dr;
    let bx = main_spec.box_;
    let mut rand = || world_rand.borrow_mut().next();
    let rect_of = |s: &PlotSlot| plot_rect(t, s);
    let areas: Vec<TownArea> = plans
        .iter()
        .map(|p| TownArea {
            name: p.name.clone(),
            kind: AreaKind::Hamlet,
            x: p.rect.x,
            z: p.rect.z,
            w: p.rect.w,
            d: p.rect.d,
        })
        .collect();
    // (The landscape round the world: its sea or lake is in the zones now. A place's from its own stream.)
    let mut look_stream = mulberry32(xor_seed(seed, LOOK));
    let mut landscape = if spec.classic {
        spec.landscape(&mut rand, w, d, Some(water_side_))
    } else {
        spec.landscape(&mut || look_stream.next(), w, d, Some(water_side_))
    };
    landscape.water = None;
    if !spec.classic && massif != 0.0 && !massif.is_nan() {
        landscape.mountains = Some(js::round(massif));
    }
    let slot_rects: Vec<Rect> = slots.iter().map(rect_of).collect();
    let relief = (!spec.classic).then(|| relief_of(&land, &slot_rects, shaped.map(|_| 0.0)));
    let signed =
        (!spec.classic && shaped.is_none()).then(|| heights_of(&land, &slot_rects, &world_roads));
    // The roads cut to the world; each bridge's and causeway's deck over its water, and the water walked without the decks.
    let mut filed = crop_roads(&world_roads, 0.0, 0.0, w, d);
    let mut walk_water = water_mask.clone();
    for r in &mut filed {
        let Some(bridge) = r.bridge else { continue };
        match r.bridges.as_ref().filter(|b| !b.is_empty()) {
            Some(more) => {
                for span in std::iter::once(bridge).chain(more.iter().copied()) {
                    deck_tiles(r, span, w, d, |tile| walk_water[tile] = 0);
                }
            }
            None => r.bridge = Some(deck_of(r, &water_mask, &mut walk_water, w, d)),
        }
    }
    step(WorldStep::Homes);
    let villages_left = (reachable && missing > 0.0).then_some(VillagesLeft {
        left: missing,
        homes: missing * spec.hamlet.lots[0],
    });
    NeighbourhoodDraft {
        name: main_name,
        size: None,
        width: w,
        depth: d,
        slots,
        roads: filed,
        greens: all_greens
            .iter()
            .map(|g| g.iter().map(|&[x, z]| [round2(x), round2(z)]).collect())
            .collect(),
        households: Vec::new(),
        shells: None,
        residents_most: None,
        seed: Some(seed),
        world: Some(WorldInfo {
            kind: spec.kind.clone(),
            size: Some(WorldSize::Big),
            tagline,
            landscape,
            options: spec.options.clone(),
            town_seed: lay.town_seed.filter(|&s| s != seed),
            shaped: shaped.filter(|s| s.edited).map(|_| true),
        }),
        diagnostics: Some(Diagnostics {
            dropped,
            roads: (!failed.is_empty()).then_some(failed),
            villages: villages_left,
            pieces: (!unreached.is_empty()).then_some(unreached),
            slopes: None,
            motorway: (!no_motorway.is_empty()).then_some(no_motorway),
        }),
        open: Some(OpenWorldDraft {
            areas,
            zones,
            water: rle(&walk_water),
            pads,
            parking,
            car_parks: (!car_parks.is_empty()).then_some(car_parks),
            places: Some(places),
            centre: centre.as_ref().map(|c| {
                vec![CentreOutline {
                    area: c.area,
                    poly: c.poly.clone(),
                    square: c.square.clone(),
                }]
            }),
            high_streets: centre.as_ref().map(|c| vec![c.clone()]),
            squares: centre.as_ref().map(|c| c.square.iter().cloned().collect()),
            relief,
            heights: signed,
            land: laid_land,
            plan: plan.cloned(),
            site: shaped.map(|_| [ox + bx.w / 2.0, oz + bx.d / 2.0]),
            gentle: None,
            uses: None,
        }),
    }
}
