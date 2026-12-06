//! `window.__townEditor` on the Rust client (bench builds; D-02's list, U-07D): what `create.mjs`'s edit session reads
//! of the editor (`draft`, `settling`, `state`), its helpers (`bench(name, args)`: `create.mjs`'s `window.__bench`, the
//! same functions over the plan as the TS's, worked out here where the TS imported its modules into the page), the
//! frames between two calls, and the editor's own work per pointer move (`hover`).

use super::{Ed, NewGame};
use client_base::protocol_town::RoadKind;
use client_game::editor::ghosts::lot_box;
use client_game::editor::pick::{PickWhat, Picked, pick};
use client_game::editor::street_live::{LiveContext, StreetOptions, live_street, verdict_of};
use client_game::editor::street_tool::{pull_at, pull_reach};
use client_game::editor::tools::{EditStep, TownEditor};
use client_worldgen::edit::buildup::{
    BuildMode, BuildUpOp, CivicOp, add_civic, area_of_road, build_up, buildings_on, civic_offered,
    clear_buildings, is_town_building, not_built,
};
use client_worldgen::edit::ground::RoadSpot;
use client_worldgen::edit::lots::{LotChoice, LotWhat, can_place};
use client_worldgen::edit::streets::{End, what_goes};
use client_worldgen::edit::villages::{can_move_village, can_place_village};
use client_worldgen::housegen_types::GardenSize;
use client_worldgen::roads::Pt;
use client_worldgen::town_types::{LotSize, NeighbourhoodDraft, SlotKind, Templates};
use serde_json::{Value, json};

/// A point `s` m along a line.
fn point_at(pts: &[Pt], s: f64) -> Pt {
    let mut at = 0.0;
    for w in pts.windows(2) {
        let l = (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]);
        if at + l >= s {
            let f = (s - at) / if l > 0.0 { l } else { 1.0 };
            return [
                w[0][0] + (w[1][0] - w[0][0]) * f,
                w[0][1] + (w[1][1] - w[0][1]) * f,
            ];
        }
        at += l;
    }
    pts.last().copied().unwrap_or([0.0, 0.0])
}

fn length(pts: &[Pt]) -> f64 {
    pts.windows(2)
        .map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]))
        .sum()
}

/// The roads, the main town's first.
fn by_town(d: &NeighbourhoodDraft) -> Vec<usize> {
    let mut order: Vec<usize> = (0..d.roads.len()).collect();
    order.sort_by_key(|&i| usize::from(d.roads[i].area.unwrap_or(9.0) != 0.0));
    order
}

/// What the helpers read: the plan, its templates and content, the screen.
struct Look<'a> {
    ng: &'a NewGame,
    ed: &'a Ed,
    d: std::sync::Arc<NeighbourhoodDraft>,
    t: std::sync::Arc<Templates>,
}

impl Look<'_> {
    /// A ground point (m) on screen (CSS px), at the land's height there; None where the stage is not under it (off the
    /// stage's box, or under a panel).
    fn screen(&self, x: f64, z: f64) -> Option<Value> {
        let [sx, sy] = if self.ng.ui.step == super::Step::Streets {
            // (Step 2: the land stage's, U-07G.)
            let (view, (w, h)) = (&self.ng.land_stage.view, self.ng.land_stage.size());
            view.project([x, view.height_at(x, z), z], w, h)?
        } else {
            let view = self.ng.stage_drawn()?;
            let y = view.land_height(x, z);
            self.ng.stage.project([x, y, z])?
        };
        let [l, t, r, b] = self.ng.stage_css_box();
        if sx < l || sx > r || sy < t || sy > b {
            return None;
        }
        let s = f64::from(self.ng.te.scale);
        let blocked = self.ng.ui.blocks.iter().any(|k| {
            sx >= f64::from(k[0]) * s
                && sx <= f64::from(k[2]) * s
                && sy >= f64::from(k[1]) * s
                && sy <= f64::from(k[3]) * s
        });
        (!blocked).then(|| json!({ "x": sx, "y": sy }))
    }

    fn with(p: Value, more: Value) -> Value {
        let mut p = p;
        if let (Some(o), Value::Object(m)) = (p.as_object_mut(), more) {
            o.extend(m);
        }
        p
    }

    fn centre(&self, s: &client_worldgen::town_types::PlotSlot) -> Pt {
        let r = lot_box(&self.t, s);
        [r.x + r.w / 2.0, r.z + r.d / 2.0]
    }

    fn lot(&self, kind: &str, skip: usize) -> Value {
        let mut n = 0;
        for s in &self.d.slots {
            let ok = if kind == "home" {
                s.kind == SlotKind::House
                    && !matches!(s.lot, Some(LotSize::Farm | LotSize::Terrace))
            } else {
                serde_json::to_value(s.kind)
                    .ok()
                    .and_then(|v| v.as_str().map(|k| k == kind))
                    == Some(true)
            } && s.area.unwrap_or(0.0) == 0.0;
            if !ok {
                continue;
            }
            let [x, z] = self.centre(s);
            if let Some(p) = self.screen(x, z) {
                if n >= skip {
                    return Self::with(p, json!({ "slot": s.index, "name": s.name }));
                }
                n += 1;
            }
        }
        Value::Null
    }

    fn road(&self, with_lots: Option<bool>) -> Value {
        let d = &self.d;
        for (i, r) in d.roads.iter().enumerate() {
            if r.kind == Some(RoadKind::Trail)
                || r.bridge.is_some()
                || r.area.unwrap_or(-1.0) != 0.0
            {
                continue;
            }
            let goes = what_goes(d, &self.t, i as i64);
            if let Some(w) = with_lots
                && goes.as_ref().map_or(true, |g| !g.lots.is_empty() != w)
            {
                continue;
            }
            let l = length(&r.points);
            for f in [0.5, 0.35, 0.65, 0.2, 0.8] {
                let g = point_at(&r.points, l * f);
                let Some(p) = self.screen(g[0], g[1]) else {
                    continue;
                };
                if pick(d, &self.t, g[0], g[1], PickWhat::ALL) == Some(Picked::Road(i)) {
                    let lots = goes.as_ref().map_or(0, |g| g.lots.len());
                    return Self::with(p, json!({ "road": i, "name": r.name, "lots": lots }));
                }
            }
        }
        Value::Null
    }

    fn spots(&self, what: &Value, most: usize) -> Value {
        let d = &self.d;
        let what = if let Some(slot) = what["slot"].as_u64() {
            LotWhat::Slot(slot as usize)
        } else {
            let size = match what["size"].as_str() {
                Some("small") => LotSize::Small,
                Some("large") => LotSize::Large,
                _ => LotSize::Medium,
            };
            LotWhat::New(match what["kind"].as_str() {
                Some("flats") => LotChoice::Flats,
                Some("farm") => LotChoice::Farm,
                _ => LotChoice::House {
                    size,
                    garden: None::<GardenSize>,
                },
            })
        };
        let mut out = Vec::new();
        for i in by_town(d) {
            let r = &d.roads[i];
            if r.kind == Some(RoadKind::Trail) || r.bridge.is_some() {
                continue;
            }
            let l = length(&r.points);
            let mut s = 8.0;
            while s < l - 8.0 && out.len() < most {
                for side in [1, -1] {
                    let Ok(fit) = can_place(
                        d,
                        &self.t,
                        RoadSpot {
                            road: i as i64,
                            s,
                            side,
                        },
                        &what,
                        1.0,
                    ) else {
                        continue;
                    };
                    let (gx, gz) = (fit.x + fit.w / 2.0, fit.z + fit.d / 2.0);
                    if let Some(p) = self.screen(gx, gz) {
                        out.push(Self::with(p, json!({ "gx": gx, "gz": gz })));
                    }
                }
                s += 7.0;
            }
        }
        out.truncate(most);
        Value::Array(out)
    }

    fn ground(&self, x: f64, y: f64) -> Option<Pt> {
        if self.ng.ui.step == super::Step::Streets {
            return self.ng.land_stage.pick(x, y).map(|p| [p[0], p[2]]);
        }
        self.ng.stage.pick(x, y).map(|p| [p[0], p[2]])
    }

    /// A stroke for the zone brush on screen (`create.mjs`'s `zoneStroke`): along a main-town road's side (`beside`, `off`
    /// m from its kerb), else out in the open at least `far` m from every road (dry land, no zone there yet). Its ground
    /// and screen points.
    fn zone_stroke(&self, kind: &str, off: f64, far: f64) -> Value {
        use client_game::editor::layout_api::{UseStamp, layer_of, paint_uses, road_reach};
        use client_worldgen::uses::{USE_CELL, unpack_uses};
        let d = &self.d;
        let dist = road_reach(d);
        let layer = layer_of(d);
        let cells = unpack_uses(&layer);
        let cols = layer.cols;
        // (A point off the grid is no cell: refused as the TS's `!dry` refuses it.)
        let cell = |x: f64, z: f64| {
            let (i, j) = ((x / USE_CELL).floor(), (z / USE_CELL).floor());
            (i >= 0.0 && j >= 0.0 && i < cols && j < layer.rows).then_some((j * cols + i) as usize)
        };
        let dry = |x: f64, z: f64| {
            let stamp = UseStamp { x, z, size: 4.0 };
            paint_uses(
                d,
                &[stamp],
                Some(client_base::render_types::UseKind::Homes),
                None,
            )
            .is_ok()
        };
        let screens = |ground: &[Pt]| -> Option<Vec<Value>> {
            ground.iter().map(|p| self.screen(p[0], p[1])).collect()
        };
        if kind == "beside" {
            for i in by_town(d) {
                let r = &d.roads[i];
                if r.kind == Some(RoadKind::Trail) || r.bridge.is_some() {
                    continue;
                }
                let l = length(&r.points);
                let mut s = 20.0;
                while s + 60.0 < l {
                    for side in [1.0, -1.0] {
                        let ground: Vec<Pt> = [0.0, 20.0, 40.0, 60.0]
                            .iter()
                            .map(|k| {
                                let (p, q) =
                                    (point_at(&r.points, s + k), point_at(&r.points, s + k + 1.0));
                                let n = (q[0] - p[0]).hypot(q[1] - p[1]);
                                let n = if n > 0.0 { n } else { 1.0 };
                                let o = r.width / 2.0 + off;
                                [
                                    p[0] - (q[1] - p[1]) / n * o * side,
                                    p[1] + (q[0] - p[0]) / n * o * side,
                                ]
                            })
                            .collect();
                        let ok = ground.iter().all(|&[x, z]| {
                            cell(x, z).is_some_and(|k| cells[k] == 0 && dist[k] <= 30.0)
                                && dry(x, z)
                        });
                        if let Some(sc) = ok.then(|| screens(&ground)).flatten() {
                            return json!({ "road": r.name, "ground": ground, "screens": sc });
                        }
                    }
                    s += 15.0;
                }
            }
            return Value::Null;
        }
        let mut z = 40.0;
        while z < d.depth - 40.0 {
            let mut x = 40.0;
            while x < d.width - 80.0 {
                let ground: Vec<Pt> = [0.0, 15.0, 30.0].iter().map(|k| [x + k, z]).collect();
                let ok = ground.iter().all(|&[gx, gz]| {
                    cell(gx, gz).is_some_and(|k| f64::from(dist[k]) >= far && cells[k] == 0)
                        && dry(gx, gz)
                });
                if let Some(sc) = ok.then(|| screens(&ground)).flatten() {
                    return json!({ "ground": ground, "screens": sc });
                }
                x += 12.0;
            }
            z += 12.0;
        }
        Value::Null
    }

    /// The plan's zones (`create.mjs`'s `zones`): cells of each use, the cells hatched, the summary, the zones' hash.
    fn zones(&self) -> Value {
        use client_game::editor::layout_api::{hatched, summary_line, uses_summary};
        use client_worldgen::uses::{unpack_uses, uses_hash};
        let d = &self.d;
        let layer = d.open.as_ref().and_then(|o| o.uses.as_ref());
        let mut count = [0usize; 6];
        for c in layer.map(unpack_uses).unwrap_or_default() {
            if let Some(n) = count.get_mut(usize::from(c)) {
                *n += 1;
            }
        }
        let hatch: usize = hatched(d).iter().map(|&v| usize::from(v)).sum();
        json!({
            "zoned": count[1..].iter().sum::<usize>(), "homes": count[1], "hatched": hatch,
            "summary": summary_line(&uses_summary(d, None)), "hash": uses_hash(layer),
        })
    }

    /// A street for the Street tool to draw (`create.mjs`'s `stroke`).
    fn stroke(&self, what: &str, skip: usize, area: Option<i64>) -> Value {
        let d = &self.d;
        let ctx = LiveContext::new(d, &self.t);
        let live = |pts: &[Pt]| live_street(d, &ctx, pts, StreetOptions::of(RoadKind::Street));
        let mut found: Vec<(f64, Value)> = Vec::new();
        let red = |v: &client_game::editor::street_live::LiveStreet| {
            v.stretches
                .iter()
                .filter(|x| x.tone == client_game::editor::street_live::StretchTone::Bad)
                .map(|x| x.to - x.from)
                .sum::<f64>()
        };
        let content = self.ed.content();
        let judge =
            |pts: &[Pt]| -> Option<(client_game::editor::street_live::LiveStreet, Option<f64>)> {
                let v = live(pts);
                if area.is_some_and(|a| v.area != a) {
                    return None;
                }
                if what == "tight" {
                    return (v.why.as_deref() == Some("it bends tighter than 9 m"))
                        .then_some((v, None));
                }
                if what == "steep" {
                    if !v.steep
                        || v.why.is_some()
                        || !v.bridges.is_empty()
                        || (v.open.is_some() && !v.reached)
                    {
                        return None;
                    }
                    let e = verdict_of(
                        d,
                        &self.t,
                        &content,
                        pts,
                        StreetOptions::of(RoadKind::Street),
                        1.0,
                    );
                    return e.is_ok().then_some((v, None));
                }
                if v.why.is_some()
                    || !v.reached
                    || !matches!(v.end, Some(End::Join(_)))
                    || (what == "bridge") != !v.bridges.is_empty()
                {
                    return None;
                }
                let t0 = client_web::worker::now();
                let e = verdict_of(
                    d,
                    &self.t,
                    &content,
                    pts,
                    StreetOptions::of(RoadKind::Street),
                    1.0,
                );
                let ms = client_web::worker::now() - t0;
                match e {
                    Ok(m) if what != "join" || m.cleared.is_empty() => Some((v, Some(ms))),
                    _ => None,
                }
            };
        let add = |p: Pt, v: Pt, k: f64| [p[0] + v[0] * k, p[1] + v[1] * k];
        for i in by_town(d) {
            let r = &d.roads[i];
            if r.kind == Some(RoadKind::Trail) || r.bridge.is_some() {
                continue;
            }
            let l = length(&r.points);
            let mut s = 20.0;
            while s < l - 20.0 {
                let (p, q) = (point_at(&r.points, s), point_at(&r.points, s + 1.0));
                let ll = (q[0] - p[0]).hypot(q[1] - p[1]);
                let ll = if ll > 0.0 { ll } else { 1.0 };
                let tq = [(q[0] - p[0]) / ll, (q[1] - p[1]) / ll];
                for side in [1.0, -1.0] {
                    let n = [-tq[1] * side, tq[0] * side];
                    let from = add(p, n, r.width / 2.0 + 3.0);
                    let tries: Vec<Vec<Pt>> = if what == "tight" {
                        [34.0, 50.0, 70.0, 90.0]
                            .iter()
                            .map(|o| {
                                vec![
                                    from,
                                    add(from, n, *o),
                                    add(add(from, n, *o), tq, 9.0),
                                    add(from, n, o + 16.0),
                                ]
                            })
                            .collect()
                    } else {
                        let lens: &[f64] = if what == "steep" {
                            &[30.0, 40.0, 60.0, 90.0, 120.0, 160.0, 200.0]
                        } else {
                            &[60.0, 90.0, 120.0, 160.0, 200.0, 260.0, 320.0]
                        };
                        lens.iter()
                            .map(|len| vec![from, add(from, n, *len)])
                            .collect()
                    };
                    for tried in tries {
                        let Some((v, _)) = judge(&tried) else {
                            continue;
                        };
                        let mut clicks = tried.clone();
                        if matches!(what, "join" | "join-any" | "bridge")
                            || (what == "steep" && v.reached)
                        {
                            let (a, b) = (tried[0], tried[1]);
                            let e = *v.line.last().unwrap_or(&b);
                            let u = [b[0] - a[0], b[1] - a[1]];
                            let f = ((e[0] - a[0]) * u[0] + (e[1] - a[1]) * u[1])
                                / (u[0] * u[0] + u[1] * u[1]);
                            clicks = vec![a, add(a, u, f / 2.0), add(a, u, f)];
                        }
                        let screens: Option<Vec<Value>> =
                            clicks.iter().map(|g| self.screen(g[0], g[1])).collect();
                        let Some(screens) = screens else { continue };
                        let xy = |v: &Value| {
                            [
                                v["x"].as_f64().unwrap_or(0.0),
                                v["y"].as_f64().unwrap_or(0.0),
                            ]
                        };
                        let back: Option<Vec<Pt>> = if what == "tight" {
                            self.as_clicked(&screens.iter().map(xy).collect::<Vec<_>>(), &ctx)
                        } else {
                            screens
                                .iter()
                                .map(|p| {
                                    let [x, y] = xy(p);
                                    self.ground(x, y)
                                })
                                .collect()
                        };
                        let Some(back) = back else { continue };
                        let Some((w, ms)) = judge(&back) else {
                            continue;
                        };
                        let one = json!({
                            "road": r.name, "ground": back, "screens": screens, "verdictMs": ms, "bridges": w.bridges,
                            "why": w.why, "slope": w.slope, "reached": w.reached, "red": red(&w),
                        });
                        if what == "steep" {
                            found.push((red(&w), one));
                            if found.len() >= 40 {
                                break;
                            }
                            continue;
                        }
                        return one;
                    }
                }
                s += 9.0;
            }
        }
        found.sort_by(|a, b| b.0.total_cmp(&a.0));
        found.into_iter().nth(skip).map_or(Value::Null, |f| f.1)
    }

    /// The points the Street tool takes from clicks at `screens`, its magnet pulling them as it does; None where it
    /// would pull a later one or two clicks would make a double click.
    fn as_clicked(&self, screens: &[[f64; 2]], ctx: &LiveContext) -> Option<Vec<Pt>> {
        let d = &self.d;
        let mut pts: Vec<Pt> = Vec::new();
        for (k, p) in screens.iter().enumerate() {
            if k > 0 && (p[0] - screens[k - 1][0]).hypot(p[1] - screens[k - 1][1]) < 10.0 {
                return None;
            }
            let (g, a, b) = (
                self.ground(p[0], p[1])?,
                self.ground(p[0] - 4.0, p[1])?,
                self.ground(p[0] + 4.0, p[1])?,
            );
            let per_px = self
                .ed
                .scale(p[0], p[1])
                .unwrap_or_else(|| (b[0] - a[0]).hypot(b[1] - a[1]) / 8.0);
            let (at, pull) = pull_at(
                d,
                g,
                pull_reach(per_px),
                RoadKind::Street,
                pts.first().copied().filter(|_| k > 0),
            );
            if k > 0 && pull.is_some() {
                let mut with = pts.clone();
                with.push(at);
                // (A later click pulled onto a road where the street through it may be drawn: it would end there.)
                live_street(d, ctx, &with, StreetOptions::of(RoadKind::Street))
                    .why
                    .as_ref()?;
            }
            pts.push(if k > 0 { g } else { at });
        }
        Some(pts)
    }

    fn buildable(&self, town: bool, mode: &str) -> Value {
        let d = &self.d;
        let mode = match mode {
            "homes" => BuildMode::Homes,
            "buildings" => BuildMode::Buildings,
            _ => BuildMode::Both,
        };
        let mut best: Option<(i64, Value)> = None;
        let mut tried = 0;
        for (i, r) in d.roads.iter().enumerate() {
            let a = area_of_road(d, i);
            if (if town { a != 0 } else { a < 1 }) || not_built(d, i).is_some() {
                continue;
            }
            let l = length(&r.points);
            let mut at = None;
            for f in [0.5, 0.35, 0.65, 0.2, 0.8] {
                let g = point_at(&r.points, l * f);
                if let Some(p) = self.screen(g[0], g[1])
                    && pick(d, &self.t, g[0], g[1], PickWhat::ALL) == Some(Picked::Road(i))
                {
                    at = Some(p);
                    break;
                }
            }
            let Some(at) = at else { continue };
            let cleared = clear_buildings(d, &self.t, i);
            let bare = cleared.as_ref().map_or(&**d, |m| &m.draft);
            let Ok(e) = build_up(
                bare,
                &self.t,
                &self.ed.content(),
                BuildUpOp {
                    road: i,
                    mode,
                    seed: 1.0,
                },
            ) else {
                continue;
            };
            let buildings = buildings_on(&e.draft, &self.t, i).len() as i64
                - buildings_on(bare, &self.t, i).len() as i64;
            let homes = e.draft.slots.len() as i64 - bare.slots.len() as i64;
            if best.as_ref().is_none_or(|(b, _)| buildings > *b) {
                best = Some((
                    buildings,
                    Self::with(
                        at,
                        json!({ "road": i, "name": r.name, "area": a, "buildings": buildings, "homes": homes }),
                    ),
                ));
            }
            tried += 1;
            if tried >= 14 {
                break;
            }
        }
        best.map_or(Value::Null, |b| b.1)
    }

    fn civic_spots(&self, most: usize) -> Value {
        let d = &self.d;
        let content = self.ed.content();
        let mut out = Vec::new();
        for (i, r) in d.roads.iter().enumerate() {
            let a = area_of_road(d, i);
            if a < 1 || not_built(d, i).is_some() {
                continue;
            }
            let Some(first) = civic_offered(d, a).into_iter().next() else {
                continue;
            };
            let l = length(&r.points);
            let mut s = 10.0;
            while s < l - 10.0 && out.len() < most {
                for side in [1, -1] {
                    let op = CivicOp {
                        civic: first.civic,
                        road: i,
                        s,
                        side,
                        seed: 1.0,
                    };
                    let Ok(e) = add_civic(d, &self.t, &content, op) else {
                        continue;
                    };
                    let Some(lot) = e.draft.slots.last() else {
                        continue;
                    };
                    let c = self.centre(lot);
                    let g = point_at(&r.points, s);
                    if let Some(p) = self.screen((g[0] + c[0]) / 2.0, (g[1] + c[1]) / 2.0) {
                        let name = d
                            .open
                            .as_ref()
                            .and_then(|o| o.areas.get(a as usize))
                            .map(|x| x.name.clone());
                        out.push(Self::with(
                            p,
                            json!({ "area": a, "village": name, "civic": first.label }),
                        ));
                    }
                }
                s += 3.0;
            }
        }
        Value::Array(out)
    }

    fn village_spots(&self, swap: bool) -> Value {
        let d = &self.d;
        let mut out = Vec::new();
        let t0 = client_web::worker::now();
        let (mut n, mut fits) = (0, 0);
        let mut z = 60.0;
        while z < d.depth - 60.0 {
            let mut x = 60.0;
            while x < d.width - 60.0 {
                n += 1;
                if can_place_village(d, &self.t, x, z, swap).is_ok() {
                    fits += 1;
                    if let Some(p) = self.screen(x, z) {
                        out.push(Self::with(p, json!({ "gx": x, "gz": z })));
                    }
                }
                x += 20.0;
            }
            z += 20.0;
        }
        let each = (client_web::worker::now() - t0) / f64::from(n.max(1));
        let (cx, cy) = (self.ng.te.canvas.0 / 2.0, self.ng.te.canvas.1 / 2.0);
        let dist = |v: &Value| {
            (v["x"].as_f64().unwrap_or(0.0) - cx).hypot(v["y"].as_f64().unwrap_or(0.0) - cy)
        };
        out.sort_by(|a, b| dist(a).total_cmp(&dist(b)));
        out.truncate(16);
        let world = format!(
            "{} {} m, {} areas",
            d.world.as_ref().map(|w| w.kind.clone()).unwrap_or_default(),
            d.width,
            d.open.as_ref().map_or(0, |o| o.areas.len())
        );
        json!({ "spots": out, "each": each, "fits": fits, "world": world })
    }

    fn village(&self, area: usize) -> Value {
        let d = &self.d;
        let Some(a) = d.open.as_ref().and_then(|o| o.areas.get(area)) else {
            return Value::Null;
        };
        for fz in [0.5, 0.3, 0.7, 0.15, 0.85] {
            for fx in [0.5, 0.3, 0.7, 0.15, 0.85] {
                let (gx, gz) = (a.x + a.w * fx, a.z + a.d * fz);
                if pick(d, &self.t, gx, gz, PickWhat::ALL) != Some(Picked::Village(area)) {
                    continue;
                }
                if let Some(p) = self.screen(gx, gz) {
                    return Self::with(p, json!({ "gx": gx, "gz": gz, "name": a.name }));
                }
            }
        }
        Value::Null
    }

    fn village_moves(&self, area: i64, gx: f64, gz: f64) -> Value {
        let mut out = Vec::new();
        let mut k = 6.0;
        while k <= 24.0 && out.len() < 8 {
            for (ux, uz) in [
                (1.0, 0.0),
                (-1.0, 0.0),
                (0.0, 1.0),
                (0.0, -1.0),
                (1.0, 1.0),
                (-1.0, 1.0),
                (1.0, -1.0),
                (-1.0, -1.0),
            ] {
                let (dx, dz) = (ux * k * 10.0, uz * k * 10.0);
                if can_move_village(&self.d, &self.t, area, dx, dz).is_err() {
                    continue;
                }
                if let Some(p) = self.screen(gx + dx, gz + dz) {
                    out.push(Self::with(p, json!({ "dx": dx, "dz": dz })));
                }
            }
            k += 2.0;
        }
        Value::Array(out)
    }

    fn built(&self) -> Value {
        let d = &self.d;
        json!({
            "buildings": d.slots.iter().filter(|s| is_town_building(s)).count(),
            "places": d.open.as_ref().and_then(|o| o.places.as_ref()).map_or(0, Vec::len),
            "lots": d.slots.len(),
        })
    }
}

impl NewGame {
    /// The game drawing the stage's town now.
    fn stage_drawn(&self) -> Option<&super::super::super::lot_view::LotView> {
        self.stage.drawn()
    }

    /// A call of `window.__townEditor.<name>(args)`: answered from the editor of the step on screen.
    pub fn editor_hook(&mut self, name: &str, args: &str) -> Result<Value, String> {
        let args: Vec<Value> = serde_json::from_str(args).unwrap_or_default();
        let method = name.strip_prefix("__townEditor.").unwrap_or(name);
        if method == "startFrames" {
            self.te.frames = Some(Vec::new());
            return Ok(Value::Null);
        }
        if method == "stopFrames" {
            let mut f = self.te.frames.take().unwrap_or_default();
            f.sort_by(f64::total_cmp);
            let q = |k: f64| {
                f.get(((f.len() as f64 * k) as usize).min(f.len().saturating_sub(1)))
                    .copied()
                    .unwrap_or(0.0)
            };
            return Ok(
                json!({ "frames": f.len(), "p50": q(0.5), "p95": q(0.95), "max": f.last().copied().unwrap_or(0.0) }),
            );
        }
        let Some(e) = self.te.edit.as_ref() else {
            return Err("no town editor is up (New game's steps 2 and 3)".into());
        };
        let ed = &e.ed;
        if !ed.ready() {
            return Err("the town editor has no town yet".into());
        }
        let look = Look {
            ng: self,
            ed,
            d: ed.draft(),
            t: ed.t(),
        };
        Ok(match method {
            "draft" => serde_json::to_value(&*look.d).map_err(|e| e.to_string())?,
            "settling" => json!(ed.settling()),
            "state" => self.editor_state(ed),
            "bench" => {
                let what = args.first().and_then(Value::as_str).unwrap_or_default();
                let a: Vec<Value> = args
                    .get(1)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let num = |i: usize| a.get(i).and_then(Value::as_f64);
                match what {
                    "lot" => look.lot(
                        a.first().and_then(Value::as_str).unwrap_or("home"),
                        num(1).unwrap_or(0.0) as usize,
                    ),
                    "road" => look.road(a.first().and_then(Value::as_bool)),
                    "spots" => look.spots(
                        a.first().unwrap_or(&Value::Null),
                        num(1).unwrap_or(12.0) as usize,
                    ),
                    "stroke" => look.stroke(
                        a.first().and_then(Value::as_str).unwrap_or("join"),
                        num(1).unwrap_or(0.0) as usize,
                        num(2).map(|v| v as i64),
                    ),
                    "buildable" => look.buildable(
                        a.first().and_then(Value::as_str) == Some("town"),
                        a.get(1).and_then(Value::as_str).unwrap_or("both"),
                    ),
                    "civicSpots" => look.civic_spots(num(0).unwrap_or(30.0) as usize),
                    "villageSpots" => {
                        look.village_spots(a.first().and_then(Value::as_bool).unwrap_or(false))
                    }
                    "village" => look.village(num(0).unwrap_or(0.0) as usize),
                    "villageMoves" => look.village_moves(
                        num(0).unwrap_or(0.0) as i64,
                        num(1).unwrap_or(0.0),
                        num(2).unwrap_or(0.0),
                    ),
                    "built" => look.built(),
                    "zoneStroke" => look.zone_stroke(
                        a.first().and_then(Value::as_str).unwrap_or("beside"),
                        num(1).unwrap_or(14.0),
                        num(2).unwrap_or(46.0),
                    ),
                    "zones" => look.zones(),
                    // (Where a ground point is on screen, if the stage is under it.)
                    "screen" => look
                        .screen(num(0).unwrap_or(0.0), num(1).unwrap_or(0.0))
                        .unwrap_or(Value::Null),
                    // (What a press at a screen point would pick: the ground there and the thing.)
                    "pick" => {
                        let (x, y) = (num(0).unwrap_or(0.0), num(1).unwrap_or(0.0));
                        let g = look.ground(x, y);
                        let p = g.and_then(|g| pick(&look.d, &look.t, g[0], g[1], PickWhat::ALL));
                        json!({ "ground": g, "picked": format!("{p:?}"), "stroke": e.stroke })
                    }
                    other => return Err(format!("no __bench.{other} on the Rust client")),
                }
            }
            "hover" => {
                // The editor's own work per pointer move along the points given, as the TS's loops time `tool.hover`.
                let pts: Vec<[f64; 2]> = args
                    .first()
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|p| {
                                [
                                    p["x"].as_f64().unwrap_or(0.0),
                                    p["y"].as_f64().unwrap_or(0.0),
                                ]
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                return Ok(self.hover_times(&pts));
            }
            other => return Err(format!("no __townEditor.{other} on the Rust client")),
        })
    }

    /// What `create.mjs`'s `__bench.state()` reads.
    fn editor_state(&self, ed: &Ed) -> Value {
        let d = ed.draft();
        let step = if ed.step() == EditStep::Layout {
            "layout"
        } else {
            "build"
        };
        let areas: Vec<Value> = d
            .open
            .as_ref()
            .map(|o| {
                o.areas
                    .iter()
                    .map(|a| json!({ "name": a.name, "x": a.x, "z": a.z }))
                    .collect()
            })
            .unwrap_or_default();
        let shown = ed
            .shown_town()
            .map_or(0, |(s, _)| s.open.as_ref().map_or(0, |o| o.areas.len()));
        let issues = ed.issues();
        let selected = match ed.selected() {
            Some(Picked::Lot(s)) => json!({ "kind": "lot", "slot": s }),
            Some(Picked::Road(r)) => json!({ "kind": "road", "road": r }),
            Some(Picked::Village(a)) => json!({ "kind": "village", "area": a }),
            Some(Picked::Town) => json!({ "kind": "town" }),
            None => Value::Null,
        };
        let timings: Vec<Value> = ed
            .timings()
            .iter()
            .map(|t| json!({ "settle": t.settle, "show": t.show, "fromEdit": t.from_edit }))
            .collect();
        let edited = if ed.step() == EditStep::Layout {
            self.te.kept.layout.is_some() && ed.edits() > 0
        } else {
            self.te.kept.world_edited
        };
        json!({
            "step": step, "hint": ed.hint_line(), "note": ed.note.as_ref().map(|n| n.0.clone()), "settling": ed.settling(),
            "timings": timings, "blocking": issues.blocking.iter().map(|i| i.text.clone()).collect::<Vec<_>>(),
            "warnings": issues.warnings.len(), "edits": ed.edits(), "selected": selected, "slots": d.slots.len(),
            "roads": d.roads.len(), "areas": areas, "shownAreas": shown, "edited": edited,
            "worldKey": self.world.as_ref().map(|w| w.1.clone()),
            "ghosts": ed.host.drawn.as_ref().map(|g| json!({ "roads": g.roads.len(), "lots": g.lots.len(), "boxes": g.boxes.len() })),
            "moving": self.ui.moving, "moveGhost": self.mv.ghost, "behind": self.stage.behind(),
            "layoutEdits": self.te.kept.layout.as_ref().map(|k| k.1.edits()),
            "layoutRoads": self.te.kept.layout.as_ref().map(|k| k.1.draft().roads.len()),
        })
    }

    /// The editor's own work per pointer move along `pts` (5 times over, a pixel apart): ms each, median, p95, most.
    fn hover_times(&mut self, pts: &[[f64; 2]]) -> Value {
        let mut times = Vec::new();
        self.with_editor(|ed, _| {
            for k in 0..5 {
                for p in pts {
                    let t0 = client_web::worker::now();
                    ed.stage_hover(p[0] + f64::from(k), p[1]);
                    times.push(client_web::worker::now() - t0);
                }
            }
        });
        times.sort_by(f64::total_cmp);
        let n = times.len();
        let q = |k: f64| {
            times
                .get(((n as f64 * k) as usize).min(n.saturating_sub(1)))
                .copied()
                .unwrap_or(0.0)
        };
        json!({ "each": times.iter().sum::<f64>() / n.max(1) as f64, "median": q(0.5), "p95": q(0.95), "max": times.last().copied().unwrap_or(0.0) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn points_along_a_line() {
        let line = [[0.0, 0.0], [10.0, 0.0], [10.0, 10.0]];
        assert_eq!(length(&line), 20.0);
        assert_eq!(point_at(&line, 5.0), [5.0, 0.0]);
        assert_eq!(point_at(&line, 15.0), [10.0, 5.0]);
        assert_eq!(point_at(&line, 99.0), [10.0, 10.0]);
    }
}
