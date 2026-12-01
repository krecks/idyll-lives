//! The land's debug fixture (`?landFixture=valley,river,island` on the dev server): a port of
//! web/src/render/landFixture.ts (S-07). Until worldgen writes them, a big world gets a relief grid, a river with
//! bridges or an island's sea here, hand-made round its main town, so the renderer's side of them can be seen:
//!
//! - `valley`: a relief grid (16 m cells, decimetres) of a valley along the main town, its sides climbing from 70 m off
//!   its floor to 150 m at the world's edge (the near, low-z side 0.45 as high), and the land's `slope` (0.75 among
//!   mountains, else 0.4).
//! - `river`: a stretch of river (a water zone 18 m wide, 90 m long) where a country road crosses open land nearest the
//!   main town, and a `bridge` span on the road over it.
//! - `island`: the sea all round (the world's square with a superellipse of land cut out of it), a `bridge` (a
//!   causeway) on each way out over it.
//!
//! Only the drawing sees it. Debug only: the caller applies it once to a world (the TS kept a set of metas done).

use super::ground_depth;
use client_base::protocol_town::{
    Relief, RoadEnd, RoadKind, RoadPlan, WorldMeta, WorldSize, WorldZone, ZoneKind,
};
use client_base::protocol_world::WorldStructure;
use client_worldgen::roads_basics::{inside, lengths, point_at};
use std::f64::consts::PI;

type Pt = [f64; 2];

/// Which fixtures a page's query asks for (`landFixture=a,b`; none on a build that isn't the dev one: the caller's to say).
pub fn land_fixture_of(query: &str) -> Vec<String> {
    query
        .trim_start_matches('?')
        .split('&')
        .filter_map(|kv| kv.strip_prefix("landFixture="))
        .flat_map(|v| v.split(','))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// Gives a big world the fixtures `which` names (a world that isn't big is left alone).
pub fn apply_land_fixture(world: &mut WorldStructure, which: &[String]) {
    let (w, d) = (world.width, ground_depth(world));
    let plots: Vec<[f64; 4]> = world
        .plots
        .iter()
        .map(|p| [p.x, p.z, p.x + p.w, p.z + p.d])
        .collect();
    let Some(meta) = world.meta.as_mut() else {
        return;
    };
    if !meta
        .world
        .as_ref()
        .is_some_and(|l| l.size == Some(WorldSize::Big))
    {
        return;
    }
    let has = |k: &str| which.iter().any(|w| w == k);
    // The main town's middle: its square's, else its area's.
    let centre = meta.centre.as_ref();
    let square = centre
        .and_then(|c| c.iter().find(|c| c.area == 0.0).or(c.first()))
        .map(|c| c.poly.clone());
    let main = meta.areas.as_ref().and_then(|a| a.first());
    let (cx, cz) = match (&square, main) {
        (Some(sq), _) if !sq.is_empty() => (
            sq.iter().map(|p| p[0]).sum::<f64>() / sq.len() as f64,
            sq.iter().map(|p| p[1]).sum::<f64>() / sq.len() as f64,
        ),
        (_, Some(a)) => (a.x + a.w / 2.0, a.z + a.d / 2.0),
        _ => (w / 2.0, d / 2.0),
    };
    meta.zones.get_or_insert_with(Vec::new);
    if has("river") {
        river(&plots, meta, cx, cz);
    }
    if has("island") {
        island(meta, w, d);
    }
    if has("valley") {
        let water: Vec<WorldZone> = meta
            .zones
            .iter()
            .flatten()
            .filter(|z| z.kind == ZoneKind::Water)
            .cloned()
            .collect();
        meta.relief = Some(valley(w, d, cz, &water));
        if let Some(look) = meta.world.as_mut() {
            look.landscape.slope = Some(if look.landscape.mountains.is_some_and(|m| m != 0.0) {
                0.75
            } else {
                0.4
            });
        }
    }
}

/// The valley's relief grid round the line z = `cz`.
fn valley(w: f64, d: f64, cz: f64, water: &[WorldZone]) -> Relief {
    let cell = 16.0;
    let (cols, rows) = ((w / cell).ceil(), (d / cell).ceil());
    let mut h = Vec::new();
    for j in 0..rows as usize {
        for i in 0..cols as usize {
            let (x, z) = ((i as f64 + 0.5) * cell, (j as f64 + 0.5) * cell);
            let reach = if z < cz { cz } else { d - cz };
            let t = libm::pow(
                1f64.min(0f64.max(((z - cz).abs() - 70.0) / 1f64.max(reach - 70.0))),
                1.4,
            );
            let wet = water.iter().any(|zone| inside(&zone.poly, x, z));
            h.push(if wet {
                0.0
            } else {
                client_base::js::round(150.0 * t * if z < cz { 0.45 } else { 1.0 } * 10.0)
            });
        }
    }
    Relief {
        cell,
        cols,
        rows,
        h,
    }
}

/// Arc lengths along `road` where it first enters and last leaves `wet` (None: it doesn't), 2 m wider each way.
fn span(road: &RoadPlan, wet: impl Fn(f64, f64) -> bool) -> Option<[f64; 2]> {
    let ls = lengths(&road.points);
    let total = *ls.last()?;
    let (mut s0, mut s1) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut s = 0.0;
    while s <= total {
        let at = point_at(&road.points, s, &ls);
        if wet(at.p[0], at.p[1]) {
            s0 = s0.min(s);
            s1 = s1.max(s);
        }
        s += 0.5;
    }
    (s1 >= s0).then(|| [0f64.max(s0 - 2.0), total.min(s1 + 2.0)])
}

/// A stretch of river (18 m wide, 90 m long, square to the road) where a country road crosses open land nearest the main
/// town (clear of every lot and other road), and a bridge on the road over it.
fn river(plots: &[[f64; 4]], meta: &mut WorldMeta, cx: f64, cz: f64) {
    let (wide, long) = (18.0, 90.0);
    let Some(roads) = meta.roads.as_mut() else {
        return;
    };
    let mut best: Option<(f64, usize, [Pt; 4])> = None;
    for (r, road) in roads.iter().enumerate() {
        if road.kind != Some(RoadKind::Country) {
            continue;
        }
        let ls = lengths(&road.points);
        let total = ls.last().copied().unwrap_or(0.0);
        let mut s = 30.0;
        while s < total - 30.0 {
            let at = point_at(&road.points, s, &ls);
            let (p, t) = (at.p, at.t);
            s += 6.0;
            let dd = libm::hypot(p[0] - cx, p[1] - cz)
                + if (p[0] - cx).abs().max((p[1] - cz).abs()) > 190.0 {
                    1e4
                } else {
                    0.0
                };
            if best.is_some_and(|b| dd >= b.0) {
                continue;
            }
            let along_x = t[0].abs() > t[1].abs();
            let (hx, hz) = if along_x {
                (wide / 2.0, long / 2.0)
            } else {
                (long / 2.0, wide / 2.0)
            };
            let (x0, z0, x1, z1) = (p[0] - hx, p[1] - hz, p[0] + hx, p[1] + hz);
            if plots
                .iter()
                .any(|&[a, b, c, e]| c > x0 - 4.0 && a < x1 + 4.0 && e > z0 - 4.0 && b < z1 + 4.0)
            {
                continue;
            }
            let others = roads.iter().enumerate().any(|(o, other)| {
                o != r
                    && other
                        .points
                        .iter()
                        .any(|&[x, z]| x > x0 - 3.0 && x < x1 + 3.0 && z > z0 - 3.0 && z < z1 + 3.0)
            });
            if others {
                continue;
            }
            best = Some((dd, r, [[x0, z0], [x1, z0], [x1, z1], [x0, z1]]));
        }
    }
    let Some((_, r, poly)) = best else { return };
    let poly = poly.to_vec();
    let road = &mut roads[r];
    if let Some(s) = span(road, |x, z| inside(&poly, x, z)) {
        road.bridge = Some(s);
        road.name.get_or_insert_with(|| "Fixture Bridge".into());
    }
    meta.zones.get_or_insert_with(Vec::new).push(WorldZone {
        kind: ZoneKind::Water,
        poly,
    });
}

/// The sea round an island, and a causeway on each way out over it.
fn island(meta: &mut WorldMeta, w: f64, d: f64) {
    let n = 96;
    let coast: Vec<Pt> = (0..n)
        .map(|k| {
            let a = (k as f64 / n as f64) * PI * 2.0;
            let (c, s) = (libm::cos(a), libm::sin(a));
            let r = w
                * 0.44
                * libm::pow(
                    libm::pow(c.abs(), 3.0) + libm::pow(s.abs(), 3.0),
                    -1.0 / 3.0,
                )
                * (1.0 + 0.05 * libm::sin(a * 5.0 + 1.0));
            [w / 2.0 + c * r, d / 2.0 + s * r]
        })
        .collect();
    let mut zones: Vec<WorldZone> = meta
        .zones
        .take()
        .unwrap_or_default()
        .into_iter()
        .filter(|z| z.kind != ZoneKind::Water)
        .collect();
    zones.push(WorldZone {
        kind: ZoneKind::Water,
        poly: vec![
            [-40.0, -40.0],
            [w + 40.0, -40.0],
            [w + 40.0, d + 40.0],
            [-40.0, d + 40.0],
        ],
    });
    zones.push(WorldZone {
        kind: ZoneKind::Water,
        poly: coast.clone(),
    });
    meta.zones = Some(zones);
    for r in meta.roads.iter_mut().flatten() {
        if r.kind != Some(RoadKind::Country) || !r.ends.contains(&RoadEnd::Out) {
            continue;
        }
        if let Some(s) = span(r, |x, z| !inside(&coast, x, z)) {
            r.bridge = Some(s);
            r.name.get_or_insert_with(|| "Fixture Causeway".into());
        }
    }
}
