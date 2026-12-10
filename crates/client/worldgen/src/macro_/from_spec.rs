//! The big world laid out from a spec and a seed.

use super::*;

/// A big world laid out from `spec` and `seed` (the same spec and seed always give the same world). `step`: told as
/// each part of it is done. Err: no dry land holds the town.
#[allow(clippy::too_many_arguments)]
pub fn generate_from_spec(
    content: &Content,
    t: &Templates,
    spec: &WorldSpec,
    seed: f64,
    name: Option<&str>,
    step: &mut dyn FnMut(WorldStep),
    shaped: Option<&Land>,
    lay: Option<&LayOptions>,
) -> Result<NeighbourhoodDraft, String> {
    // A place's town is always laid on a land: planned and seeded bare here if it was given none.
    if !spec.classic && shaped.is_none() {
        let bare = bare_draft(content, spec, seed);
        let open = bare.open.expect("a bare land's draft is open");
        let lay = LayOptions {
            plan: open.plan.clone(),
            water_kept: true,
            ..lay.cloned().unwrap_or_default()
        };
        return generate_from_spec(
            content,
            t,
            spec,
            seed,
            name,
            step,
            open.land.as_ref(),
            Some(&lay),
        );
    }
    let empty = LayOptions::default();
    let lay = lay.unwrap_or(&empty);
    let plan = lay.plan.as_ref();
    let kept = plan.is_some() && lay.water_kept;
    let town_seed = lay.town_seed.unwrap_or(seed);
    let world_rand = RefCell::new(forkable(town_seed));
    let mut rand = || world_rand.borrow_mut().next();
    let rolled_name = world_name(content, &spec.names, &mut rand);
    let tagline = world_tagline(content, spec, &mut rand);
    let rolled_w = js::round(range(&mut rand, spec.world[0], spec.world[1]) / 64.0) * 64.0;
    let (w, d) = match shaped {
        Some(s) => (s.cols * LAND_CELL, s.rows * LAND_CELL),
        None => (rolled_w, rolled_w),
    };
    let mut land = match shaped {
        Some(s) => cells8(s),
        None => Cells::new(w, d),
    };
    let (gw, gd) = (land.gw, land.gd);
    let n_cells = gw * gd;
    let nseed = (seed % 100000.0) + 17.0;
    let mut failed: Vec<String> = Vec::new();

    // ---- the land: hills (a valley between the massif's mountains), woods ----
    let valley = spec.massif.is_some();
    let massif = spec.massif.map_or(0.0, |m| {
        let mut r = mulberry32(xor_seed(seed, MASSIF));
        range(&mut || r.next(), m[0], m[1])
    });
    if shaped.is_none() {
        for i in 0..n_cells {
            let [x, z] = land.centre(i);
            let mut h = fbm(x / 230.0, z / 230.0, nseed, 4, 0.0) * spec.hills * 2.0;
            if valley && spec.classic {
                h += massif
                    * pmath::pow(
                        clamp01(((z - valley_z(x, d, nseed)).abs() - MASSIF_FLAT) / MASSIF_RISE),
                        1.4,
                    );
            }
            land.height[i] = h as f32;
        }
    }
    let dry_owned = (shaped.is_some() && !kept).then(|| dry_pieces(gw, gd, &land.water));
    let dry = dry_owned.as_ref();
    let plan_river = match plan {
        Some(p) if kept => p.river.map(|r| River::of(r, w, (p.seed % 100000.0) + 17.0)),
        _ => None,
    };
    let site_at: Option<Pt> = plan.map(|p| lay.site.unwrap_or(p.site));
    let can_raise = valley && !spec.classic && shaped.is_none();
    let raise = |land: &mut Cells, m: &dyn Fn(f64, f64) -> f64| {
        if !can_raise {
            return;
        }
        for i in 0..n_cells {
            let [x, z] = land.centre(i);
            let v = massif
                * pmath::pow(clamp01(m(x, z)), 1.4)
                * (MASSIF_NEAR + (1.0 - MASSIF_NEAR) * clamp01(z / (0.6 * d)));
            add_height(land, i, v);
        }
    };

    // ---- the main town: its roads first (which side its water is on), then where it goes ----
    let main_spec = spec.town.clone();
    let shape = spec.shape.lay(
        &mut rand,
        main_spec.box_,
        main_spec.scale,
        main_spec.avenue.unwrap_or(false),
    );
    let joined = settle_roads(
        &join_up(&mut rand, &shape, &main_spec, BIG_COURTS),
        main_spec.box_,
    );
    let facing: Option<WaterSide> = match (plan, site_at) {
        (Some(p), Some(at)) => Some(if lay.site.is_some() {
            side_of(p, at, plan_river.as_ref(), d)
        } else {
            water_side(p.side)
        }),
        _ => None,
    };
    let layout = {
        let mut l = shape.clone();
        l.roads = joined;
        match (facing, shape.water) {
            (Some(f), Some(sw)) if sw != f => mirrored(&l, main_spec.box_),
            _ => l,
        }
    };
    let main_roads = layout.roads.clone();
    let bx = main_spec.box_;
    let water_side_: WaterSide = match facing.or(layout.water) {
        Some(s) => s,
        None if rand() < 0.5 => WaterSide::Zmin,
        None => WaterSide::Zmax,
    };
    let zmax = water_side_ == WaterSide::Zmax;

    // The sea along one edge, a lake in the middle; the mountains (a place's) inland of them, else either side of the valley.
    if spec.water == WaterKind::Sea {
        let deep = range(&mut rand, 120.0, 160.0);
        if shaped.is_none() {
            for i in 0..n_cells {
                let [x, z] = land.centre(i);
                let s = shore_of(x, deep, nseed);
                if if zmax { z > d - s } else { z < s } {
                    land.water[i] = 1;
                }
            }
        }
        raise(&mut land, &|x, z| {
            let s = shore_of(x, deep, nseed);
            ((if zmax { d - s - z } else { z - s }) - 160.0) / MASSIF_RISE
        });
    }
    let mut lake: Pt = [w / 2.0 + range(&mut rand, -50.0, 50.0), 0.0];
    lake[1] = d / 2.0 + range(&mut rand, -40.0, 40.0);
    if spec.water == WaterKind::Lake {
        let mut rx = range(&mut rand, 150.0, 185.0);
        let mut rz = range(&mut rand, 95.0, 120.0);
        if !spec.classic {
            rx *= f64::min(1.0, w / LAKE_WORLD);
            rz *= f64::min(1.0, w / LAKE_WORLD);
            let room = EDGE / 2.0 + bx.d + 4.0 + rz * 1.4;
            lake[1] = if water_side_ == WaterSide::Zmin {
                lake[1].min(d - room)
            } else {
                lake[1].max(room)
            };
        }
        if shaped.is_none() {
            for i in 0..n_cells {
                let [x, z] = land.centre(i);
                if lake_wet(x, z, lake, rx, rz, nseed) {
                    land.water[i] = 1;
                }
            }
        }
        let at = lake;
        raise(&mut land, &|x, z| lake_rise(x, z, at, rx, rz));
    }
    if let Some(l) = plan.and_then(|p| p.lake) {
        lake = [l.x, l.z];
    }
    let mut coast: Vec<Pt> = Vec::new();
    if spec.water == WaterKind::Island {
        coast = coast_of(w, d, nseed);
        if shaped.is_none() {
            for i in 0..n_cells {
                let [x, z] = land.centre(i);
                if !inside(&coast, x, z) {
                    land.water[i] = 1;
                }
            }
        }
        raise(&mut land, &|x, z| island_rise(x, z, w, d));
    }
    if spec.water == WaterKind::Ponds {
        raise(&mut land, &|x, z| {
            ((z - valley_z(x, d, nseed)).abs() - MASSIF_FLAT) / MASSIF_RISE
        });
    }

    // Where the main town's box goes.
    let mut ox = js::round(w / 2.0 - bx.w / 2.0 + range(&mut rand, -0.08, 0.08) * w);
    let mut oz = js::round(d / 2.0 - bx.d / 2.0 + range(&mut rand, -0.08, 0.08) * d);
    if let Some(at) = site_at {
        ox = js::round(at[0] - bx.w / 2.0);
        oz = js::round(at[1] - bx.d / 2.0);
    }
    ox = EDGE.max((w - EDGE - bx.w).min(ox));
    let room = EDGE / 2.0 + bx.d + 40.0;
    let river_owned: Option<River> = if spec.water != WaterKind::River {
        None
    } else if shaped.is_some() {
        plan_river.clone()
    } else {
        let mut rr = mulberry32(xor_seed(seed, RIVER));
        let middle = if zmax { [room, d] } else { [0.0, d - room] };
        Some(River::of(
            land::river_drawn(&mut || rr.next(), d, middle, [ox, ox + bx.w]),
            w,
            nseed,
        ))
    };
    let river = river_owned.as_ref();
    if let Some(r) = river {
        if shaped.is_none() {
            for i in 0..n_cells {
                let [x, z] = land.centre(i);
                if (z - r.z(x)).abs() < r.half(x) + CELL / 2.0 {
                    land.water[i] = 1;
                }
            }
        }
        raise(&mut land, &|x, z| {
            ((z - r.z(x)).abs() - RIVER_FLAT) / MASSIF_RISE
        });
    }
    let by_water = matches!(
        spec.water,
        WaterKind::Sea | WaterKind::Lake | WaterKind::River | WaterKind::Island
    );
    let no_room = || {
        format!(
            "There is no dry land big enough for the town: it needs {} × {} m in one piece.",
            js::number_to_string(bx.w),
            js::number_to_string(bx.d)
        )
    };
    if let Some(at) = site_at {
        if by_water {
            let dir = if zmax { 1.0 } else { -1.0 };
            let from = 0.0_f64.max((d - 1.0).min(at[1]));
            let shore = shore_at(&land, ox, ox + bx.w, dir, from);
            if shore.is_finite() && (shore - from).abs() <= SNAP_REACH {
                oz = js::round(if dir > 0.0 {
                    shore - 4.0 - bx.d
                } else {
                    shore + 4.0
                });
            }
        }
        oz = (EDGE / 2.0).max((d - EDGE / 2.0 - bx.d).min(oz));
        let bounds: Bounds = [EDGE, EDGE / 2.0, w - EDGE - bx.w, d - EDGE / 2.0 - bx.d];
        let want = rect(ox, oz, bx.w, bx.d);
        let found = match dry {
            Some(dp) => {
                let under = dp.of([ox + bx.w / 2.0, oz + bx.d / 2.0]);
                (if under >= 0 {
                    dp.nearest(under, &want, &bounds, None)
                } else {
                    None
                })
                .or_else(|| dp.nearest_any(&want, &bounds, None, None).map(|(p, _)| p))
            }
            None => DryLand::of(&land).nearest(&want, bounds, 0.0),
        };
        let Some(at) = found else {
            return Err(if dry.is_some() {
                no_room()
            } else {
                "There is no dry land big enough for the town.".into()
            });
        };
        [ox, oz] = at;
    } else if let Some(dp) = dry {
        let want = rect(ox, oz, bx.w, bx.d);
        let bounds: Bounds = [EDGE, EDGE / 2.0, w - EDGE - bx.w, d - EDGE / 2.0 - bx.d];
        let mut found: Option<Pt> = None;
        for &id in &dp.by_size {
            if dp.sizes[id as usize] as f64 * CELL * CELL >= bx.w * bx.d {
                found = dp.nearest(id, &want, &bounds, None);
                if found.is_some() {
                    break;
                }
            }
        }
        let Some(at) = found else {
            return Err(no_room());
        };
        [ox, oz] = at;
    } else if by_water {
        let dir = if zmax { 1.0 } else { -1.0 };
        let middle = match spec.water {
            WaterKind::Island => d / 2.0,
            WaterKind::Sea => d / 2.0 - dir * 260.0,
            WaterKind::Lake => lake[1] - dir * 260.0,
            _ => {
                river
                    .expect("a river world has its river")
                    .z(ox + bx.w / 2.0)
                    - dir * 260.0
            }
        };
        let from = 0.0_f64.max((d - 1.0).min(middle));
        let shore = shore_at(&land, ox, ox + bx.w, dir, from);
        if shore.is_finite() {
            oz = js::round(if dir > 0.0 {
                shore - 4.0 - bx.d
            } else {
                shore + 4.0
            });
        }
    } else if valley {
        oz = js::round(valley_z(ox + bx.w / 2.0, d, nseed) - bx.d / 2.0);
    }
    if dry.is_none() && site_at.is_none() {
        oz = (EDGE / 2.0).max((d - EDGE / 2.0 - bx.d).min(oz));
    }

    let mut laying = Laying {
        w,
        d,
        roads: Vec::new(),
        plans: Vec::new(),
    };
    let main_name = name.map_or(rolled_name, str::to_string);
    let centre0 = layout
        .centre
        .unwrap_or_else(|| main_roads[0].points[main_roads[0].points.len() / 2]);
    put_area(
        &mut laying,
        &main_name,
        &main_roads,
        bx,
        ox,
        oz,
        false,
        main_spec.clone(),
        layout.greens.as_deref().unwrap_or(&[]),
        centre0,
    );

    // ---- a river's town bridge, an island's causeways ----
    let mut crossings: Vec<[Pt; 2]> = Vec::new();
    if let Some(river) = river {
        let at = laying.plans[0].roads[0];
        let pts = laying.roads[at].points.clone();
        let ls = lengths(&pts);
        let ll = ls[ls.len() - 1];
        let mut tries: Vec<f64> = Vec::new();
        let mut s = 30.0;
        while s <= ll - 30.0 {
            if straight_around(&pts, s, 14.0, T_BEND, &ls) {
                tries.push(s);
            }
            s += 4.0;
        }
        let c0 = laying.plans[0].centre[0];
        let off = |s: f64| (point_at(&pts, s, &ls).p[0] - c0).abs();
        tries.sort_by(|&x, &y| by_num(off(x), off(y)));
        for s in tries {
            let p = point_at(&pts, s, &ls).p;
            let Some((wet, far, dir)) = across(river, p, 160.0) else {
                continue;
            };
            if wet[1] - wet[0] + 2.0 * DECK_PAST > BRIDGE_SPAN || land.wet(far[0], far[1], 2.0) {
                continue;
            }
            let bridge_name = format!("{} Bridge", laying.plans[0].name);
            laying.roads.push(crossing(
                p,
                far,
                [RoadEnd::Join, RoadEnd::Join],
                bridge_name,
            ));
            let laid = laying.roads.len() - 1;
            laying.plans[0].ports.insert(
                0,
                Port {
                    road: laid,
                    end: 1,
                    area: 0,
                    p: far,
                    dir,
                    used: false,
                },
            );
            crossings.push([p, far]);
            break;
        }
        if crossings.is_empty() {
            failed.push(format!(
                "no bridge from {} over the river",
                laying.plans[0].name
            ));
        }
    }
    let mut causeways: Vec<(Pt, Pt, usize)> = Vec::new();
    if spec.water == WaterKind::Island {
        let c = laying.plans[0].centre;
        let near = [c[1], w - c[0], d - c[1], c[0]];
        let own = if water_side_ == WaterSide::Zmin { 0 } else { 2 };
        let mut sides: Vec<usize> = (0..4).filter(|&k| k != own).collect();
        sides.sort_by(|&x, &y| by_num(near[x], near[y]));
        let first = sides[0];
        for &side in [first, (first + 2) % 4]
            .iter()
            .take(spec.exits[1].max(0.0) as usize)
        {
            let out = EDGE_OUT[side];
            let along = if side % 2 == 1 {
                (0.3 * d).max((0.7 * d).min(c[1]))
            } else {
                (0.3 * w).max((0.7 * w).min(c[0]))
            };
            let edge: Pt = if side % 2 == 1 {
                [if side == 1 { w } else { 0.0 }, along]
            } else {
                [along, if side == 2 { d } else { 0.0 }]
            };
            let mut dd = 0.0;
            while dd < w / 2.0
                && land.water
                    [land.cell(edge[0] - out[0] * (dd + 0.5), edge[1] - out[1] * (dd + 0.5))]
                    != 0
            {
                dd += 1.0;
            }
            let inland: Pt = [
                round2(edge[0] - out[0] * (dd + CAUSEWAY_IN)),
                round2(edge[1] - out[1] * (dd + CAUSEWAY_IN)),
            ];
            let beyond: Pt = [edge[0] + out[0] * 40.0, edge[1] + out[1] * 40.0];
            laying.roads.push(crossing(
                inland,
                beyond,
                [RoadEnd::Join, RoadEnd::Out],
                format!("{} Causeway", EDGE_NAMES[side]),
            ));
            let road = laying.roads.len() - 1;
            causeways.push((inland, [-out[0], -out[1]], road));
            crossings.push([inland, edge]);
        }
    }

    // ---- hamlets: where it's dry and flat, far enough from the others, near enough to one ----
    let main_centre = laying.plans[0].centre;
    let hamlets = between(&mut rand, spec.hamlets) as usize;
    let reachable = !spec.classic
        && spec
            .options
            .as_ref()
            .is_some_and(|o| o.hills == Hills::Mountains);
    let candidates: Vec<Pt> = (0..700)
        .map(|_| {
            let x = range(&mut rand, EDGE + 80.0, w - EDGE - 80.0);
            [x, range(&mut rand, EDGE + 60.0, d - EDGE - 60.0)]
        })
        .collect();
    let wet1m: Option<Vec<u8>> = match (dry, shaped) {
        (Some(_), Some(s)) => Some(wet_tiles(s, w as usize, d as usize)),
        _ => None,
    };
    let mut links: Vec<Link> = Vec::new();
    let mut linked: Vec<i32> = Vec::new();
    let mut unreached: Vec<String> = Vec::new();
    if let Some(dp) = dry {
        linked.push(dp.of([ox + bx.w / 2.0, oz + bx.d / 2.0]));
    }
    let g = Gen {
        content,
        spec,
        land: &land,
        valley,
        reachable,
        river,
        lake,
        main_centre,
        candidates,
        crossings: crossings.clone(),
        dry,
        w,
        d,
        site_fits: RefCell::new(HashMap::new()),
        planes: RefCell::new(HashMap::new()),
    };

    // ---- the motorway's course: edge to edge past the main town, where it fits, before the villages ----
    let (wu, du) = (w as usize, d as usize);
    let motor_water: Vec<u8> = match shaped {
        Some(s) => match (&plan_river, plan.and_then(|p| p.coast.as_ref())) {
            (Some(r), _) if kept => rasterize(std::slice::from_ref(&r.poly), wu, du),
            (_, Some(c)) if kept => rasterize(&[island_sea(c, w, d)], wu, du),
            _ => wet1m.clone().unwrap_or_else(|| wet_tiles(s, wu, du)),
        },
        None => match river {
            Some(r) => rasterize(std::slice::from_ref(&r.poly), wu, du),
            None if !coast.is_empty() => rasterize(&[island_sea(&coast, w, d)], wu, du),
            None => rasterize(
                &outlines(&land.water, gw, gd, 2.0, CELL, f64::INFINITY),
                wu,
                du,
            ),
        },
    };
    let motor_wet = |x: f64, z: f64| {
        x >= 0.0
            && z >= 0.0
            && x < w
            && z < d
            && motor_water[(z.floor() * w + x.floor()) as usize] == 1
    };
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
            let region = linked_region(dry, &linked);
            let room = |clear: &dyn Fn(&Rect) -> bool| -> f64 {
                if hamlets == 0 {
                    return 0.0;
                }
                let mut fork = world_rand.borrow().fork();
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
                land: &land,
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
            &g,
            &mut laying,
            &mut rand,
            wet,
            &mut links,
            &mut linked,
            &mut unreached,
            off_route,
        ),
        _ => 0,
    };
    {
        let region = linked_region(dry, &linked);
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
            put_hamlet(&mut laying, &put.hamlet, put.x, put.z, put.swap);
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
            land: &land,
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

    // ---- country roads: between the areas (a tree of them and one more for a loop), and out ----
    let rects: Vec<Rect> = laying.plans.iter().map(|p| p.rect.clone()).collect();
    let router = CountryRouter::new(
        &land,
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
        &land,
        router,
        spec,
        std::mem::take(&mut laying.roads),
        std::mem::take(&mut laying.plans),
        river,
        crossings,
        dry,
        links,
    );
    ways.failed = std::mem::take(&mut failed);
    ways.connect_areas();
    ways.ways_out_of_world(&mut rand, &causeways);
    ways.ports_on();
    ways.more_bridges();
    // ---- the motorway laid: raised over the roads under it, its junction a half-diamond on the nearest the town ----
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
                return Ok(again);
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
                    Some(o) => Ok(o),
                    None => generate_from_spec(
                        content,
                        t,
                        spec,
                        seed,
                        name,
                        step,
                        shaped,
                        Some(&next_course(lay, course_note)),
                    ),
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
            );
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
    let ways::Finished {
        roads: mut world_roads,
        plans,
        mut failed,
        mut road_names,
        area_block,
    } = ways.finish();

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
    // ---- water and woods: zones, the mask the lots keep off ----
    let kept_water: Vec<Vec<Pt>> = match (&plan_river, plan.and_then(|p| p.coast.as_ref())) {
        (Some(r), _) if kept => vec![r.poly.clone()],
        (_, Some(c)) if kept => vec![island_sea(c, w, d)],
        _ => Vec::new(),
    };
    let water_polys: Vec<Vec<Pt>> = if shaped.is_some() {
        kept_water.clone()
    } else if let Some(r) = river {
        vec![r.poly.clone()]
    } else if !coast.is_empty() {
        vec![island_sea(&coast, w, d)]
    } else {
        outlines(&land.water, gw, gd, 2.0, CELL, f64::INFINITY)
    };
    let water_mask: Vec<u8> = match shaped {
        Some(s) if kept_water.is_empty() => wet1m.clone().unwrap_or_else(|| wet_tiles(s, wu, du)),
        _ => rasterize(&water_polys, wu, du),
    };
    // Woods: the most wooded share of the land by noise, not on the areas, the water or the roads.
    let (noise, cut) = woods_noise(&land, nseed, valley, spec.woods);
    if shaped.is_none() {
        for i in 0..n_cells {
            land.woods[i] = u8::from(noise[i] > cut && land.water[i] == 0);
        }
    }

    // ---- the lots: one ground over the world, each area's along its own roads ----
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
        grown(&water_mask, wu, du, SHORE_GAP)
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
    // The living town's own draws (the centre, the terraces, the dense pass), apart from the layout's.
    let mut dense_stream = mulberry32(xor_seed(town_seed, 0x2545f491));
    let mut dense = || dense_stream.next();
    let mut centre_flats_stream = mulberry32(xor_seed(town_seed, 0x51ed270b));
    // (On the street the one-way pairs were laid round; else, a pair's widened roads joining it having left it too
    // short, as if there were none.)
    let mut centre = high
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
    let base_roads = world_roads.clone();
    let centres_for_dense: Vec<Centre> = centre.iter().cloned().collect();
    let in_centre = |c: &Option<Centre>, f: &Frontage| {
        c.as_ref()
            .is_some_and(|c| inside(&c.poly, f.p[0] + f.n[0] * 10.0, f.p[1] + f.n[1] * 10.0))
    };
    let lots = LotPlacer::new(content, t, ground, &base_roads, spec.gaps, true);
    let mut names: Vec<Option<String>> = base_roads.iter().map(|r| r.name.clone()).collect();
    let mut fronts: HashMap<usize, Vec<Frontage>> = HashMap::new();
    let mut left: Vec<(Unplaced, usize)> = Vec::new();
    let all_roads: Vec<usize> = (0..base_roads.len())
        .filter(|&i| base_roads[i].kind != Some(RoadKind::Trail))
        .collect();
    let area_roads: Vec<usize> = plans.iter().flat_map(|p| p.roads.clone()).collect();
    let meets = meets_of(&base_roads, all_roads.iter().chain(&area_roads).copied());
    let off_corners = corners_of(&base_roads, &area_roads, CORNER, &meets);
    let area_list: Vec<DenseArea> = plans
        .iter()
        .map(|p| DenseArea {
            name: p.name.clone(),
            rect: p.rect.clone(),
            centre: p.centre,
            roads: p.roads.clone(),
        })
        .collect();
    let mut dp = DensePass::new(DenseInput {
        content,
        t,
        roads: &base_roads,
        areas: area_list.clone(),
        lots,
        centres: &centres_for_dense,
        density: spec.density,
        civic: spec.civic,
    });
    let dense_on = !spec.classic;
    // ---- the public parking's car parks: by the square before any lot, by each big place as it goes down ----
    let mut parks: Vec<CarParkLaid> = Vec::new();
    let off_all = corners_of(&base_roads, &all_roads, CORNER, &meets);
    let near_corners = corners_of(&base_roads, &all_roads, NEAR_CORNER, &meets);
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
    let park_by = |dp: &mut DensePass,
                   parks: &mut Vec<CarParkLaid>,
                   frontage: &[Frontage],
                   bays: [usize; 2],
                   area: f64,
                   also: Also|
     -> bool {
        let as_ = ParkAs {
            area,
            also,
            ..Default::default()
        };
        match park_along(
            &base_roads,
            &mut dp.lots.ground,
            frontage,
            bays,
            &off_all,
            &as_,
        ) {
            Some(laid) => {
                parks.push(laid);
                true
            }
            None => false,
        }
    };
    if let (Some(c), Some(h0), false) = (&centre, heart0, spec.classic) {
        {
            let by = by_square(
                &base_roads,
                &frontage_of(&base_roads, Some(&all_roads), h0, &mut dense),
                h0,
            );
            // (On a side street first: the high street's frontage is the centre's shops'.)
            let streets: Vec<Frontage> = by
                .iter()
                .filter(|f| f.road != c.road)
                .chain(by.iter().filter(|f| f.road == c.road))
                .cloned()
                .collect();
            let sq = Also {
                serves: None,
                square: Some(true),
            };
            if !park_by(&mut dp, &mut parks, &streets, SQUARE_BAYS, 0.0, sq) {
                park_by(&mut dp, &mut parks, &streets, [1, 2], 0.0, sq);
            }
        }
    }
    // (A car park by each big place laid since the last call, on its road beside its lot.)
    let mut parked_up_to = 0;
    let mut park_big_places =
        |dp: &mut DensePass, parks: &mut Vec<CarParkLaid>, dense: &mut Rand| {
            if spec.classic {
                return;
            }
            while parked_up_to < dp.lots.slots.len() {
                let i = parked_up_to;
                parked_up_to += 1;
                let Some(f) = dp
                    .lots
                    .placed
                    .iter()
                    .find(|(k, _)| *k == i)
                    .map(|(_, f)| f.clone())
                else {
                    continue;
                };
                let s = dp.lots.slots[i].clone();
                if !BIG_PLACES.contains(&s.template.as_str()) {
                    continue;
                }
                let r = plot_rect(t, &s);
                let mid: Pt = [r.x + r.w / 2.0, r.z + r.d / 2.0];
                let along = beside_place(
                    &frontage_of(&base_roads, Some(&[f.road as usize]), mid, dense),
                    f.side,
                    &r,
                );
                let also = Also {
                    serves: Some(s.index),
                    square: None,
                };
                let area = s.area.unwrap_or(0.0);
                if !park_by(dp, parks, &along, PLACE_BAYS, area, also) {
                    park_by(dp, parks, &along, [1, 2], area, also);
                }
            }
        };
    // The named places' lots, from a stream of their own: with no room in their area, along the country roads leaving it.
    let mut place_stream = mulberry32(xor_seed(town_seed, PLACES));
    let mut place_rand = || place_stream.next();
    let ways_country: Vec<usize> = (0..base_roads.len())
        .filter(|&i| {
            base_roads[i].kind == Some(RoadKind::Country) && base_roads[i].bridge.is_none()
        })
        .collect();
    let gentle_by = |p: Pt| {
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
    };
    let straight_at = |f: &Frontage| {
        straight(
            &base_roads[f.road as usize].points,
            f.s,
            &road_lens[f.road as usize],
        )
    };
    // (Each area's named places to go down once every home has found room: its units, its frontage near its heart.)
    let mut later: Vec<Later> = Vec::new();
    let mut taken_names: Vec<String> = Vec::new();
    for (a, plan) in plans.iter().enumerate() {
        let plan = plan.clone();
        if a == 0 {
            let wanted = wanted_lots(content, t, spec, &plan.spec, &mut rand, true, &[]);
            let all = frontage_of(&base_roads, Some(&plan.roads), plan.centre, &mut rand);
            // The main town: its public places round its middle; then its terraces off the high street; then its houses.
            let homes: Vec<Frontage> = all
                .iter()
                .filter(|f| !in_centre(&centre, f))
                .cloned()
                .collect();
            let (places, houses): (Vec<Unplaced>, Vec<Unplaced>) =
                wanted.into_iter().partition(|u| u.kind != SlotKind::House);
            let off_centre: Vec<Frontage> = all
                .iter()
                .filter(|f| off_corners(f) && !in_centre(&centre, f))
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
            let near = frontage_of(&base_roads, Some(&plan.roads), heart, &mut place_rand);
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
                .filter(|f| in_centre(&centre, f))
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
                &base_roads,
                a,
                spec.civic,
                true,
                &near,
                &street,
                &mut place_rand,
            );
            let others: Vec<Unplaced> = named
                .into_iter()
                .filter(|u| put_place(&mut dp.lots, t, &base_roads, u, &in_the_centre).is_none())
                .collect();
            park_big_places(&mut dp, &mut parks, &mut dense);
            let out: Vec<Frontage> =
                frontage_of(&base_roads, Some(&ways_country), plan.centre, &mut dense)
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
                let by = frontage_of(&base_roads, Some(&plan.roads), plan.centre, &mut dense);
                if !park_by(&mut dp, &mut parks, &by, [1, 2], a as f64, Also::default()) {
                    let none = Drives::new(Vec::new());
                    parks.extend(verge_parking(
                        &base_roads,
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
                &base_roads,
                &off_corners,
                &mut rand,
            );
            later.push((
                None,
                frontage_of(&base_roads, Some(&plan.roads), plan.centre, &mut place_rand),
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
            frontage_of(&base_roads, Some(&ways_country), plans[0].centre, &mut rand)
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
        &plans,
        &base_roads,
        &land,
        spec.farm_every,
        &mut rand,
        steepest,
        &farm_words,
    );
    // (Their middles now: the lots may be numbered again, and a pathless one left out, before the farmland is drawn.)
    let farm_middles: Vec<Pt> = farmsteads
        .iter()
        .map(|&k| {
            let r = plot_rect(t, &dp.lots.slots[k]);
            [r.x + r.w / 2.0, r.z + r.d / 2.0]
        })
        .collect();
    // The named places that did not go down before the homes, on what the homes leave; then a farm shop by every farm.
    let mut homeless: Vec<Unplaced> = Vec::new();
    for (units, near, a) in &later {
        let rest = match units {
            Some(u) => u.clone(),
            None => named_lots(
                t,
                &mut dp.lots,
                &base_roads,
                *a,
                area_size(spec.civic, *a as f64),
                false,
                near,
                near,
                &mut place_rand,
            ),
        };
        for u in rest {
            if put_place(&mut dp.lots, t, &base_roads, &u, near).is_some() {
                continue;
            }
            // (Worked out again for each: `spillOf(a)()` draws a new list every time.)
            let spill: Vec<Frontage> = frontage_of(
                &base_roads,
                Some(&ways_country),
                plans[*a].centre,
                &mut place_rand,
            )
            .into_iter()
            .filter(|f| {
                off_rect(&plans[*a].rect, f.p) < TERRACE_SPILL && straight_at(f) && gentle_by(f.p)
            })
            .collect();
            if put_place(&mut dp.lots, t, &base_roads, &u, &spill).is_some() {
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
        others.sort_by(|x, y| by_num(dist(plans[x.2].centre, from), dist(plans[y.2].centre, from)));
        let done = others.iter().any(|o| {
            let v = Unplaced {
                area: Some(o.2 as f64),
                ..u.clone()
            };
            put_place(&mut dp.lots, t, &base_roads, &v, &o.1).is_some()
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
    let size_of = |a: usize| {
        if a == 0 {
            spec.civic
        } else {
            area_size(spec.civic, a as f64)
        }
    };
    farm_shops(t, &mut dp.lots, &base_roads, &size_of, &mut place_rand);
    park_big_places(&mut dp, &mut parks, &mut dense);
    let rect_of = |s: &PlotSlot| plot_rect(t, s);

    // ---- parking in each area: pairs of bays by the verge nearest its middle till it has its share ----
    let footprint = footprint_in(content);
    let drives = Drives::new(drive_lines(t, &dp.lots.slots, &base_roads, &footprint));
    for (a, plan) in plans.iter().enumerate() {
        let homes = if spec.classic {
            0.0
        } else {
            dp.lots
                .slots
                .iter()
                .filter(|s| s.kind == SlotKind::House && s.area.unwrap_or(0.0) as usize == a)
                .count() as f64
        };
        let spaces = parking_for(homes, a == 0);
        let frontage = frontage_of(&base_roads, Some(&plan.roads), plan.centre, &mut rand);
        let bays = parks
            .iter()
            .filter(|p| p.park.area == a as f64)
            .map(|p| p.bays.len())
            .sum::<usize>() as f64;
        let want = (spaces - bays).max(0.0) as usize;
        let pairs = verge_parking(
            &base_roads,
            &mut dp.lots.ground,
            &frontage,
            want,
            a as f64,
            &off_all,
            Some(&drives),
            PARK_BEND,
            None,
        );
        let got: usize = pairs.iter().map(|p| p.bays.len()).sum();
        parks.extend(pairs);
        // (An area whose streets bend too much for its share, or meet too often: single bays on looser stretches.)
        let short = spaces - bays - got as f64;
        if short > 0.0 {
            parks.extend(verge_parking(
                &base_roads,
                &mut dp.lots.ground,
                &frontage,
                short as usize,
                a as f64,
                &near_corners,
                Some(&drives),
                LOOSE_BEND,
                None,
            ));
        }
    }

    // (A trail keeps off the water and the car parks; and the motorway and its ramps, their edges and a little more.)
    let mut keep_off = water_mask.clone();
    let off_motor = raster_roads(
        base_roads.iter().filter(|r| is_separated(r.kind)),
        wu,
        du,
        &|r| r.width / 2.0 + 3.0,
        0.0,
        None,
        None,
    );
    for (i, &m) in off_motor.iter().enumerate() {
        if m != 0 {
            keep_off[i] = 1;
        }
    }
    for p in &parks {
        tiles_of(&p.park.poly, 0.5, &mut |x, z| {
            if x >= 0.0 && z >= 0.0 && x < w && z < d {
                keep_off[(z * w + x) as usize] = 1;
            }
            false
        });
    }
    // ---- outdoor places, a trail to each from its area's roads ----
    let mut trails: Vec<RoadPlan> = Vec::new();
    let mut pads: BTreeMap<u32, f64> = BTreeMap::new();
    let mut next = 0;
    for (a, plan) in plans.iter().enumerate() {
        let count = between(&mut rand, spec.spots_per_area) + if a == 0 { 1.0 } else { 0.0 };
        for _ in 0..count as usize {
            let id = &spec.spots[next % spec.spots.len()];
            next += 1;
            let Some(place) = t
                .parks
                .iter()
                .rev()
                .find(|p| p.kind == Some(PublicKind::Outdoor) && &p.id == id)
            else {
                continue;
            };
            let reach = if spec.classic {
                f64::INFINITY
            } else {
                SPOT_REACH
            };
            let Some(pieces::Spot {
                x,
                z,
                facing,
                w: sw,
                d: sd,
            }) = site_for(
                place,
                plan,
                &land,
                &dp.lots.ground,
                &water_mask,
                t,
                &mut rand,
                w,
                d,
                reach,
            )
            else {
                continue;
            };
            let u = Unplaced {
                kind: SlotKind::Outdoor,
                area: Some(a as f64),
                template: place.id.clone(),
                name: format!("{} {}", plan.name, place.name),
                lot: Some(LotSize::Medium),
                w: Some(sw),
                d: Some(sd),
                garden: None,
                anchor: None,
                farm: None,
                dress: None,
                upper: None,
            };
            let slot = dp.lots.put(
                &u,
                At {
                    x,
                    z,
                    facing,
                    anchor: None,
                },
                None,
                None,
                &mut rand,
            );
            let r = rect_of(&dp.lots.slots[slot]);
            // (A pad a hair below 0 rounds to 0, not -0.)
            let pad = js::round(land.at(r.x + r.w / 2.0, r.z + r.d / 2.0) * 10.0) / 10.0;
            pads.insert(
                slot as u32,
                if pad == 0.0 || pad.is_nan() { 0.0 } else { pad },
            );
            let trail = trail_to(
                &dp.lots.slots[slot],
                plan,
                &base_roads,
                &dp.lots.slots,
                &keep_off,
                &land,
                t,
                w,
                d,
            );
            // (No way to it: no place there, then. It is the last lot put down.)
            let Some(mut trail) = trail else {
                dp.lots.slots.pop();
                pads.remove(&(slot as u32));
                continue;
            };
            let slot_name = dp.lots.slots[slot].name.clone();
            trail.name = Some(unique_name(
                &mut road_names,
                &format!("{slot_name} Trail"),
                &format!("{slot_name} Path"),
            ));
            trail.area = Some(a as f64);
            // (Nothing else goes down on it.)
            for &[x, z] in &trail.points {
                dp.lots
                    .ground
                    .take(&rect(x.floor() - 1.0, z.floor() - 1.0, 3.0, 3.0), 0.0);
            }
            trails.push(trail);
        }
    }

    // ---- orchards: rows of fruit trees beside each farm (behind it, else to one side) ----
    let mut orchards: Vec<Rect> = Vec::new();
    let wet_in = |r: &Rect| {
        [0.0, 0.5, 1.0].iter().any(|&u| {
            [0.0, 0.5, 1.0]
                .iter()
                .any(|&v| land.wet(r.x + r.w * u, r.z + r.d * v, 0.0))
        })
    };
    for i in 0..dp.lots.slots.len() {
        let s = &dp.lots.slots[i];
        if s.lot != Some(LotSize::Farm) {
            continue;
        }
        let r = rect_of(s);
        let (gp, o) = (ORCHARD_GAP, ORCHARD);
        let back = [
            rect(r.x, r.z + r.d + gp, r.w, o),
            rect(r.x + r.w + gp, r.z, o, r.d),
            rect(r.x, r.z - gp - o, r.w, o),
            rect(r.x - gp - o, r.z, o, r.d),
        ];
        let f = s.facing as usize;
        let tries = [&back[f], &back[(f + 1) % 4], &back[(f + 3) % 4]];
        let Some(at) = tries
            .iter()
            .find(|q| dp.lots.ground.free(q, 8.0, false) && !wet_in(q))
            .map(|q| (*q).clone())
        else {
            continue;
        };
        dp.lots.ground.take(&at, 2.0);
        orchards.push(at);
    }

    // ---- the dense pass: every street built up with real lots, the centre shoulder to shoulder ----
    if dense_on {
        dp.lay(&mut dense, None, None);
        let boxes: Vec<Rect> = plans.iter().map(|p| p.rect.clone()).collect();
        dp.approaches(&mut dense, &ways_country, &|a, p| {
            off_rect(&boxes[a], p) < (if a == 0 { APPROACH } else { 0.5 }) && gentle_by(p)
        });
        let polys: Vec<Vec<Pt>> = centre.iter().map(|c| c.poly.clone()).collect();
        raise_places(t, &mut dp.lots.slots, &polys, &mut dense);
    }
    // No lot whose front door gets no path to a road: left out, the lots after it numbered again.
    let road_idx = RoadIndex::new(&base_roads);
    let rects: Vec<Rect> = dp.lots.slots.iter().map(rect_of).collect();
    let pathless: Vec<f64> = dp
        .lots
        .slots
        .iter()
        .filter(|s| !reaches_road(content, t, &road_idx, &rects, s))
        .map(|s| s.index)
        .collect();
    // (Listed as they were named before the numbering; numbered with the pathless still among them, as the placed lots
    // keep them.)
    let gone: Vec<Dropped> = dp
        .lots
        .slots
        .iter()
        .filter(|s| pathless.contains(&s.index))
        .map(|s| Dropped {
            name: s.name.clone(),
            kind: s.kind,
            lot: s.lot,
            place: None,
        })
        .collect();
    dp.lots.number(&names);
    for (r, n) in names.iter().enumerate() {
        if let Some(n) = n {
            world_roads[r].name = Some(n.clone());
        }
    }
    let mut slots = std::mem::take(&mut dp.lots.slots);
    let mut dropped = std::mem::take(&mut dp.lots.dropped);
    if !pathless.is_empty() {
        dropped.extend(gone);
        let kept: Vec<PlotSlot> = slots
            .iter()
            .filter(|s| !pathless.contains(&s.index))
            .cloned()
            .collect();
        let now: HashMap<u64, usize> = kept
            .iter()
            .enumerate()
            .map(|(k, s)| (s.index.to_bits(), k))
            .collect();
        let was = std::mem::take(&mut pads);
        for (k, h) in was {
            if let Some(&to) = now.get(&f64::from(k).to_bits()) {
                pads.insert(to as u32, h);
            }
        }
        for p in &mut parks {
            if let Some(s) = p.park.serves {
                p.park.serves = now.get(&s.to_bits()).map(|&k| k as f64);
            }
        }
        slots = kept
            .into_iter()
            .enumerate()
            .map(|(k, mut s)| {
                s.index = k as f64;
                s
            })
            .collect();
    }
    let mut ground = std::mem::replace(&mut dp.lots.ground, Ground::new(1, 1, &[], &[]));
    drop(dp);
    world_roads.extend(trails);
    // The bays, every one clear of every driveway.
    let lines = Drives::new(drive_lines(t, &slots, &base_roads, &footprint));
    let (mut parking, mut car_parks): (Vec<ParkingBay>, Vec<CarPark>) =
        clear_of_drives(&parks, &lines);
    // (An area whose bays all went: a pair, or one, by the verge where none is by a driveway now.)
    for (a, plan) in plans.iter().enumerate() {
        if spec.classic || parking.iter().any(|b| b.area == a as f64) {
            continue;
        }
        let frontage = frontage_of(&world_roads, Some(&plan.roads), plan.centre, &mut rand);
        let mut verge = |most| {
            verge_parking(
                &world_roads,
                &mut ground,
                &frontage,
                most,
                a as f64,
                &near_corners,
                Some(&lines),
                LOOSE_BEND,
                None,
            )
        };
        let pair = verge(2);
        for p in if pair.is_empty() { verge(1) } else { pair } {
            let k = car_parks.len() as f64;
            parking.extend(p.bays.iter().map(|b| ParkingBay {
                park: Some(k),
                ..b.clone()
            }));
            car_parks.push(p.park);
        }
    }

    // ---- the named places' names: each lot as its place is called, none twice ----
    let mut names_stream = mulberry32(xor_seed(town_seed, PLACE_NAMES));
    name_lots(
        content,
        &mut slots,
        &plans,
        &world_roads,
        spec.civic,
        &mut || names_stream.next(),
    );

    // ---- the centre made the densest: narrowed to its high street where the land round it is the emptier ----
    if let (Some(c), false) = (centre.as_mut(), spec.classic) {
        {
            let built: Vec<(Rect, bool)> = slots
                .iter()
                .map(|s| {
                    (
                        rect_of(s),
                        s.dress.is_some()
                            && (s.kind == SlotKind::Shop || s.kind == SlotKind::Flats),
                    )
                })
                .collect();
            densest_centre(
                c,
                &world_roads,
                wu,
                du,
                Some(&water_mask),
                &all_greens,
                &built,
                &plans[0].rect,
            );
        }
    }

    // ---- the places the tags name ----
    let areas_named: Vec<(String, Vec<usize>)> = area_list
        .iter()
        .map(|a| (a.name.clone(), a.roads.clone()))
        .collect();
    let centre_areas: Vec<f64> = centre.iter().map(|c| c.area).collect();
    let places = town_places(
        content,
        t,
        &world_roads,
        &areas_named,
        &slots,
        &centre_areas,
        &size_of,
        &mut dense,
    );

    // ---- zones ----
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
    for s in &slots {
        clear_woods(&rect_of(s), 4.0);
    }
    for r in &orchards {
        clear_woods(r, 4.0);
    }
    // (A motorway's and a ramp's kept land wider: its embankment, no trees on it.)
    for road in &world_roads {
        for i in (0..road.points.len()).step_by(3) {
            clear_woods(
                &rect(road.points[i][0], road.points[i][1], 0.0, 0.0),
                road.width / 2.0 + f64::max(3.0, keep_of(road.kind, road.width)),
            );
        }
    }
    let hc = hill_cut(&land, valley);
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
    for plan in &plans {
        clear_around(&mut hills, &plan.rect, 0.0);
    }
    for road in &world_roads {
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

    // A shaped land: graded and cleared under what is built, the town's farmland on it, its water and cover the zones.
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
            town_cover(out, &land, &wild, &fields, &area_block)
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
    Ok(NeighbourhoodDraft {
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
    })
}
