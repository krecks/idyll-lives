//! The land and the main town: its hills, its roads and box, its bridges, and where the hamlets may go.

use super::*;

/// The land: hills (a valley between the massif's mountains), woods.
pub(super) fn land_hills(dr: &mut Draft) {
    let (spec, shaped, seed, kept, plan, lay) =
        (dr.spec, dr.shaped, dr.seed, dr.kept, dr.plan, dr.lay);
    let (w, gw, gd, d, n_cells, nseed) = (dr.w, dr.gw, dr.gd, dr.d, dr.n_cells, dr.nseed);
    let land = &mut dr.land;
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
    let plan_river = match plan {
        Some(p) if kept => p.river.map(|r| River::of(r, w, (p.seed % 100000.0) + 17.0)),
        _ => None,
    };
    let site_at: Option<Pt> = plan.map(|p| lay.site.unwrap_or(p.site));
    dr.valley = valley;
    dr.massif = massif;
    dr.dry_owned = dry_owned;
    dr.plan_river = plan_river;
    dr.site_at = site_at;
}

/// The main town: its roads first (which side its water is on), then where it goes.
pub(super) fn main_town(dr: &mut Draft) -> Result<(), String> {
    let (spec, shaped, plan, lay, name) = (dr.spec, dr.shaped, dr.plan, dr.lay, dr.name);
    let (w, d, n_cells, nseed, valley, massif, site_at) = (
        dr.w, dr.d, dr.n_cells, dr.nseed, dr.valley, dr.massif, dr.site_at,
    );
    let seed = dr.seed;
    let dry = dr.dry_owned.as_ref();
    let plan_river = &dr.plan_river;
    let land = &mut dr.land;
    let laying = &mut dr.laying;
    let mut rand = || dr.world_rand.borrow_mut().next();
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

    let main_spec = dr.main_spec.clone();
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
        raise(land, &|x, z| {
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
        raise(land, &|x, z| lake_rise(x, z, at, rx, rz));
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
        raise(land, &|x, z| island_rise(x, z, w, d));
    }
    if spec.water == WaterKind::Ponds {
        raise(land, &|x, z| {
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
        raise(land, &|x, z| {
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
            let shore = shore_at(land, ox, ox + bx.w, dir, from);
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
            None => DryLand::of(land).nearest(&want, bounds, 0.0),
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
        let shore = shore_at(land, ox, ox + bx.w, dir, from);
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

    let main_name = name.map_or(dr.rolled_name.clone(), str::to_string);
    let centre0 = layout
        .centre
        .unwrap_or_else(|| main_roads[0].points[main_roads[0].points.len() / 2]);
    put_area(
        laying,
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
    dr.main_name = main_name;
    dr.water_side = water_side_;
    dr.lake = lake;
    dr.coast = coast;
    dr.ox = ox;
    dr.oz = oz;
    dr.river_owned = river_owned;
    Ok(())
}

/// A river's town bridge, an island's causeways.
pub(super) fn bridges_and_causeways(dr: &mut Draft) {
    let (spec, w, d, water_side_) = (dr.spec, dr.w, dr.d, dr.water_side);
    let river = dr.river_owned.as_ref();
    let land = &dr.land;
    let laying = &mut dr.laying;
    let failed = &mut dr.failed;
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

    dr.crossings = crossings;
    dr.causeways = causeways;
}

/// Hamlets: where it's dry and flat, far enough from the others, near enough to one.
pub(super) fn hamlet_ground(dr: &mut Draft) {
    let (spec, shaped, w, d, ox, oz) = (dr.spec, dr.shaped, dr.w, dr.d, dr.ox, dr.oz);
    let bx = dr.main_spec.box_;
    let dry = dr.dry_owned.as_ref();
    let laying = &dr.laying;
    let mut rand = || dr.world_rand.borrow_mut().next();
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
    let links: Vec<Link> = Vec::new();
    let mut linked: Vec<i32> = Vec::new();
    let unreached: Vec<String> = Vec::new();
    if let Some(dp) = dry {
        linked.push(dp.of([ox + bx.w / 2.0, oz + bx.d / 2.0]));
    }
    dr.main_centre = main_centre;
    dr.hamlets = hamlets;
    dr.reachable = reachable;
    dr.candidates = candidates;
    dr.wet1m = wet1m;
    dr.links = links;
    dr.linked = linked;
    dr.unreached = unreached;
}

/// Water and woods: zones, the mask the lots keep off.
pub(super) fn water_and_woods(dr: &mut Draft) {
    let (spec, shaped, plan, kept) = (dr.spec, dr.shaped, dr.plan, dr.kept);
    let (w, d, gw, gd, n_cells, nseed, valley) =
        (dr.w, dr.d, dr.gw, dr.gd, dr.n_cells, dr.nseed, dr.valley);
    let (wu, du) = (w as usize, d as usize);
    let plan_river = &dr.plan_river;
    let river = dr.river_owned.as_ref();
    let coast = &dr.coast;
    let wet1m = &dr.wet1m;
    let land = &mut dr.land;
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
        vec![island_sea(coast, w, d)]
    } else {
        outlines(&land.water, gw, gd, 2.0, CELL, f64::INFINITY)
    };
    let water_mask: Vec<u8> = match shaped {
        Some(s) if kept_water.is_empty() => wet1m.clone().unwrap_or_else(|| wet_tiles(s, wu, du)),
        _ => rasterize(&water_polys, wu, du),
    };
    // Woods: the most wooded share of the land by noise, not on the areas, the water or the roads.
    let (noise, cut) = woods_noise(land, nseed, valley, spec.woods);
    if shaped.is_none() {
        for i in 0..n_cells {
            land.woods[i] = u8::from(noise[i] > cut && land.water[i] == 0);
        }
    }

    dr.kept_water = kept_water;
    dr.water_polys = water_polys;
    dr.water_mask = water_mask;
}
