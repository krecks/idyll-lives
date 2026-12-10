//! Where the water's edge runs: shores, seas, valleys' floors and what is drawn of them.

use super::*;

impl<'w> LandscapeLayout<'w> {
    /// Whether mountains rise round the town (the haze is thinner, so they're seen).
    pub fn mountainous(&self) -> bool {
        self.land.mountains.is_some_and(|m| m != 0.0)
    }

    /// Whether there is a sea or a lake (a big world's: water zones; with a height field, its water too).
    pub fn watered(&self) -> bool {
        self.drawn_watered || (self.height_field().is_some() && self.field_water.any)
    }

    /// Whether the water sheet at the sea's level is drawn.
    pub fn sea_sheet(&self) -> bool {
        self.drawn_watered || (self.height_field().is_some() && self.field_water.sea)
    }

    /// Metres past the shoreline of the sea or the lake (above 0 in the water, below 0 on land); -Infinity without water.
    pub fn water_edge(&self, x: f64, z: f64) -> f64 {
        let Some(field) = self.height_field() else {
            return self.drawn_water_edge(x, z);
        };
        let mut e = wet_edge_at(
            field,
            self.wet_sd.as_deref(),
            x,
            z,
            self.edge_wet.as_deref(),
        );
        if x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            return self.shore_in(x, z, e);
        }
        let (cx, cz) = (self.w.min(x.max(0.0)), self.d.min(z.max(0.0)));
        let out = libm::hypot(x - cx, z - cz);
        let k = smoothstep(0.0, ROUND_IN, out);
        let grid = if k > 0.0 && edge_water_at(field, self.edge_wet.as_deref(), x, z) != EDGE_POND {
            self.past_water()
        } else {
            None
        };
        if let Some((grid, metres)) = grid {
            let g = water_grid_at(grid, x, z);
            let own = if g > e {
                e + (g - e)
                    * self.sea_past(
                        grid,
                        cx + ((x - cx) / out) * ROUND_IN,
                        cz + ((z - cz) / out) * ROUND_IN,
                    )
            } else {
                e
            };
            e = own + (water_grid_at(metres, x, z) - own) * k;
        }
        self.down_valleys(x, z, e)
    }

    /// The field's water's edge `e` at (x, z) inside the world, within `BLEND_IN` m of its edge drawn into the water
    /// rounded past it where that is wetter.
    fn shore_in(&self, x: f64, z: f64, e: f64) -> f64 {
        let (dx0, dz0, dx1, dz1) = (x, z, self.w - x, self.d - z);
        let d = dx0.min(dz0).min(dx1).min(dz1);
        if d >= BLEND_IN || self.wet_sd.is_none() {
            return e;
        }
        let (px, pz) = if d == dx0 {
            (-ROUND_IN, z)
        } else if d == dz0 {
            (x, -ROUND_IN)
        } else if d == dx1 {
            (self.w + ROUND_IN, z)
        } else {
            (x, self.d + ROUND_IN)
        };
        let field = self.height_field().expect("a height field");
        if edge_water_at(field, self.edge_wet.as_deref(), px, pz) == EDGE_POND {
            return e;
        }
        let grid = self.past_water();
        let g = grid.map_or(e, |(g, _)| water_grid_at(g, x, z));
        if g <= e {
            return e;
        }
        e + (g - e)
            * (1.0 - smoothstep(0.0, BLEND_IN, d))
            * self.sea_past(&grid.expect("a grid").0, px, pz)
    }

    fn sea_past(&self, grid: &WaterGrid, px: f64, pz: f64) -> f64 {
        smoothstep(-1.0, 3.0, water_grid_at(grid, px, pz))
    }

    /// The land `h` at (x, z) inside the world as drawn by its shore (`shore_in`).
    pub(super) fn land_in(&self, x: f64, z: f64, h: f64) -> f64 {
        if self.wet_sd.is_none() || x.min(z).min(self.w - x).min(self.d - z) >= BLEND_IN {
            return h;
        }
        let field = self.height_field().expect("a height field");
        let e = wet_edge_at(
            field,
            self.wet_sd.as_deref(),
            x,
            z,
            self.edge_wet.as_deref(),
        );
        let moved = self.shore_in(x, z, e) - e;
        if moved > 0.0 {
            h + (self.bank(h, e + moved) - h) * smoothstep(0.0, 1.0, moved)
        } else {
            h
        }
    }

    /// The field's water rounded past its edge and its shore as metres from it: made when first asked after the
    /// field's water was measured. None without water.
    fn past_water(&self) -> Option<&(WaterGrid, WaterGrid)> {
        self.round
            .get_or_init(|| {
                let wet_sd = self.wet_sd.as_deref()?;
                let field = self.height_field()?;
                let pad = ((self.ring + 16.0) / ROUND_CELL).ceil() * ROUND_CELL;
                let (w, d) = (self.w, self.d);
                let (x0, z0, x1, z1) = (BLEND_IN, BLEND_IN, w - BLEND_IN, d - BLEND_IN);
                let edge = |x: f64, z: f64| {
                    carried_wet_edge_at(
                        field,
                        Some(wet_sd),
                        x,
                        z,
                        self.edge_wet.as_deref(),
                        self.edge_rims.as_deref(),
                    )
                };
                let held = |x: f64, z: f64| x >= x0 && z >= z0 && x <= x1 && z <= z1;
                let grid = rounded_water(-pad, -pad, w + pad, d + pad, &edge, Some(&held));
                let metres = water_metres(&grid);
                Some((grid, metres))
            })
            .as_ref()
    }

    /// The water's edge `e` at (x, z) past the field's edge, with a sea river's channel widening down its valley.
    fn down_valleys(&self, x: f64, z: f64, mut e: f64) -> f64 {
        let mut capped = CapWet::default();
        for exit in &self.exits {
            if !exit.sea {
                continue;
            }
            let [d, a] = self.exit_frame(exit, x, z);
            if d > 0.0 {
                valley_cap(exit, d, a, WATER_Y, &mut capped);
                e = e.max(capped.wet);
            }
        }
        e
    }

    /// `water_edge` as the landscape lays it out (without a height field).
    pub(super) fn drawn_water_edge(&self, x: f64, z: f64) -> f64 {
        match &self.land.water {
            None => match &self.zones_today {
                Some(zones) => {
                    zones.edge(ZoneKind::Water, x, z)
                        - (fbm(x * 0.03, z * 0.03, self.seed + 61.0, 3, 0.0) - 0.45) * 6.0
                }
                None => f64::NEG_INFINITY,
            },
            Some(LandscapeWater::Sea { side, shore }) => {
                let past = if *side == WaterSide::Zmin {
                    -z
                } else {
                    z - self.d
                };
                past - shore - fbm(x * 0.02, 3.7, self.seed + 61.0, 3, 0.0) * 8.0
            }
            Some(LandscapeWater::Lake {
                x: wx,
                z: wz,
                rx,
                rz,
            }) => {
                let dx = (x - wx) / rx;
                let dz = (z - wz) / rz;
                let r = libm::hypot(dx, dz)
                    * (1.0
                        + (fbm(
                            libm::atan2(dz, dx) * 1.3 + 9.0,
                            0.5,
                            self.seed + 67.0,
                            2,
                            0.0,
                        ) - 0.5)
                            * 0.25);
                (1.0 - r) * rx.min(*rz)
            }
        }
    }
}
