//! What a layout is keyed by, and laying it out again when its world changed.

use super::*;

impl<'w> LandscapeLayout<'w> {
    /// Whether `world` is another town on the land this landscape was laid out for, which it can take on in place
    /// (`relayout`).
    pub fn can_relay(&self, world: &WorldStructure) -> bool {
        self.surface.is_some()
            && world
                .meta
                .as_ref()
                .and_then(|m| m.land.as_ref())
                .is_some_and(|l| l.seeded == "follow")
            && Self::relay_key(world) == Self::relay_key(self.laid_out)
    }

    /// Whether `world` lays out the same town as the one laid out (the same land, roads and lots).
    pub fn same_layout(&self, world: &WorldStructure) -> bool {
        let a = self.laid_out;
        let land = |w: &WorldStructure| w.meta.as_ref().and_then(|m| m.land.clone());
        let (la, lb) = (land(a), land(world));
        if la != lb {
            return false;
        }
        let rects = |w: &WorldStructure| {
            w.plots
                .iter()
                .map(|p| [p.x, p.z, p.w, p.d])
                .collect::<Vec<_>>()
        };
        let roads = |w: &WorldStructure| {
            w.meta
                .as_ref()
                .and_then(|m| m.roads.clone())
                .unwrap_or_default()
        };
        a.plots.len() == world.plots.len() && rects(a) == rects(world) && roads(a) == roads(world)
    }

    /// `base_key` without the roads: what another town on the same land keeps (`can_relay`).
    pub fn relay_key(world: &WorldStructure) -> String {
        let meta = world.meta.as_ref();
        let look = meta.and_then(|m| m.world.as_ref());
        let options = look
            .and_then(|l| l.options.as_ref())
            .map(|o| {
                format!(
                    ":o{}",
                    canonical_json(&serde_json::to_value(o).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        let relief = meta
            .and_then(|m| m.relief.as_ref())
            .map(|r| format!(":r{}", relief_sum(r.cols, r.rows, &r.h)))
            .unwrap_or_default();
        let look = look
            .map(|l| {
                format!(
                    ":{}:{}",
                    l.kind,
                    canonical_json(&serde_json::to_value(&l.landscape).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        format!(
            "{}:{}x{}:{}{look}{options}{relief}",
            js::number_to_string(meta.and_then(|m| m.seed).unwrap_or(1.0)),
            js::number_to_string(world.width),
            js::number_to_string(ground_depth(world)),
            meta.and_then(|m| m.name.as_deref()).unwrap_or("")
        )
    }

    /// Identity of a town's landscape (built once per town and kept while it is shown). A world with a height field is
    /// told by `:L`, not by its zones or its field's contents.
    pub fn key(world: &WorldStructure) -> String {
        let meta = world.meta.as_ref();
        if meta.is_some_and(|m| m.land.is_some()) {
            return format!("{}:L", Self::base_key(world));
        }
        let zones = meta
            .and_then(|m| m.zones.as_ref())
            .map(|z| format!(":z{}", z.len()))
            .unwrap_or_default();
        format!("{}{zones}", Self::base_key(world))
    }

    /// `key` without the zones and the height field.
    pub fn base_key(world: &WorldStructure) -> String {
        let meta = world.meta.as_ref();
        let look = meta.and_then(|m| m.world.as_ref());
        let mut streets: Vec<String> = meta
            .and_then(|m| m.streets.as_ref())
            .into_iter()
            .flatten()
            .map(|s| js::number_to_string(s.z))
            .collect();
        streets.extend(
            meta.and_then(|m| m.roads.as_ref())
                .into_iter()
                .flatten()
                .map(|r| {
                    let p = r
                        .points
                        .first()
                        .map(|p| {
                            format!(
                                "{},{}",
                                js::number_to_string(p[0]),
                                js::number_to_string(p[1])
                            )
                        })
                        .unwrap_or_default();
                    format!("{p}:{}", r.points.len())
                }),
        );
        let options = look
            .and_then(|l| l.options.as_ref())
            .map(|o| {
                format!(
                    ":o{}",
                    canonical_json(&serde_json::to_value(o).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        let relief = meta
            .and_then(|m| m.relief.as_ref())
            .map(|r| format!(":r{}", relief_sum(r.cols, r.rows, &r.h)))
            .unwrap_or_default();
        let look = look
            .map(|l| {
                format!(
                    ":{}:{}",
                    l.kind,
                    canonical_json(&serde_json::to_value(&l.landscape).unwrap_or(Value::Null))
                )
            })
            .unwrap_or_default();
        format!(
            "{}:{}x{}:{}:{}{look}{options}{relief}",
            js::number_to_string(meta.and_then(|m| m.seed).unwrap_or(1.0)),
            js::number_to_string(world.width),
            js::number_to_string(ground_depth(world)),
            meta.and_then(|m| m.name.as_deref()).unwrap_or(""),
            streets.join(",")
        )
    }

    /// Takes on another town on the same land (`can_relay`): its roads and lots, and its land. Says what its drawing
    /// must do again: the samples whose drawn land changed and the box (m) its roads, lots, buildings or land changed
    /// in; None: nothing.
    pub fn relayout(&mut self, world: &'w WorldStructure) -> Option<Relaid> {
        let before = self.laid_out;
        let field = self.height_field().cloned();
        let drawn = self.terrain_field.clone();
        // (Its measures kept for the same land: `adopt_land`.)
        self.measured = field.clone().map(|f| {
            let m = Measures {
                wet_sd: self.wet_sd.take(),
                edge_wet: self.edge_wet.take(),
                edge_rims: self.edge_rims.take(),
                exits: std::mem::take(&mut self.exits),
                round: std::mem::take(&mut self.round),
                field_water: self.field_water,
                field_top: self.field_top,
                cover_seen: self.cover_seen.take(),
                field_zones: self.field_zones.take(),
            };
            (f, self.built.is_some(), m)
        });
        self.laid_out = world;
        let big = world
            .meta
            .as_ref()
            .and_then(|m| m.world.as_ref())
            .is_some_and(|l| l.size == Some(WorldSize::Big));
        self.built = big.then(|| Self::built_field(world, self.w, self.d));
        self.passes = town_exits(world);
        self.set_land(None);
        self.measured = None;
        self.roads = self.lay_roads(world);
        let now = self.height_field()?;
        let (cols, rows) = (now.cols, now.rows);
        let (mut i0, mut j0, mut i1, mut j1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        let mut take = |i: f64, j: f64| {
            i0 = i0.min(i);
            j0 = j0.min(j);
            i1 = i1.max(i + 1.0);
            j1 = j1.max(j + 1.0);
        };
        let same = field
            .as_ref()
            .is_some_and(|f| f.cols == cols && f.rows == rows);
        let terrain = self.terrain_field.as_ref();
        for k in 0..(cols * rows) as usize {
            let moved = match (&field, &drawn, terrain) {
                (Some(f), Some(dr), Some(t)) if same => {
                    (f64::from(dr[k]) - f64::from(t[k])).abs() > 1e-3
                        || f.h[k] != now.h[k]
                        || f.wl[k] != now.wl[k]
                }
                _ => true,
            };
            if moved {
                take((k as f64) % cols, (k as f64 / cols).floor());
            }
        }
        if let Some(f) = field
            .as_ref()
            .filter(|f| same && f.cover.len() == now.cover.len())
        {
            let cw = ((cols * LAND_CELL) / COVER_CELL).ceil();
            for k in 0..now.cover.len() {
                if f.cover[k] == now.cover[k] {
                    continue;
                }
                let (x, z) = (
                    (k as f64 % cw) * COVER_CELL,
                    (k as f64 / cw).floor() * COVER_CELL,
                );
                take((x / LAND_CELL).floor(), (z / LAND_CELL).floor());
                take(
                    (cols - 1.0).min(((x + COVER_CELL) / LAND_CELL).ceil()),
                    (rows - 1.0).min(((z + COVER_CELL) / LAND_CELL).ceil()),
                );
            }
        }
        let mut bx = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let mut add = |x0: f64, z0: f64, x1: f64, z1: f64| {
            bx[0] = bx[0].min(x0);
            bx[1] = bx[1].min(z0);
            bx[2] = bx[2].max(x1);
            bx[3] = bx[3].max(z1);
        };
        let roads_of = |w: &WorldStructure| {
            w.meta
                .as_ref()
                .and_then(|m| m.roads.clone())
                .unwrap_or_default()
        };
        for (a, b) in [(before, world), (world, before)] {
            let others = roads_of(b);
            for r in roads_of(a) {
                if others.contains(&r) {
                    continue;
                }
                let m = r.width / 2.0 + ROAD_VERGE + RELAY_REACH;
                for [x, z] in &r.points {
                    add(x - m, z - m, x + m, z + m);
                }
            }
            for p in &a.plots {
                if !b
                    .plots
                    .iter()
                    .any(|q| q.x == p.x && q.z == p.z && q.w == p.w && q.d == p.d)
                {
                    add(
                        p.x - RELAY_REACH,
                        p.z - RELAY_REACH,
                        p.x + p.w + RELAY_REACH,
                        p.z + p.d + RELAY_REACH,
                    );
                }
            }
        }
        if bx[0] <= bx[2] {
            take(
                0f64.max((bx[0] / LAND_CELL).floor()),
                0f64.max((bx[1] / LAND_CELL).floor()),
            );
            take(
                (cols - 1.0).min((bx[2] / LAND_CELL).ceil()),
                (rows - 1.0).min((bx[3] / LAND_CELL).ceil()),
            );
        }
        if i0 > i1 {
            return None;
        }
        let rect = LandRect {
            i0: i0.max(0.0),
            j0: j0.max(0.0),
            i1: i1.min(cols),
            j1: j1.min(rows),
        };
        Some(Relaid {
            rect,
            bx: [
                rect.i0 * LAND_CELL - RELAY_REACH,
                rect.j0 * LAND_CELL - RELAY_REACH,
                rect.i1 * LAND_CELL + RELAY_REACH,
                rect.j1 * LAND_CELL + RELAY_REACH,
            ],
        })
    }
}
