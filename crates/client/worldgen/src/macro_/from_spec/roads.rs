//! The roads: the motorway's course and the villages, the country roads, the motorway laid, the ponds.

use super::*;

/// Whether (`x`, `z`) is water on the motorway's raster of the world (`w` × `d` m, a tile per metre).
fn wet_on(water: &[u8], w: f64, d: f64, x: f64, z: f64) -> bool {
    x >= 0.0 && z >= 0.0 && x < w && z < d && water[(z.floor() * w + x.floor()) as usize] == 1
}

/// The motorway's course: edge to edge past the main town, where it fits, before the villages; then the villages (as
/// the motorway leaves room for them), and the motorway's junction with them.
pub(super) fn motorway_and_villages(dr: &mut Draft) {
    let (content, spec, shaped, lay) = (dr.content, dr.spec, dr.shaped, dr.lay);
    let (w, d, gw, gd, valley, reachable, hamlets, main_centre) = (
        dr.w,
        dr.d,
        dr.gw,
        dr.gd,
        dr.valley,
        dr.reachable,
        dr.hamlets,
        dr.main_centre,
    );
    let (town_seed, kept, plan) = (dr.town_seed, dr.kept, dr.plan);
    let lake = dr.lake;
    let step = &mut *dr.step;
    let main_spec = &dr.main_spec;
    let plan_river = &dr.plan_river;
    let dry = dr.dry_owned.as_ref();
    let river = dr.river_owned.as_ref();
    let coast = &dr.coast;
    let wet1m = &dr.wet1m;
    let land = &dr.land;
    let laying = &mut dr.laying;
    let failed = &dr.failed;
    let links = &mut dr.links;
    let linked = &mut dr.linked;
    let unreached = &mut dr.unreached;
    let mut rand = || dr.world_rand.borrow_mut().next();
    let g = Gen {
        content,
        spec,
        land,
        valley,
        reachable,
        river,
        lake,
        main_centre,
        candidates: std::mem::take(&mut dr.candidates),
        crossings: dr.crossings.clone(),
        dry,
        w,
        d,
        site_fits: RefCell::new(HashMap::new()),
        planes: RefCell::new(HashMap::new()),
    };

    let (wu, du) = (w as usize, d as usize);
    let motor_water: Vec<u8> = match shaped {
        Some(s) => match (&plan_river, plan.and_then(|p| p.coast.as_ref())) {
            (Some(r), _) if kept => rasterize(std::slice::from_ref(&r.poly), wu, du),
            (_, Some(c)) if kept => rasterize(&[island_sea(c, w, d)], wu, du),
            _ => wet1m.clone().unwrap_or_else(|| wet_tiles(s, wu, du)),
        },
        None => match river {
            Some(r) => rasterize(std::slice::from_ref(&r.poly), wu, du),
            None if !coast.is_empty() => rasterize(&[island_sea(coast, w, d)], wu, du),
            None => rasterize(
                &outlines(&land.water, gw, gd, 2.0, CELL, f64::INFINITY),
                wu,
                du,
            ),
        },
    };
    let motor_wet = |x: f64, z: f64| wet_on(&motor_water, w, d, x, z);
    let shaped_height = |x: f64, z: f64| shaped.map_or(0.0, |s| land_height_at(s, x, z));
    let height: Option<&dyn Fn(f64, f64) -> f64> = if shaped.is_some() {
        Some(&shaped_height)
    } else {
        None
    };
    let failed_before = failed.len();
    let route: Result<MotorwayRoute, String> = match &lay.no_motorway {
        Some(note) => Err(note.clone()),
        None => {
            let areas: Vec<Area> = laying
                .plans
                .iter()
                .map(|a| Area {
                    rect: a.rect.clone(),
                    centre: a.centre,
                })
                .collect();
            let region = linked_region(dry, linked);
            let room = |clear: &dyn Fn(&Rect) -> bool| -> f64 {
                if hamlets == 0 {
                    return 0.0;
                }
                let mut fork = dr.world_rand.borrow().fork();
                g.villages_from(
                    &laying.plans,
                    0,
                    hamlets,
                    Some(clear),
                    region.as_deref(),
                    &mut || fork.next(),
                )
                .len() as f64
            };
            route_motorway(&MotorwaySite {
                land,
                height,
                areas: &areas,
                roads: &laying.roads,
                wet: &motor_wet,
                seed: town_seed,
                room: Some(&room),
                skip: lay.motorway_skip,
            })
        }
    };
    let (mut motorway, no_motorway) = match route {
        Ok(m) => (Some(m), String::new()),
        Err(why) => (None, why),
    };
    let off_route_fn = motorway.as_ref().map(|m| {
        let (middle, gates) = (m.middle.clone(), m.gates.clone());
        move |r: &Rect| clear_of_motorway(&middle, &gates, r)
    });
    let off_route: Option<&dyn Fn(&Rect) -> bool> =
        off_route_fn.as_ref().map(|f| f as &dyn Fn(&Rect) -> bool);

    let placed = match &wet1m {
        Some(wet) if spec.hamlets[1] > 0.0 => village_per_piece(
            &g, laying, &mut rand, wet, links, linked, unreached, off_route,
        ),
        _ => 0,
    };
    {
        let region = linked_region(dry, linked);
        let target = if dry.is_some() {
            hamlets.max(placed)
        } else {
            hamlets
        };
        for put in g.villages_from(
            &laying.plans,
            placed,
            target,
            off_route,
            region.as_deref(),
            &mut rand,
        ) {
            put_hamlet(laying, &put.hamlet, put.x, put.z, put.swap);
        }
    }
    // Fewer hamlets than the world has at least: their houses go to the others (the main town first).
    let missing = spec.hamlets[0] - (laying.plans.len() as f64 - 1.0);
    if missing > 0.0 {
        laying.plans[0].spec.lots = main_spec.lots + missing * spec.hamlet.lots[0];
    }
    step(WorldStep::Land);
    if let Some(m) = &motorway {
        let site_areas: Vec<Area> = laying
            .plans
            .iter()
            .map(|a| Area {
                rect: a.rect.clone(),
                centre: a.centre,
            })
            .collect();
        let site = MotorwaySite {
            land,
            height,
            areas: &site_areas,
            roads: &laying.roads,
            wet: &motor_wet,
            seed: town_seed,
            room: None,
            skip: lay.motorway_skip,
        };
        motorway = Some(with_villages(m, &site));
    }
    drop(g);
    dr.motor_water = motor_water;
    dr.motorway = motorway;
    dr.no_motorway = no_motorway;
    dr.failed_before = failed_before;
    dr.missing = missing;
}

/// Country roads: between the areas (a tree of them and one more for a loop), and out; then the motorway laid, raised
/// over the roads under it, its junction a half-diamond on the nearest the town. Some(world): the world was laid again
/// on another course of the motorway, and that is the answer.
pub(super) fn country_roads(dr: &mut Draft) -> Result<Option<NeighbourhoodDraft>, String> {
    let (content, t, spec, seed, name, shaped, lay) = (
        dr.content, dr.t, dr.spec, dr.seed, dr.name, dr.shaped, dr.lay,
    );
    let (w, d, n_cells, main_centre, failed_before) =
        (dr.w, dr.d, dr.n_cells, dr.main_centre, dr.failed_before);
    let step = &mut *dr.step;
    let dry = dr.dry_owned.as_ref();
    let river = dr.river_owned.as_ref();
    let land = &dr.land;
    let motorway = &dr.motorway;
    let motor_water = &dr.motor_water;
    let causeways = &dr.causeways;
    let laying = &mut dr.laying;
    let failed = &mut dr.failed;
    let mut rand = || dr.world_rand.borrow_mut().next();
    let motor_wet = |x: f64, z: f64| wet_on(motor_water, w, d, x, z);
    let shaped_height = |x: f64, z: f64| shaped.map_or(0.0, |s| land_height_at(s, x, z));
    let height: Option<&dyn Fn(f64, f64) -> f64> = if shaped.is_some() {
        Some(&shaped_height)
    } else {
        None
    };
    let rects: Vec<Rect> = laying.plans.iter().map(|p| p.rect.clone()).collect();
    let router = CountryRouter::new(
        land,
        &rects,
        &laying.roads,
        RouterSpec {
            classic: spec.classic,
            climb: spec.climb,
        },
        Some(
            motorway
                .as_ref()
                .map_or_else(|| vec![0u8; n_cells], |m| m.blocked.clone()),
        ),
    );
    let mut ways = Ways::new(
        land,
        router,
        spec,
        std::mem::take(&mut laying.roads),
        std::mem::take(&mut laying.plans),
        river,
        std::mem::take(&mut dr.crossings),
        dry,
        std::mem::take(&mut dr.links),
    );
    ways.failed = std::mem::take(failed);
    ways.connect_areas();
    ways.ways_out_of_world(&mut rand, causeways);
    ways.ports_on();
    ways.more_bridges();
    if let Some(m) = &motorway {
        // (Country roads that found no way round it, where on the next course or without it they would have: the
        // world laid again so. Not for those that found none before its course was chosen.)
        let relay = !ways.failed.is_empty();
        let mut other: Option<NeighbourhoodDraft> = None;
        let course_note = "No motorway: the country roads would find no way round it.";
        if ways.failed.len() > failed_before {
            let again = generate_from_spec(
                content,
                t,
                spec,
                seed,
                name,
                step,
                shaped,
                Some(&next_course(lay, course_note)),
            )?;
            if again
                .diagnostics
                .as_ref()
                .and_then(|d| d.roads.as_ref())
                .map_or(0, |r| r.len())
                < ways.failed.len()
            {
                return Ok(Some(again));
            }
            other = Some(again);
        }
        // (The land its course was judged on, the roads under it judged on it too.)
        let route_height =
            |x: f64, z: f64| height.map_or_else(|| land.height_at(x, z), |h| h(x, z));
        let mut laid = ways.finish_motorway(m, &motor_wet, main_centre, &route_height);
        // (No road under it with room for its ramps: one from the town under it at its junction's gate, then on.)
        if laid.is_none() && ways.junction_link(m, main_centre) {
            laid = ways.finish_motorway(m, &motor_wet, main_centre, &route_height);
        }
        let Some(laid) = laid else {
            // (Nowhere for it: the world laid again on the next course, else without it.)
            if relay {
                return match other {
                    Some(o) => Ok(Some(o)),
                    None => generate_from_spec(
                        content,
                        t,
                        spec,
                        seed,
                        name,
                        step,
                        shaped,
                        Some(&next_course(lay, course_note)),
                    )
                    .map(Some),
                };
            }
            let note = "No motorway: no road under it with room for its junction.";
            return generate_from_spec(
                content,
                t,
                spec,
                seed,
                name,
                step,
                shaped,
                Some(&next_course(lay, note)),
            )
            .map(Some);
        };
        for (r, list) in laid.under {
            let road = &mut ways.roads[r];
            let mut crosses = road.crosses.clone().unwrap_or_default();
            crosses.extend(list.into_iter().map(|(road, s)| RoadCrossing {
                road: road as f64,
                s,
            }));
            road.crosses = Some(crosses);
        }
        ways.roads.extend(laid.roads);
    }
    ways.ends_of_ports();
    let finished = ways.finish();
    dr.world_roads = finished.roads;
    dr.plans = finished.plans;
    dr.failed = finished.failed;
    dr.road_names = finished.road_names;
    dr.area_block = finished.area_block;
    Ok(None)
}

/// Ponds, out in the countryside; the roads are done.
pub(super) fn ponds(dr: &mut Draft) {
    let (spec, shaped, w, d, n_cells, nseed) =
        (dr.spec, dr.shaped, dr.w, dr.d, dr.n_cells, dr.nseed);
    let step = &mut *dr.step;
    let plans = &dr.plans;
    let world_roads = &dr.world_roads;
    let land = &mut dr.land;
    let mut rand = || dr.world_rand.borrow_mut().next();
    // Ponds, out in the countryside.
    if spec.water == WaterKind::Ponds {
        // (A fixed number draws nothing.)
        let ponds = if spec.ponds[0] == spec.ponds[1] {
            spec.ponds[0]
        } else {
            between(&mut rand, spec.ponds)
        };
        let (mut n, mut tries) = (0.0, 0);
        while n < ponds && tries < 200 {
            tries += 1;
            let r = range(&mut rand, 14.0, 24.0);
            let c: Pt = [
                range(&mut rand, 60.0, w - 60.0),
                range(&mut rand, 60.0, d - 60.0),
            ];
            if plans.iter().any(|a| {
                c[0] > a.rect.x - 50.0 - r
                    && c[0] < a.rect.x + a.rect.w + 50.0 + r
                    && c[1] > a.rect.z - 50.0 - r
                    && c[1] < a.rect.z + a.rect.d + 50.0 + r
            }) {
                continue;
            }
            if plans
                .iter()
                .fold(f64::INFINITY, |m, a| m.min(dist(a.centre, c)))
                > 200.0
            {
                continue;
            }
            if world_roads.iter().any(|road| {
                crate::roads::nearest(&road.points, c[0], c[1], None).dist
                    < r * 1.4 + road.width / 2.0 + 6.0
            }) {
                continue;
            }
            if shaped.is_none() {
                for i in 0..n_cells {
                    let [x, z] = land.centre(i);
                    if dist([x, z], c)
                        < r * (0.85 + fbm(x / 20.0, z / 20.0, nseed + 8.0 + n, 2, 0.0) * 0.5)
                    {
                        land.water[i] = 1;
                    }
                }
            }
            n += 1.0;
        }
    }

    step(WorldStep::Roads);
}

#[cfg(test)]
mod tests {
    use super::wet_on;

    #[test]
    fn wet_on_reads_the_raster_and_stops_at_the_world_edge() {
        // 2 × 2 m, a tile per metre: only the tile at x 1, z 0 is water.
        let water = [0, 1, 0, 0];
        assert!(wet_on(&water, 2.0, 2.0, 1.5, 0.2));
        assert!(!wet_on(&water, 2.0, 2.0, 0.5, 0.5));
        assert!(!wet_on(&water, 2.0, 2.0, 2.0, 0.5));
        assert!(!wet_on(&water, 2.0, 2.0, -0.1, 0.5));
    }
}
