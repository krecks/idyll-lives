//! The lots of a layout, area by area as the generator lays them: the frontage, the parks on the greens, the farm
//! shops, and each area's places, terraces and houses.

use super::*;

impl Laying<'_> {
    /// The frontage, area by area: each road's frontage with land painted along it, nearest its area's heart first, and
    /// the roads with land painted along them.
    pub(in super::super) fn frontage_by_area(&mut self) {
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let mask = self.mask;
        let roads: &[RoadPlan] = &self.draft.roads;
        let areas = self.areas;
        let area_rects = self.area_rects;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
        let code_at = |x: f64, z: f64| code_in(mask, cols, rows, x, z);
        let fronted_roads: Vec<usize> = (0..roads.len()).filter(|&i| fronted(&roads[i])).collect();
        let town_fronts: Vec<usize> = fronted_roads
            .iter()
            .copied()
            .filter(|&r| roads[r].kind != Some(RoadKind::Country))
            .collect();
        let meets: HashMap<usize, Vec<f64>> = meets_of(roads, town_fronts.iter().copied());
        let lens: HashMap<usize, Vec<f64>> = fronted_roads
            .iter()
            .map(|&r| (r, lengths(&roads[r].points)))
            .collect();
        let mut by_area: Vec<Vec<Frontage>> = vec![Vec::new(); areas.len()];
        for f in frontage_of(roads, Some(&fronted_roads), [0.0, 0.0], &mut || 0.0) {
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
                let ls = &lens[&r];
                let mut s = 2.0;
                while s < ls[ls.len() - 1] {
                    let pa = point_at(&road.points, s, ls);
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
        self.fronted_roads = fronted_roads;
        self.town_fronts = town_fronts;
        self.meets = meets;
        self.lens = lens;
        self.by_area = by_area;
        self.built_along = built_along;
    }

    /// A park on each green the roads go round that is painted green, changed and has none.
    pub(in super::super) fn green_parks(&mut self) {
        let t = self.t;
        let content = self.content;
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let draft = self.draft;
        let roads: &[RoadPlan] = &self.draft.roads;
        let area_rects = self.area_rects;
        let codes = self.codes;
        let dirty = self.dirty;
        let pass_from = self.pass_from;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
        let Laying {
            ref mut pass,
            ref mut placers,
            ..
        } = *self;
        // A park on each green the roads go round that is painted green, changed and has none.
        let mut green_parks: BTreeSet<usize> = BTreeSet::new();
        for (gi, poly) in draft.greens.iter().enumerate() {
            let cells = poly_cells(poly, cols, rows);
            if !cells.iter().any(|&k| dirty[k] != 0) || !painted(codes, &cells, UseKind::Green) {
                continue;
            }
            let bx = bounds_of(poly);
            let taken = draft
                .slots
                .iter()
                .chain(new_slots(pass_from, placers, &[], pass).iter())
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
            let mut placer = placer_on(content, t, roads);
            let mut rand = stream(mix(seed, &["green", &num(gi as f64)]));
            lend(pass, &mut placer);
            let left = placer.place(
                &[u],
                &[],
                std::slice::from_ref(poly),
                c,
                Some(area as f64),
                true,
                &mut rand,
            );
            lend(pass, &mut placer);
            if left.is_empty() {
                green_parks.insert(area);
            }
            placers.push(placer);
        }
    }

    /// The cells painted terraces and flats now, to be built, that the proposal had painted otherwise or not at all.
    pub(in super::super) fn fresh_rows(&mut self) {
        let cols = self.cols;
        let base = self.base;
        let mask = self.mask;
        let areas = self.areas;
        let area_rects = self.area_rects;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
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
        self.fresh_rows = fresh_rows;
    }

    /// A farm shop by every farm of an area built again that has none within `FARM_SHOP_REACH` m.
    pub(in super::super) fn farm_shops(&mut self) {
        let t = self.t;
        let content = self.content;
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let full = self.full;
        let draft = self.draft;
        let mask = self.mask;
        let roads: &[RoadPlan] = &self.draft.roads;
        let touched = self.touched;
        let pass_from = self.pass_from;
        let grid = Grid {
            codes: mask,
            cols,
            rows,
        };
        let Laying {
            ref mut pass,
            ref mut placers,
            ..
        } = *self;
        // A farm shop by every farm of an area built again that has none within `FARM_SHOP_REACH` m.
        {
            let mut farm_rand = stream(mix(seed, &["farm shops"]));
            let mut placer = placer_on(content, t, roads);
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
                let others = new_slots(pass_from, placers, &[&placer], pass);
                if draft
                    .slots
                    .iter()
                    .chain(others.iter())
                    .any(|q| farm_shop(q) && dist(mid_of(q), at) <= FARM_SHOP_REACH)
                {
                    continue;
                }
                let road = entry_of(draft, t, s).road;
                if road < 0 {
                    continue;
                }
                let near: Vec<Frontage> =
                    frontage_of(roads, Some(&[road as usize]), at, &mut farm_rand)
                        .into_iter()
                        .filter(|f| f.far < FARM_SHOP_REACH)
                        .collect();
                let Ok(mut u) = place_unit(
                    t,
                    PlaceWhat::Zone(ZoneKind::Farm),
                    draft_area_size(draft, a as f64),
                    &mut farm_rand,
                    false,
                ) else {
                    continue;
                };
                u.area = Some(a as f64);
                u.name = format!("{} Shop", s.name);
                lend(pass, &mut placer);
                place_named(
                    &mut placer,
                    &mut farm_rand,
                    t,
                    roads,
                    &[u],
                    &near,
                    &grid,
                    UseKind::Shops,
                    false,
                );
                lend(pass, &mut placer);
            }
            placers.push(placer);
        }
    }

    /// The lots, area by area as the generator lays them: the places each area lacks, its terraces and houses, its
    /// shops and work, its named places.
    pub(in super::super) fn lots_by_area(&mut self) {
        let t = self.t;
        let content = self.content;
        let seed = self.seed;
        let cols = self.cols;
        let rows = self.rows;
        let full = self.full;
        let draft = self.draft;
        let mask = self.mask;
        let roads: &[RoadPlan] = &self.draft.roads;
        let areas = self.areas;
        let area_rects = self.area_rects;
        let stretches = self.stretches;
        let touched = self.touched;
        let cleared = self.cleared;
        let pass_from = self.pass_from;
        let nearest_area = |p: Pt| nearest_in(area_rects, p);
        let code_at = |x: f64, z: f64| code_in(mask, cols, rows, x, z);
        let grid = Grid {
            codes: mask,
            cols,
            rows,
        };
        let behind = |r: usize, p: Pt, n: Pt, kind: UseKind| {
            let half = roads[r].width / 2.0;
            PROBES
                .iter()
                .any(|&b| code_at(p[0] + n[0] * (half + b), p[1] + n[1] * (half + b)) == code(kind))
        };
        let kinds_at = |p: Pt| buildings(code_at(p[0], p[1]));
        let Laying {
            ref mut pass,
            ref mut placers,
            ref green_parks,
            ref by_area,
            ref spec,
            ref fresh_rows,
            ref fronted_roads,
            ref built_along,
            ref meets,
            ref lens,
            ref town_fronts,
            ..
        } = *self;
        let off_corners = corners_of(roads, town_fronts, CORNER, meets);
        let corners = |f: &Frontage| {
            let r = f.road as usize;
            if roads[r].kind == Some(RoadKind::Country) {
                straight_around(&roads[r].points, f.s, BEND, BEND_MOST, &lens[&r])
            } else {
                off_corners(f)
            }
        };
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
        for a in 0..by_area.len() {
            if !wanted(a) {
                continue;
            }
            let fronts = by_area[a].clone();
            let mut rand = stream(mix(seed, &["lots", &areas[a].name]));
            let mut placer = placer_on(content, t, roads);
            let lots: Vec<Frontage> = fronts.iter().filter(|f| corners(f)).cloned().collect();
            let along = |kind: UseKind, list: &[Frontage]| -> Vec<Frontage> {
                list.iter()
                    .filter(|f| behind(f.road as usize, f.p, f.n, kind))
                    .cloned()
                    .collect()
            };
            let mut named = placer_on(content, t, roads);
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
            let place_size = draft_area_size(draft, a as f64);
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
                .chain(new_slots(pass_from, placers, &[&placer, &named], pass).iter())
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
                    s.area == Some(a as f64)
                        && s.kind != SlotKind::House
                        && s.kind != SlotKind::Outdoor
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
                spec,
                &size,
                &mut rand,
                a == 0,
                &avoid,
            ));
            lend(pass, &mut placer);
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
                    roads,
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
            lend(pass, &mut placer);
            // The civic places it lacks, in the generator's order, on the public frontage.
            let public_front = near_heart(along(UseKind::Public, &fronts));
            if !public_front.is_empty() {
                let mut civic_rand = stream(mix(seed, &["civic", &areas[a].name]));
                let mut with = draft.clone();
                with.slots
                    .extend(new_slots(pass_from, placers, &[&placer, &named], pass));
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
                lend(pass, &mut named);
                place_named(
                    &mut named,
                    &mut named_rand,
                    t,
                    roads,
                    &civic,
                    &public_front,
                    &grid,
                    UseKind::Public,
                    true,
                );
                lend(pass, &mut named);
            }
            lend(pass, &mut placer);
            // (Shops painted and no shop lot: one, the area's grocer, baker or café.)
            if !shops.is_empty() && !has.iter().any(|id| SHOP_LOTS.contains(&id.as_str())) {
                let pick = SHOP_LOTS[(rand() * SHOP_LOTS.len() as f64).floor() as usize];
                if let Some(u) = public_lot(t, pick, a) {
                    place_painted(
                        &mut placer,
                        &mut rand,
                        t,
                        roads,
                        &[u],
                        &shops,
                        &grid,
                        UseKind::Shops,
                    );
                }
            }
            // (Each green stretch painted along a road with room for one more: a park or a playground.)
            for (st, sa) in stretches {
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
                        roads,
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
                .filter(|f| !in_centre(draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]))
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
                    laid = row_along(&mut placer, t, roads, &units[..m], &row_fronts, &grid);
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
                .filter(|f| !in_centre(draft, [f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0]))
                .collect();
            let one = SizeSpec {
                lots: 1.0,
                places: Some([0.0, 0.0]),
                farms: Some([0.0, 0.0]),
                ..spec.town.clone()
            };
            let (mut k, mut missed) = (0, 0);
            while k < 600 && missed < HOUSE_MISSES && !homes.is_empty() {
                if missed > 0 && !room_along(&placer, roads, &homes, &grid) {
                    break;
                }
                let u: Vec<Unplaced> = wanted_lots(content, t, spec, &one, &mut rand, false, &[])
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
                    roads,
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
            lend(pass, &mut placer);
            // The town's shops and work along its roads (the dense pass), on the land painted shops and work, before its
            // named places.
            for &r in fronted_roads {
                let ra = roads[r].area.map_or_else(
                    || {
                        let ls = &lens[&r];
                        nearest_area(
                            point_at(&roads[r].points, ls[roads[r].points.len() - 1] / 2.0, ls).p,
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
                    .chain(new_slots(pass_from, placers, &[&placer, &named], pass).iter())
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
                    let n = (drawn - standing.iter().filter(|z| **z == Some(k)).count() as f64)
                        .max(gone);
                    (0..n.max(0.0) as usize)
                        .filter_map(|_| {
                            place_unit(t, PlaceWhat::Zone(k), place_size, &mut zone_rand, a == 0)
                                .ok()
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
                lend(pass, &mut named);
                place_named(
                    &mut named,
                    &mut named_rand,
                    t,
                    roads,
                    &list,
                    &shop_front,
                    &grid,
                    UseKind::Shops,
                    false,
                );
                lend(pass, &mut named);
            }
            placers.push(placer);
            placers.push(named);
        }
    }
}
