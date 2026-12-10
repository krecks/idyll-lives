//! The ground's height: built pads, hills, mountains, valleys, banks and the relief over what is built.

use super::*;

impl<'w> LandscapeLayout<'w> {
    /// Height of the land, levelled under the roads out of town. On a land its town follows, inside the world the
    /// surface anything stands on: a lot's pad, a road's height, else the graded land.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        if self.surface.is_some() && x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            return if self.stale.is_some() {
                self.stale_at(x, z)
            } else {
                self.built_at(x, z)
            };
        }
        let h = self.ground(x, z);
        let Some(road) = self.roads.near(x, z) else {
            return h;
        };
        // Level with the road across it, then graded back into the land beside it.
        let t = 1.0
            - smoothstep(
                road.width / 2.0 + 0.4,
                road.width / 2.0 + ROAD_VERGE,
                road.dist,
            );
        h + (road.h - 0.02 - h) * t
    }

    /// Whether the land has lots' pads (a land its town follows: `pad_at`).
    pub fn has_pads(&self) -> bool {
        self.surface.is_some()
    }

    /// On a land its town follows, the pad (m) of the lot a point is in (the highest where two touch), or None.
    pub fn pad_at(&self, x: f64, z: f64) -> Option<f64> {
        self.surface.as_ref()?.pad_at(x, z)
    }

    fn stale_at(&self, x: f64, z: f64) -> f64 {
        let r = self.stale.expect("a stroke going");
        if x < (r.i0 - 1.0) * LAND_CELL
            || z < (r.j0 - 1.0) * LAND_CELL
            || x > r.i1 * LAND_CELL
            || z > r.j1 * LAND_CELL
        {
            return self.built_at(x, z);
        }
        land_height(self.height_field().expect("a height field"), x, z)
    }

    fn built_at(&self, x: f64, z: f64) -> f64 {
        let s = self.surface.as_ref().expect("a surface");
        if let Some(pad) = s.pad_at(x, z) {
            return pad;
        }
        match s.road_at(x, z) {
            Some((road, at)) => s.road_y(road, at),
            None => self.field_at(x, z),
        }
    }

    /// The terrain's height (m) at a point of its grid: `height_at`, but on a land its town follows the graded land
    /// inside the world (by the edge as its shore is drawn, `land_in`).
    pub fn terrain_at(&self, x: f64, z: f64) -> f64 {
        if self.surface.is_some() && x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            return self.land_in(x, z, self.field_at(x, z));
        }
        self.height_at(x, z)
    }

    /// How high the mountains rise on this side, 0..1.
    fn openness(&self, z: f64) -> f64 {
        smoothstep(-0.9, 0.1, (z - self.d / 2.0) / (self.d / 2.0 + 90.0))
    }

    /// Height the mountains (if any) add at a point `dist` from the town.
    fn mountain(&self, x: f64, z: f64, dist: f64) -> f64 {
        let top = self.land.mountains.unwrap_or(0.0);
        if top == 0.0 {
            return 0.0;
        }
        let ramp = if self.relief.is_some() {
            smoothstep(
                EDGE_MOUNTAINS[0],
                EDGE_MOUNTAINS[1],
                libm::hypot((-x).max(0.0).max(x - self.w), (-z).max(0.0).max(z - self.d)),
            )
        } else {
            smoothstep(APRON + 10.0, APRON + 130.0, dist)
        };
        if ramp <= 0.0 {
            return 0.0;
        }
        let open = self.openness(z);
        let mut pass = 1.0f64;
        for e in &self.passes {
            let past = (x - e.x) * e.dx + (z - e.z) * e.dz;
            if past <= 0.0 {
                continue;
            }
            let aside = ((x - e.x) * e.dz - (z - e.z) * e.dx).abs();
            pass = pass.min(
                1.0 - smoothstep(0.0, 50.0, past) * (1.0 - smoothstep(14.0, 70.0, aside)) * 0.8,
            );
        }
        let crest = ridged(x * 0.0075, z * 0.0075, self.seed + 211.0, 5);
        top * ramp * open * pass * (0.25 + 0.75 * crest)
    }

    /// Height of the land before the roads are cut in.
    pub fn ground(&self, x: f64, z: f64) -> f64 {
        let Some(field) = self.height_field() else {
            return self.drawn_ground(x, z, true);
        };
        let edge_wet = self.edge_wet.as_deref();
        if x >= 0.0 && z >= 0.0 && x <= self.w && z <= self.d {
            let h = self.land_in(x, z, self.field_at(x, z));
            return if (x > (field.cols - 1.0) * LAND_CELL || z > (field.rows - 1.0) * LAND_CELL)
                && edge_water_at(field, edge_wet, x, z) == EDGE_POND
            {
                self.end_bank(field, x, z, h)
            } else {
                h
            };
        }
        let cx = self.w.min(x.max(0.0));
        let cz = self.d.min(z.max(0.0));
        let pond = edge_water_at(field, edge_wet, x, z) == EDGE_POND;
        let e = if pond {
            None
        } else {
            Some(self.water_edge(x, z))
        };
        let today = self.past_ground(x, z, e);
        let fade = 1.0 - smoothstep(0.0, LAND_EDGE_FADE, libm::hypot(x - cx, z - cz));
        if fade <= 0.0 {
            return self.valley(x, z, today);
        }
        let edge = if pond {
            self.end_bank(field, cx, cz, self.field_at(cx, cz))
        } else {
            self.land_in(cx, cz, self.field_at(cx, cz))
        };
        let base = self.past_ground(
            cx,
            cz,
            if pond {
                None
            } else {
                Some(self.water_edge(cx, cz))
            },
        );
        let carry = match e {
            None => edge - base,
            Some(e) => {
                (edge.max(BANK_TOP) - base.max(BANK_TOP))
                    * (1.0 - smoothstep(-self.beach * 1.5, 0.0, e))
            }
        };
        let h = today + carry * fade;
        self.valley(
            x,
            z,
            if pond {
                h.max(WATER_Y + END_BANK * fade)
            } else {
                h
            },
        )
    }

    /// The ground `h` past the land's edge at (x, z), opened into a valley where a river leaves the land. Only ever lowered.
    fn valley(&self, x: f64, z: f64, mut h: f64) -> f64 {
        let mut capped = CapWet::default();
        for e in &self.exits {
            if e.wide == Some(true) {
                continue;
            }
            let [d, a] = self.exit_frame(e, x, z);
            if d <= 0.0 {
                continue;
            }
            valley_cap(e, d, a, WATER_Y, &mut capped);
            let (cap, wet) = (capped.cap, capped.wet);
            let k = smoothstep(0.0, VALLEY_IN, d).max(1.0 - smoothstep(0.0, VALLEY_BANK, -wet));
            if h > cap || (!e.sea && wet > -VALLEY_BANK) {
                h += (cap - h) * k;
            }
        }
        h
    }

    /// How far (m) (x, z) lies past the land's edge on `exit`'s side, and across from its middle along that side.
    pub(super) fn exit_frame(&self, e: &LandExit, x: f64, z: f64) -> [f64; 2] {
        let across = e.side == 0 || e.side == 2;
        let d = match e.side {
            0 => -z,
            1 => x - self.w,
            2 => z - self.d,
            _ => -x,
        };
        [d, ((if across { x } else { z }) - e.at).abs()]
    }

    /// The ways out as measured now (kept by a stroke's end to see whether its valleys moved).
    pub fn land_exits(&self) -> &[LandExit] {
        &self.exits
    }

    /// The box (m) of the land past the edge on each side whose ways out are not the same as `before`'s. None: none did.
    pub fn valleys_moved(&self, before: &[LandExit]) -> Option<[f64; 4]> {
        let side_list = |list: &[LandExit], side: u8| {
            list.iter()
                .filter(|e| e.side == side)
                .cloned()
                .collect::<Vec<_>>()
        };
        let (size, _) = self.terrain_grid();
        let (x0, z0, x1, z1) = (
            self.w / 2.0 - size / 2.0,
            self.d / 2.0 - size / 2.0,
            self.w / 2.0 + size / 2.0,
            self.d / 2.0 + size / 2.0,
        );
        let mut bx: Option<[f64; 4]> = None;
        for side in 0..4u8 {
            if side_list(before, side) == side_list(&self.exits, side) {
                continue;
            }
            let ring = match side {
                0 => [x0, z0, x1, 0.0],
                1 => [self.w, z0, x1, z1],
                2 => [x0, self.d, x1, z1],
                _ => [x0, z0, 0.0, z1],
            };
            bx = Some(match bx {
                Some(b) => [
                    b[0].min(ring[0]),
                    b[1].min(ring[1]),
                    b[2].max(ring[2]),
                    b[3].max(ring[3]),
                ],
                None => ring,
            });
        }
        bx
    }

    /// The ground `h` at (x, z), by the field's edge where a pond or a river reaches it, raised to the bank it ends behind.
    fn end_bank(&self, field: &Land, x: f64, z: f64, h: f64) -> f64 {
        let k = ((field.rows - 1.0).min(0f64.max(js::round(z / LAND_CELL))) * field.cols
            + (field.cols - 1.0).min(0f64.max(js::round(x / LAND_CELL)))) as usize;
        let level = field.wl[k];
        if level != NONE && level != SEA_CM && level > field.h[k] {
            h.max((f64::from(level) / 100.0).max(WATER_Y) + END_BANK)
        } else {
            h
        }
    }

    /// `ground` as the landscape lays it out (without a height field); `dig`: its water's bed and banks too.
    fn drawn_ground(&self, x: f64, z: f64, dig: bool) -> f64 {
        let dist = self.distance_to_town(x, z);
        let l = &self.land;
        let water = self.drawn_watered;
        let mut h = 0.0;
        if dist > APRON {
            let rise = smoothstep(APRON, APRON + l.rise, dist);
            let open = if self.mountainous() {
                self.openness(z)
            } else {
                1.0
            };
            let hills = (fbm(x * 0.018, z * 0.018, self.seed, 4, 0.0) * l.hills
                - (l.hills * 4.0) / 14.0)
                * (0.15 + 0.85 * open);
            let rim_from = if self.zones_today.is_some() {
                libm::hypot((-x).max(0.0).max(x - self.w), (-z).max(0.0).max(z - self.d))
            } else {
                dist - l.rim_from
            };
            let rim = libm::pow(rim_from.max(0.0) / RING, 2.0) * l.rim * open;
            let low: f64 = if water { 0.0 } else { -0.4 };
            if self.relief.is_some() {
                let r = self.relieved(x, z, dist, open);
                h = low.max(rise * hills + rim + r) + 0f64.max(self.mountain(x, z, dist) - 0.5 * r);
            } else {
                let zoned = match &self.zones_today {
                    Some(zones) => {
                        zones.share(ZoneKind::Hill, x, z, 40.0)
                            * BIG_HILLS
                            * (0.55
                                + 0.9 * fbm(x * 0.008 + 5.0, z * 0.008, self.seed + 303.0, 3, 0.0))
                    }
                    None => 0.0,
                };
                h = low.max(rise * (hills + zoned) + rim) + self.mountain(x, z, dist);
            }
        }
        if !water || dist == 0.0 || !dig {
            return h;
        }
        let e = self.drawn_water_edge(x, z);
        let beach = self.beach;
        if e < -beach * 1.5 {
            return h;
        }
        if e > 0.0 {
            return WATER_Y - 4f64.min(e * 0.22 + e * e * 0.004);
        }
        let bank = WATER_Y - e * 0.09;
        h + (h.min(bank) - h) * smoothstep(-beach * 1.5, -beach * 0.3, e)
    }

    /// The landscape's own land at (x, z) past a height field's edge, by the field's water there (`e`; None by a pond's end).
    fn past_ground(&self, x: f64, z: f64, e: Option<f64>) -> f64 {
        let h = self.drawn_ground(x, z, false);
        match e {
            None => h,
            Some(e) => self.bank(h, e),
        }
    }

    /// The land `h` brought down by water whose edge is `e` m off.
    pub(super) fn bank(&self, h: f64, e: f64) -> f64 {
        let beach = self.beach * 1.5;
        if e > 0.0 {
            return h.min(WATER_Y - 4f64.min(e * 0.22 + e * e * 0.004));
        }
        h.min(WATER_Y + (-e).min(beach) * 0.09 + (-e - beach).max(0.0) * SHORE_RISE)
    }

    /// The relief grid's height (m) at (x, z), read between the cells' middles, the edge's past the world's edge.
    pub fn relief_at(&self, x: f64, z: f64) -> f64 {
        let Some(r) = &self.relief else { return 0.0 };
        let gx = (r.cols - 1.0).min(0f64.max(x / r.cell - 0.5));
        let gz = (r.rows - 1.0).min(0f64.max(z / r.cell - 0.5));
        let (x0, z0) = (gx.floor(), gz.floor());
        let (x1, z1) = ((r.cols - 1.0).min(x0 + 1.0), (r.rows - 1.0).min(z0 + 1.0));
        let (u, v) = (gx - x0, gz - z0);
        let at = |z: f64, x: f64| f64::from(r.h[(z * r.cols + x) as usize]);
        let (a, b, c, d) = (at(z0, x0), at(z0, x1), at(z1, x0), at(z1, x1));
        (a + (b - a) * u) * (1.0 - v) + (c + (d - c) * u) * v
    }

    /// What a relief grid raises the land by at (x, z), `dist` m from what is built.
    fn relieved(&self, x: f64, z: f64, dist: f64, open: f64) -> f64 {
        let r = self.relief_at(x, z);
        if r <= 0.0 {
            return 0.0;
        }
        let mut g = r * (0.85 + 0.3 * fbm(x * 0.012, z * 0.012, self.seed + 517.0, 3, 0.0));
        if self.mountainous() && g > 15.0 {
            g += g
                * 0.35
                * (ridged(x * 0.0075, z * 0.0075, self.seed + 211.0, 5) - 0.5)
                * smoothstep(15.0, 25.0, g)
                * (0.4 + 0.6 * open);
        }
        smooth_min(
            g,
            self.relief.as_ref().expect("a relief").slope * 0f64.max(dist - APRON),
            RELIEF_BLEND,
        )
    }
}
