//! The lots: the ground they are laid on, then each area's, the public parking, the farms and the named places.

use super::*;

mod outdoors;
mod parking;

use parking::{park_big_places, park_by};

/// The lots' ground: one over the world, each area's along its own roads. No road leaves the world but by an end out of
/// it; a town's or a city's one-way pairs round its dense middle, before any lot; the centre chosen.
pub(super) fn ground_for_lots(dr: &mut Draft) {
    let spec = dr.spec;
    let (w, d) = (dr.w, dr.d);
    let (wu, du) = (w as usize, d as usize);
    let main_spec = &dr.main_spec;
    let plans = &dr.plans;
    let water_mask = &dr.water_mask;
    let land = &dr.land;
    let failed = &mut dr.failed;
    let mut world_roads = std::mem::take(&mut dr.world_roads);
    // No road out over the world's edge but by an end out of it.
    for r in &world_roads {
        let off: Vec<bool> = r
            .points
            .iter()
            .map(|&[x, z]| x < 0.0 || z < 0.0 || x > w || z > d)
            .collect();
        let bad = match (off.iter().position(|&o| !o), off.iter().rposition(|&o| !o)) {
            (Some(f), Some(l)) => {
                (f > 0 && r.ends[0] != RoadEnd::Out)
                    || (l < off.len() - 1 && r.ends[1] != RoadEnd::Out)
                    || off[f..l].contains(&true)
            }
            _ => true,
        };
        if bad {
            failed.push(format!(
                "{} runs out over the edge of the world",
                r.name.as_deref().unwrap_or("a road")
            ));
        }
    }
    let all_greens: Vec<Vec<Pt>> = plans.iter().flat_map(|p| p.greens.clone()).collect();
    let block_mask = if spec.classic {
        water_mask.clone()
    } else {
        grown(water_mask, wu, du, SHORE_GAP)
    };
    let ground_on = |on: &[RoadPlan]| {
        let mut g = Ground::new(wu, du, on, &all_greens);
        g.block(&block_mask);
        g
    };
    let too_steep = |x: f64, z: f64| !spec.classic && land.slope(land.cell(x, z)) > PLACE_STEEP;
    // A town's or a city's one-way pairs, round its dense middle, before any lot.
    let mut high: Option<Centre> = None;
    if let Some(most) = main_spec.oneway {
        let mut g0 = ground_on(&world_roads);
        high = choose_centre(
            &world_roads,
            &plans[0].roads,
            plans[0].centre,
            &mut g0,
            0.0,
            &too_steep,
        );
        let middle = match &high {
            Some(h) => {
                let pts = &world_roads[h.road as usize].points;
                point_at(pts, (h.s0 + h.s1) / 2.0, &lengths(pts)).p
            }
            None => plans[0].centre,
        };
        let own: Vec<usize> = plans[0]
            .roads
            .iter()
            .copied()
            .filter(|&i| !plans[0].ports.iter().any(|p| p.road == i))
            .collect();
        world_roads = one_way_pairs(&world_roads, &own, middle, most).0;
    }
    let mut ground = ground_on(&world_roads);
    // (On the street the one-way pairs were laid round; else, a pair's widened roads joining it having left it too
    // short, as if there were none.)
    let centre = high
        .as_ref()
        .and_then(|h| {
            choose_centre(
                &world_roads,
                &[h.road as usize],
                plans[0].centre,
                &mut ground,
                0.0,
                &too_steep,
            )
        })
        .or_else(|| {
            choose_centre(
                &world_roads,
                &plans[0].roads,
                plans[0].centre,
                &mut ground,
                0.0,
                &too_steep,
            )
        });
    dr.world_roads = world_roads;
    dr.all_greens = all_greens;
    dr.ground = Some(ground);
    dr.centre = centre;
}

/// Whether frontage `f` is in the centre's outline, a little in front of it.
fn in_centre(c: &Option<Centre>, f: &Frontage) -> bool {
    c.as_ref()
        .is_some_and(|c| inside(&c.poly, f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0))
}

/// How big a town area `a` is: the main town's by the spec, the others' by their place.
pub(super) fn civic_size(spec: &WorldSpec, a: usize) -> TownSize {
    if a == 0 {
        spec.civic
    } else {
        area_size(spec.civic, a as f64)
    }
}

/// Whether the land round `p` is gentle enough for a lot (always, in a classic world).
fn gentle(spec: &WorldSpec, land: &Cells, p: Pt) -> bool {
    if spec.classic {
        return true;
    }
    let mut dz = -SPILL_LOOK;
    while dz <= SPILL_LOOK {
        let mut dx = -SPILL_LOOK;
        while dx <= SPILL_LOOK {
            if land.slope(land.cell(p[0] + dx, p[1] + dz)) > PLACE_STEEP {
                return false;
            }
            dx += CELL;
        }
        dz += CELL;
    }
    true
}

/// What the lots' step of the world holds while the lots go down: the dense pass (which has the lots and their
/// ground), the car parks so far, and what each part leaves for the next. The roads are `base_roads` as the lots see
/// them (the world's own roads are named and given their trails after).
pub(super) struct Lots<'b> {
    content: &'b Content,
    t: &'b Templates,
    spec: &'b WorldSpec,
    base_roads: &'b [RoadPlan],
    dp: DensePass<'b>,
    names: Vec<Option<String>>,
    fronts: HashMap<usize, Vec<Frontage>>,
    left: Vec<(Unplaced, usize)>,
    all_roads: Vec<usize>,
    area_roads: Vec<usize>,
    meets: HashMap<usize, Vec<f64>>,
    parks: Vec<CarParkLaid>,
    road_lens: Vec<Vec<f64>>,
    heart0: Option<Pt>,
    parked_up_to: usize,
    place_stream: Mulberry32,
    ways_country: Vec<usize>,
    later: Vec<Later>,
    taken_names: Vec<String>,
    farm_middles: Vec<Pt>,
    trails: Vec<RoadPlan>,
    pads: BTreeMap<u32, f64>,
    orchards: Vec<Rect>,
}

impl<'b> Lots<'b> {
    /// The pass over `base_roads`, with `centres` the town's high street, on the ground `ground_for_lots` laid.
    pub(super) fn new<'a: 'b>(
        dr: &mut Draft<'a>,
        base_roads: &'b [RoadPlan],
        centres_for_dense: &'b [Centre],
    ) -> Self {
        let (content, t, spec, town_seed) = (dr.content, dr.t, dr.spec, dr.town_seed);
        let plans = &dr.plans;
        let centre = &dr.centre;
        let ground = dr.ground.take().expect("the lots' ground is laid");
        let lots = LotPlacer::new(content, t, ground, base_roads, spec.gaps, true);
        let names: Vec<Option<String>> = base_roads.iter().map(|r| r.name.clone()).collect();
        let fronts: HashMap<usize, Vec<Frontage>> = HashMap::new();
        let left: Vec<(Unplaced, usize)> = Vec::new();
        let all_roads: Vec<usize> = (0..base_roads.len())
            .filter(|&i| base_roads[i].kind != Some(RoadKind::Trail))
            .collect();
        let area_roads: Vec<usize> = plans.iter().flat_map(|p| p.roads.clone()).collect();
        let meets = meets_of(base_roads, all_roads.iter().chain(&area_roads).copied());
        let area_list: Vec<DenseArea> = plans
            .iter()
            .map(|p| DenseArea {
                name: p.name.clone(),
                rect: p.rect.clone(),
                centre: p.centre,
                roads: p.roads.clone(),
            })
            .collect();
        let dp = DensePass::new(DenseInput {
            content,
            t,
            roads: base_roads,
            areas: area_list,
            lots,
            centres: centres_for_dense,
            density: spec.density,
            civic: spec.civic,
        });
        let road_lens: Vec<Vec<f64>> = base_roads.iter().map(|r| lengths(&r.points)).collect();
        let heart0: Option<Pt> = centre.as_ref().map(|c| match &c.square {
            Some(sq) => centroid(sq),
            None => {
                point_at(
                    &base_roads[c.road as usize].points,
                    (c.s0 + c.s1) / 2.0,
                    &road_lens[c.road as usize],
                )
                .p
            }
        });
        let place_stream = mulberry32(xor_seed(town_seed, PLACES));
        let ways_country: Vec<usize> = (0..base_roads.len())
            .filter(|&i| {
                base_roads[i].kind == Some(RoadKind::Country) && base_roads[i].bridge.is_none()
            })
            .collect();
        Lots {
            content,
            t,
            spec,
            base_roads,
            dp,
            names,
            fronts,
            left,
            all_roads,
            area_roads,
            meets,
            parks: Vec::new(),
            road_lens,
            heart0,
            parked_up_to: 0,
            place_stream,
            ways_country,
            later: Vec::new(),
            taken_names: Vec::new(),
            farm_middles: Vec::new(),
            trails: Vec::new(),
            pads: BTreeMap::new(),
            orchards: Vec::new(),
        }
    }

    /// Each area's lots: the main town's public places round its middle, its terraces, its houses; a hamlet's parking
    /// and its lots; each area's streets named. The named places left to go down once every home has found room are
    /// kept for `homeless_places`.
    pub(super) fn lots_per_area(&mut self, dr: &mut Draft) {
        let (content, t, spec) = (self.content, self.t, self.spec);
        let Lots {
            base_roads,
            dp,
            parks,
            names,
            fronts,
            left,
            later,
            taken_names,
            place_stream,
            ways_country,
            road_lens,
            heart0,
            all_roads,
            area_roads,
            meets,
            parked_up_to,
            ..
        } = self;
        let heart0 = *heart0;
        let (land, plans, road_names, centre) = (&dr.land, &dr.plans, &dr.road_names, &dr.centre);
        let dense_on = !spec.classic;
        let off_corners = corners_with(base_roads, &road_lens[..], area_roads, CORNER, meets);
        let off_all = corners_with(base_roads, &road_lens[..], all_roads, CORNER, meets);
        let near_corners = corners_with(base_roads, &road_lens[..], all_roads, NEAR_CORNER, meets);
        let mut dense = || dr.dense_stream.next();
        let mut rand = || dr.world_rand.borrow_mut().next();
        let centre_flats_stream = &mut dr.centre_flats_stream;
        let mut place_rand = || place_stream.next();
        let gentle_by = |p: Pt| gentle(spec, land, p);
        let straight_at = |f: &Frontage| {
            straight(
                &base_roads[f.road as usize].points,
                f.s,
                &road_lens[f.road as usize],
            )
        };
        for (a, plan) in plans.iter().enumerate() {
            let plan = plan.clone();
            if a == 0 {
                let wanted = wanted_lots(content, t, spec, &plan.spec, &mut rand, true, &[]);
                let all = frontage_of(base_roads, Some(&plan.roads), plan.centre, &mut rand);
                // The main town: its public places round its middle; then its terraces off the high street; then its houses.
                let homes: Vec<Frontage> = all
                    .iter()
                    .filter(|f| !in_centre(centre, f))
                    .cloned()
                    .collect();
                let (places, houses): (Vec<Unplaced>, Vec<Unplaced>) =
                    wanted.into_iter().partition(|u| u.kind != SlotKind::House);
                let off_centre: Vec<Frontage> = all
                    .iter()
                    .filter(|f| off_corners(f) && !in_centre(centre, f))
                    .cloned()
                    .collect();
                for u in dp.lots.place(
                    &places,
                    &off_centre,
                    &plan.greens,
                    plan.centre,
                    Some(0.0),
                    true,
                    &mut rand,
                ) {
                    left.push((u, a));
                }
                let heart = heart0.unwrap_or(plan.centre);
                let near = frontage_of(base_roads, Some(&plan.roads), heart, &mut place_rand);
                let street: Vec<Frontage> = match &centre {
                    Some(c) => near
                        .iter()
                        .filter(|f| f.road == c.road && f.s >= c.s0 && f.s <= c.s1)
                        .cloned()
                        .collect(),
                    None => near.clone(),
                };
                let in_the_centre: Vec<Frontage> = near
                    .iter()
                    .filter(|f| in_centre(centre, f))
                    .cloned()
                    .collect();
                if dense_on {
                    let most = match spec.civic {
                        TownSize::Hamlet => 1,
                        TownSize::Village => 2,
                        TownSize::Town => 3,
                        TownSize::City => 4,
                    };
                    dp.centre_flats(&mut || centre_flats_stream.next(), most, 0);
                }
                let named = named_lots(
                    t,
                    &mut dp.lots,
                    base_roads,
                    a,
                    spec.civic,
                    true,
                    &near,
                    &street,
                    &mut place_rand,
                );
                let others: Vec<Unplaced> = named
                    .into_iter()
                    .filter(|u| put_place(&mut dp.lots, t, base_roads, u, &in_the_centre).is_none())
                    .collect();
                park_big_places(
                    t,
                    spec.classic,
                    base_roads,
                    &off_all,
                    dp,
                    parks,
                    parked_up_to,
                    &mut dense,
                );
                let out: Vec<Frontage> =
                    frontage_of(base_roads, Some(ways_country), plan.centre, &mut dense)
                        .into_iter()
                        .filter(|f| {
                            off_rect(&plan.rect, f.p) < TERRACE_SPILL
                                && straight_at(f)
                                && gentle_by(f.p)
                        })
                        .collect();
                terrace_rows(
                    t,
                    &mut dp.lots,
                    &[&homes, &out],
                    spec.terraces,
                    spec.rows,
                    &mut dense,
                );
                let inner = (INNER * pmath::hypot(plan.rect.w, plan.rect.d)) / 2.0;
                if dense_on {
                    dp.lay(&mut dense, Some(&[0]), Some(&|_, p| dist(p, heart) < inner));
                }
                let home_fronts: Vec<Frontage> =
                    homes.iter().filter(|f| off_corners(f)).cloned().collect();
                for u in dp.lots.place(
                    &houses,
                    &home_fronts,
                    &[],
                    plan.centre,
                    Some(0.0),
                    true,
                    &mut rand,
                ) {
                    left.push((u, a));
                }
                fronts.insert(a, home_fronts);
                later.push((Some(others), near, a));
            } else {
                // A hamlet: its parking kept by its middle before its lots go down, then its lots along its own roads.
                if !spec.classic {
                    let by = frontage_of(base_roads, Some(&plan.roads), plan.centre, &mut dense);
                    if !park_by(
                        base_roads,
                        &off_all,
                        dp,
                        parks,
                        &by,
                        [1, 2],
                        a as f64,
                        Also::default(),
                    ) {
                        let none = Drives::new(Vec::new());
                        parks.extend(verge_parking(
                            base_roads,
                            &mut dp.lots.ground,
                            &by,
                            1,
                            a as f64,
                            &near_corners,
                            Some(&none),
                            LOOSE_BEND,
                            None,
                        ));
                    }
                }
                let (laid_fronts, laid_left) = hamlet_lots(
                    content,
                    t,
                    spec,
                    &plan,
                    a,
                    &mut dp.lots,
                    base_roads,
                    &off_corners,
                    &mut rand,
                );
                later.push((
                    None,
                    frontage_of(base_roads, Some(&plan.roads), plan.centre, &mut place_rand),
                    a,
                ));
                fronts.insert(a, laid_fronts);
                for u in laid_left {
                    left.push((u, a));
                }
            }
            let taken: Vec<String> = taken_names
                .iter()
                .chain(road_names.iter())
                .cloned()
                .collect();
            let mut streets = street_names(
                content,
                &spec.names,
                &mut rand,
                plan.roads.len(),
                &taken,
                Some(&plan.name),
            );
            // (An avenue named as one.)
            for (k, &r) in plan.roads.iter().enumerate() {
                if base_roads[r].kind == Some(RoadKind::Avenue) {
                    let now = streets.clone();
                    streets[k] = avenue_name(&streets[k], &|n| {
                        taken_names.iter().any(|x| x == n)
                            || road_names.iter().any(|x| x == n)
                            || now.iter().any(|x| x == n)
                    });
                }
            }
            taken_names.extend(streets.iter().cloned());
            for (k, &r) in plan.roads.iter().enumerate() {
                names[r] = Some(streets[k].clone());
            }
        }
    }

    /// Houses with no room in their own area go to the nearest other that has room (homes, not shops), else along a
    /// country road.
    pub(super) fn spill_homes(&mut self, dr: &mut Draft) {
        let spec = self.spec;
        let left = std::mem::take(&mut self.left);
        let Lots {
            base_roads,
            dp,
            fronts,
            ways_country,
            road_lens,
            all_roads,
            meets,
            ..
        } = self;
        let (land, plans) = (&dr.land, &dr.plans);
        let off_all = corners_with(base_roads, &road_lens[..], all_roads, CORNER, meets);
        let mut rand = || dr.world_rand.borrow_mut().next();
        let straight_at = |f: &Frontage| {
            straight(
                &base_roads[f.road as usize].points,
                f.s,
                &road_lens[f.road as usize],
            )
        };
        let gentle_by = |p: Pt| gentle(spec, land, p);
        // Houses with no room in their own area go to the nearest other that has room (homes, not shops).
        let mut country: Option<Vec<Frontage>> = None;
        for (u, from) in &left {
            let mut others: Vec<usize> = (0..plans.len())
                .filter(|&a| a != *from && u.kind == SlotKind::House)
                .collect();
            others.sort_by(|&x, &y| {
                by_num(
                    dist(plans[x].centre, plans[*from].centre),
                    dist(plans[y].centre, plans[*from].centre),
                )
            });
            let mut placed_here = false;
            for a in others {
                if dp
                    .lots
                    .place(
                        std::slice::from_ref(u),
                        &fronts[&a],
                        &[],
                        plans[a].centre,
                        Some(a as f64),
                        true,
                        &mut rand,
                    )
                    .is_empty()
                {
                    placed_here = true;
                    break;
                }
            }
            if placed_here {
                continue;
            }
            // Else along a country road, near its own area's end of it (off the junctions along them).
            let country = country.get_or_insert_with(|| {
                frontage_of(base_roads, Some(ways_country), plans[0].centre, &mut rand)
                    .into_iter()
                    .filter(|f| straight_at(f) && gentle_by(f.p) && off_all(f))
                    .collect()
            });
            let c = plans[*from].centre;
            let mut near: Vec<Frontage> = country
                .iter()
                .filter(|f| off_rect(&plans[*from].rect, f.p) < SPILL)
                .cloned()
                .collect();
            near.sort_by(|x, y| by_num(dist(x.p, c), dist(y.p, c)));
            if u.kind == SlotKind::House
                && dp
                    .lots
                    .place(
                        std::slice::from_ref(u),
                        &near,
                        &[],
                        c,
                        Some(*from as f64),
                        true,
                        &mut rand,
                    )
                    .is_empty()
            {
                continue;
            }
            dp.lots.dropped.push(Dropped {
                name: u.name.clone(),
                kind: u.kind,
                lot: u.lot,
                place: None,
            });
        }
    }

    /// A farmstead along the country roads by every so many, with their middles kept for the farmland.
    pub(super) fn farmsteads(&mut self, dr: &mut Draft) {
        let (content, t, spec) = (self.content, self.t, self.spec);
        let Lots {
            base_roads,
            dp,
            farm_middles,
            ..
        } = self;
        let (land, plans) = (&dr.land, &dr.plans);
        let mut rand = || dr.world_rand.borrow_mut().next();
        let farm_words: Vec<String> = content
            .names
            .worlds
            .as_ref()
            .and_then(|w| w.get("farm"))
            .map(|f| f.start.clone())
            .unwrap_or_else(|| vec!["Meadow".into(), "Barley".into(), "Clover".into()]);
        let steepest = if spec.classic { STEEP } else { PLACE_STEEP };
        let farmsteads = along_country_roads(
            t,
            &mut dp.lots,
            plans,
            base_roads,
            land,
            spec.farm_every,
            &mut rand,
            steepest,
            &farm_words,
        );
        // (Their middles now: the lots may be numbered again, and a pathless one left out, before the farmland is drawn.)
        *farm_middles = farmsteads
            .iter()
            .map(|&k| {
                let r = plot_rect(t, &dp.lots.slots[k]);
                [r.x + r.w / 2.0, r.z + r.d / 2.0]
            })
            .collect();
    }

    /// The named places that did not go down before the homes, on what the homes leave; then a farm shop by every farm.
    pub(super) fn homeless_places(&mut self, dr: &mut Draft) {
        let (t, spec) = (self.t, self.spec);
        let later = std::mem::take(&mut self.later);
        let Lots {
            base_roads,
            dp,
            parks,
            place_stream,
            ways_country,
            road_lens,
            all_roads,
            meets,
            parked_up_to,
            ..
        } = self;
        let (land, plans) = (&dr.land, &dr.plans);
        let off_all = corners_with(base_roads, &road_lens[..], all_roads, CORNER, meets);
        let mut dense = || dr.dense_stream.next();
        let mut place_rand = || place_stream.next();
        let straight_at = |f: &Frontage| {
            straight(
                &base_roads[f.road as usize].points,
                f.s,
                &road_lens[f.road as usize],
            )
        };
        let gentle_by = |p: Pt| gentle(spec, land, p);
        // The named places that did not go down before the homes, on what the homes leave; then a farm shop by every farm.
        let mut homeless: Vec<Unplaced> = Vec::new();
        for (units, near, a) in &later {
            let rest = match units {
                Some(u) => u.clone(),
                None => named_lots(
                    t,
                    &mut dp.lots,
                    base_roads,
                    *a,
                    area_size(spec.civic, *a as f64),
                    false,
                    near,
                    near,
                    &mut place_rand,
                ),
            };
            for u in rest {
                if put_place(&mut dp.lots, t, base_roads, &u, near).is_some() {
                    continue;
                }
                // (Worked out again for each: `spillOf(a)()` draws a new list every time.)
                let spill: Vec<Frontage> = frontage_of(
                    base_roads,
                    Some(ways_country),
                    plans[*a].centre,
                    &mut place_rand,
                )
                .into_iter()
                .filter(|f| {
                    off_rect(&plans[*a].rect, f.p) < TERRACE_SPILL
                        && straight_at(f)
                        && gentle_by(f.p)
                })
                .collect();
                if put_place(&mut dp.lots, t, base_roads, &u, &spill).is_some() {
                    continue;
                }
                // (A civic place is its own area's.)
                if matches!(place_of_template(&u.template), Some(PlaceWhat::Civic(_))) {
                    dp.lots.dropped.push(Dropped {
                        name: u.name.clone(),
                        kind: u.kind,
                        lot: u.lot,
                        place: Some(true),
                    });
                } else {
                    homeless.push(u);
                }
            }
        }
        for u in homeless {
            let area = u.area.unwrap_or(0.0) as usize;
            let from = plans[area].centre;
            let mut others: Vec<&Later> = later.iter().filter(|l| l.2 != area).collect();
            others.sort_by(|x, y| {
                by_num(dist(plans[x.2].centre, from), dist(plans[y.2].centre, from))
            });
            let done = others.iter().any(|o| {
                let v = Unplaced {
                    area: Some(o.2 as f64),
                    ..u.clone()
                };
                put_place(&mut dp.lots, t, base_roads, &v, &o.1).is_some()
            });
            if !done {
                dp.lots.dropped.push(Dropped {
                    name: u.name.clone(),
                    kind: u.kind,
                    lot: u.lot,
                    place: Some(true),
                });
            }
        }
        let size_of = |a: usize| civic_size(spec, a);
        farm_shops(t, &mut dp.lots, base_roads, &size_of, &mut place_rand);
        park_big_places(
            t,
            spec.classic,
            base_roads,
            &off_all,
            dp,
            parks,
            parked_up_to,
            &mut dense,
        );
    }
}
