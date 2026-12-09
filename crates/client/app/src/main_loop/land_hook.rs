//! `window.__land` (bench builds, `cargo webbench land`): a stroke scripted through the same editor as the player's
//! brush, a point a frame, and the land read. New game's step 1 (`LandStage::hook`) and the game's Land tab
//! (`LotView::land_hook`) answer them alike; step 1's alone `look` (its camera over a point), the game's alone `simWet`
//! (the simulation's water mask).

use client_logic::land_tools::LAND_GROUPS;
use client_web::worker::{Link, ToShell};
use client_worldgen::land::{COVER_CELL, LAND_CELL, LandRect, cover_span, height_at, wet_at};
use client_worldgen::land_brush::Brush;
use client_worldgen::land_edit::LandEditor;
use serde_json::{Value, json};

/// The hooks' names, put up with the bench's.
pub const NAMES: [&str; 7] = [
    "__land.stroke",
    "__land.look",
    "__land.stats",
    "__land.sample",
    "__land.findFree",
    "__land.nearestRoad",
    "__land.simWet",
];

pub fn answer(link: &Link, id: u32, r: Result<Value, String>) {
    let (ok, json) = match r {
        Ok(v) => (true, v.to_string()),
        Err(why) => (false, why),
    };
    link.to_shell(&ToShell::Answer { id, ok, json });
}

/// `__land.stroke(tool, [[x, z]...], radius, strength, height?)`: its points stamped one a frame, the brush held 1/60 s
/// between them whatever the frames take (the same land from the same strokes); answered once ended.
pub struct Script {
    id: u32,
    link: Link,
    brush: Brush,
    points: Vec<[f64; 2]>,
    next: usize,
    frames: Vec<f64>,
    last: f64,
    /// Ended: whether it changed the land (the game's waits for its command's answer before saying so).
    pub ended: Option<bool>,
}

impl Script {
    pub fn new(id: u32, link: &Link, args: &[Value]) -> Result<Script, String> {
        let num = |i: usize| args.get(i).and_then(Value::as_f64);
        let tool = args
            .first()
            .and_then(Value::as_str)
            .and_then(|name| {
                LAND_GROUPS
                    .iter()
                    .flat_map(|g| g.tools)
                    .map(|t| t.id)
                    .find(|t| t.name() == name)
            })
            .ok_or("no such tool")?;
        let points: Vec<[f64; 2]> = args
            .get(1)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|p| Some([p.get(0)?.as_f64()?, p.get(1)?.as_f64()?]))
            .collect();
        if points.is_empty() {
            return Err("no points".into());
        }
        Ok(Script {
            id,
            link: link.clone(),
            brush: Brush {
                tool,
                radius: num(2).unwrap_or(10.0),
                strength: num(3).unwrap_or(0.5),
                height: num(4),
            },
            points,
            next: 0,
            frames: Vec::new(),
            last: f64::NAN,
            ended: None,
        })
    }

    /// The stroke's frame on `e`: its next point stamped (the first begins it), what changed handed to `changed`
    /// (whole: the stroke's end). After the last point it ends: what it pushed on the undo stack, if anything.
    pub fn frame(
        &mut self,
        e: &mut LandEditor,
        now: f64,
        changed: &mut dyn FnMut(LandRect, bool),
    ) -> Option<Option<u64>> {
        if self.ended.is_some() {
            return None;
        }
        if self.next > 0 {
            self.frames.push(now - self.last);
        }
        self.last = now;
        let [x, z] = self.points.get(self.next).copied().unwrap_or_default();
        self.next += 1;
        let rect = match self.next - 1 {
            0 => e.begin(self.brush, x, z),
            n if n < self.points.len() => e.move_to(x, z, 1.0 / 60.0),
            _ => {
                let id = e.end();
                if let Some(rect) = id.and_then(|id| e.patch(id)).map(|p| p.rect) {
                    changed(rect, true);
                }
                self.ended = Some(id.is_some());
                return Some(id);
            }
        };
        if let Some(rect) = rect {
            changed(rect, false);
        }
        None
    }

    /// The answer: whether it changed the land, the frames' times between its points (ms), the editor's hint.
    pub fn done(self, e: &LandEditor) {
        let r =
            json!({ "changed": self.ended == Some(true), "frames": self.frames, "hint": e.hint });
        answer(&self.link, self.id, Ok(r));
    }
}

/// A read of the land from editor `e`: `stats` (the world's size, the undo stack, what changed since the survey),
/// `sample([[x, z]...])` (each point's `[height, wet, free, cover]`), `findFree(radius, [x, z]?)`,
/// `nearestRoad(x, z, kind?)`.
pub fn read(e: &LandEditor, name: &str, args: &[Value]) -> Result<Value, String> {
    let num = |i: usize| args.get(i).and_then(Value::as_f64);
    let (cols, rows) = (e.land.cols, e.land.rows);
    match name {
        "__land.stats" => {
            let (s, c) = (e.stats(), e.changed());
            Ok(
                json!({ "undo": s.undo, "redo": s.redo, "cols": cols, "rows": rows,
                "changed": { "heights": c.heights, "water": c.water, "cover": c.cover } }),
            )
        }
        "__land.sample" => {
            let cw = cover_span(cols);
            let at = |x: f64, z: f64| {
                let (i, j) = (
                    (x / LAND_CELL).round().clamp(0.0, cols - 1.0),
                    (z / LAND_CELL).round().clamp(0.0, rows - 1.0),
                );
                let (q, r) = (
                    (x / COVER_CELL).floor().clamp(0.0, cw - 1.0),
                    (z / COVER_CELL).floor().clamp(0.0, cover_span(rows) - 1.0),
                );
                let cover = e.land.cover.get((r * cw + q) as usize).copied();
                json!([
                    height_at(&e.land, x, z),
                    wet_at(&e.land, i, j),
                    e.free(i, j),
                    cover
                ])
            };
            Ok(Value::Array(
                args.first()
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|p| at(p[0].as_f64().unwrap_or(0.0), p[1].as_f64().unwrap_or(0.0)))
                    .collect(),
            ))
        }
        "__land.findFree" => {
            let near = args
                .get(1)
                .and_then(|a| Some([a.get(0)?.as_f64()?, a.get(1)?.as_f64()?]));
            Ok(json!(find_free(e, num(0).unwrap_or(10.0), near)))
        }
        "__land.nearestRoad" => Ok(nearest_road(
            e,
            num(0).unwrap_or(0.0),
            num(1).unwrap_or(0.0),
            args.get(2).and_then(Value::as_str),
        )),
        _ => Err(format!("{name}: not here")),
    }
}

/// The nearest point on a road (not a trail nor a bridge's own piece; of `kind` if given) to (`x`, `z`): where, its
/// direction there, its width and how many bridges the land's water made on it.
fn nearest_road(e: &LandEditor, x: f64, z: f64, kind: Option<&str>) -> Value {
    let mut best: Option<(f64, Value)> = None;
    for r in e.roads() {
        let k = serde_json::to_value(
            r.kind
                .unwrap_or(client_base::protocol_town::RoadKind::Street),
        )
        .unwrap_or_default();
        if k == "trail" || kind.is_some_and(|want| k != want) || r.bridge.is_some() {
            continue;
        }
        for p in r.points.windows(2) {
            let ([ax, az], [bx, bz]) = (p[0], p[1]);
            let (dx, dz) = (bx - ax, bz - az);
            let l2 = (dx * dx + dz * dz).max(1e-9);
            let t = (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0);
            let (px, pz) = (ax + dx * t, az + dz * t);
            let d = (x - px).hypot(z - pz);
            if best.as_ref().is_none_or(|(b, _)| d < *b) {
                let l = l2.sqrt();
                let bridges = r.bridges.as_ref().map_or(0, Vec::len);
                best = Some((
                    d,
                    json!({ "at": [px, pz], "along": [dx / l, dz / l], "width": r.width, "bridges": bridges }),
                ));
            }
        }
    }
    best.map_or(Value::Null, |(_, v)| v)
}

/// The nearest point to `near` (else the world's middle) where a brush of `radius` lies wholly on free, dry land.
fn find_free(e: &LandEditor, radius: f64, near: Option<[f64; 2]>) -> Option<[f64; 2]> {
    let (cols, rows) = (e.land.cols as i64, e.land.rows as i64);
    let [cx, cz] = near.unwrap_or([cols as f64 * LAND_CELL / 2.0, rows as f64 * LAND_CELL / 2.0]);
    let r = (radius / LAND_CELL).ceil() as i64;
    let stride = (r as f64 / 2.0).round().max(2.0) as usize;
    let mut best = None;
    let mut best_d = f64::INFINITY;
    for j in (r..rows - r).step_by(stride) {
        for i in (r..cols - r).step_by(stride) {
            let d = (i as f64 * LAND_CELL - cx).hypot(j as f64 * LAND_CELL - cz);
            let clear = || {
                (-r..=r).step_by(2).all(|b| {
                    (-r..=r).step_by(2).all(|a| {
                        let (ii, jj) = ((i + a) as f64, (j + b) as f64);
                        a * a + b * b > r * r || (e.free(ii, jj) >= 1.0 && !wet_at(&e.land, ii, jj))
                    })
                })
            };
            if d < best_d && clear() {
                best = Some([i as f64 * LAND_CELL, j as f64 * LAND_CELL]);
                best_d = d;
            }
        }
    }
    best
}
