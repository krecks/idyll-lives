//! `__land`'s reads of the land (bench builds; `landHook.ts`): the brushes' field at a point, many points at once, the
//! nearest road, free land and water. Step 1's stage and the game's Land tab answer them alike.

use client_worldgen::land::{LAND_CELL, height_at, wet_at};
use client_worldgen::land_edit::LandEditor;
use serde_json::{Value, json};

/// `name`'s answer (a read of the land, with the call's `args`) from editor `e`.
pub fn read(e: &LandEditor, name: &str, args: &[Value]) -> Result<Value, String> {
    let num = |i: usize| args.get(i).and_then(Value::as_f64);
    let xz = |i: usize| -> Option<[f64; 2]> {
        let a = args.get(i)?.as_array()?;
        Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?])
    };
    let (near, near0) = (xz(1), xz(0));
    let (cols, rows) = (e.land.cols, e.land.rows);
    let sample = |x: f64, z: f64| {
        (
            (x / LAND_CELL).round().clamp(0.0, cols - 1.0),
            (z / LAND_CELL).round().clamp(0.0, rows - 1.0),
        )
    };
    let at = (num(0).unwrap_or(0.0), num(1).unwrap_or(0.0));
    match name {
        "__land.free" => {
            let (i, j) = sample(at.0, at.1);
            Ok(json!(e.free_for(
                client_worldgen::land_brush::LandTool::Raise,
                i,
                j
            )))
        }
        "__land.heightAt" => Ok(json!(height_at(&e.land, at.0, at.1))),
        "__land.wet" => {
            let (i, j) = sample(at.0, at.1);
            Ok(json!(wet_at(&e.land, i, j)))
        }
        // (Many points at once, `[x, z][]`: their heights, water and freedom, as `heightAt`, `wet`,
        // `free` say them one by one; for the tools' searches over the land.)
        "__land.sample" => {
            let points = args
                .first()
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            Ok(Value::Array(
                points
                    .iter()
                    .map(|p| {
                        let (x, z) = (p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0));
                        let (i, j) = sample(x, z);
                        json!([
                            height_at(&e.land, x, z),
                            wet_at(&e.land, i, j),
                            e.free_for(client_worldgen::land_brush::LandTool::Raise, i, j)
                        ])
                    })
                    .collect(),
            ))
        }
        "__land.nearestRoad" => Ok(nearest_road(
            e.roads(),
            at.0,
            at.1,
            args.get(2).and_then(Value::as_str),
        )),
        "__land.findFree" => Ok(json!(find_free(e, num(0).unwrap_or(10.0), near))),
        "__land.findWater" => Ok(json!(find_water(e, near0))),
        _ => Err(format!("{name}: not here")),
    }
}

/// The nearest point on a road (not a trail; of `kind` if given) to (`x`, `z`): where, its direction, the road,
/// how far along it and its width, its bridges (`nearestRoad`).
fn nearest_road(
    roads: &[client_base::protocol_town::RoadPlan],
    x: f64,
    z: f64,
    kind: Option<&str>,
) -> Value {
    let mut best: Option<(f64, Value)> = None;
    for (road, r) in roads.iter().enumerate() {
        let k = r.kind.map_or("street".to_string(), |k| {
            serde_json::to_value(k)
                .ok()
                .and_then(|v| v.as_str().map(String::from))
                .unwrap_or_default()
        });
        if k == "trail" || kind.is_some_and(|want| want != k) || r.bridge.is_some() {
            continue;
        }
        let mut s0 = 0.0;
        for p in r.points.windows(2) {
            let ([ax, az], [bx, bz]) = (p[0], p[1]);
            let (dx, dz) = (bx - ax, bz - az);
            let l2 = if dx * dx + dz * dz == 0.0 {
                1.0
            } else {
                dx * dx + dz * dz
            };
            let t = (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0);
            let (px, pz) = (ax + dx * t, az + dz * t);
            let dist = (x - px).hypot(z - pz);
            if best.as_ref().is_none_or(|(d, _)| dist < *d) {
                let l = l2.sqrt();
                best = Some((
                    dist,
                    json!({ "at": [px, pz], "along": [dx / l, dz / l], "road": road, "dist": dist,
                    "s": s0 + t * l, "width": r.width, "bridges": r.bridges.clone().unwrap_or_default() }),
                ));
            }
            s0 += dx.hypot(dz);
        }
    }
    best.map_or(Value::Null, |(_, v)| v)
}

/// The nearest point to `near` (else the world's middle) where a brush of `radius` lies wholly on free, dry land.
fn find_free(
    e: &client_worldgen::land_edit::LandEditor,
    radius: f64,
    near: Option<[f64; 2]>,
) -> Option<[f64; 2]> {
    let (cols, rows) = (e.land.cols as i64, e.land.rows as i64);
    let [cx, cz] = near.unwrap_or([cols as f64 * LAND_CELL / 2.0, rows as f64 * LAND_CELL / 2.0]);
    let r = (radius / LAND_CELL).ceil() as i64;
    let stride = (r as f64 / 2.0).round().max(2.0) as usize;
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for j in (r..rows - r).step_by(stride) {
        for i in (r..cols - r).step_by(stride) {
            let d = (i as f64 * LAND_CELL - cx).hypot(j as f64 * LAND_CELL - cz);
            if d >= best_d {
                continue;
            }
            let mut ok = true;
            'out: for b in (-r..=r).step_by(2) {
                for a in (-r..=r).step_by(2) {
                    let (ii, jj) = ((i + a) as f64, (j + b) as f64);
                    if a * a + b * b <= r * r
                        && (e.free_for(client_worldgen::land_brush::LandTool::Raise, ii, jj) < 1.0
                            || wet_at(&e.land, ii, jj))
                    {
                        ok = false;
                        break 'out;
                    }
                }
            }
            if ok {
                best = Some([i as f64 * LAND_CELL, j as f64 * LAND_CELL]);
                best_d = d;
            }
        }
    }
    best
}

/// The nearest water to `near` (else the world's middle).
fn find_water(
    e: &client_worldgen::land_edit::LandEditor,
    near: Option<[f64; 2]>,
) -> Option<[f64; 2]> {
    let (cols, rows) = (e.land.cols as usize, e.land.rows as usize);
    let [cx, cz] = near.unwrap_or([cols as f64 * LAND_CELL / 2.0, rows as f64 * LAND_CELL / 2.0]);
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for j in (0..rows).step_by(2) {
        for i in (0..cols).step_by(2) {
            if !wet_at(&e.land, i as f64, j as f64) {
                continue;
            }
            let d = (i as f64 * LAND_CELL - cx).hypot(j as f64 * LAND_CELL - cz);
            if d < best_d {
                (best, best_d) = (Some([i as f64 * LAND_CELL, j as f64 * LAND_CELL]), d);
            }
        }
    }
    best
}
