//! One plot planned: its house, outdoors, front doors and garden.

use super::*;

impl<'a> TownStreet<'a> {
    pub(super) fn plot_out(&mut self, k: &PlotKey) -> &PlotOut {
        let fresh = !matches!(self.plot_units.get(&k.id), Some((h, ..)) if *h == k.hash);
        if fresh {
            let out = self.plan_plot(k.l, k.variant);
            let chunk = Self::plot_chunk(&self.plots[k.l]);
            self.plot_units
                .insert(k.id, (k.hash, out, chunk, k.variant));
        }
        &self.plot_units[&k.id].1
    }

    /// Lets go of the parts kept that the street won't soon plan a chunk from.
    pub fn keep_units(&mut self, chunks: Option<&HashSet<i64>>, focus: f64) {
        self.plot_units.retain(|_, u| {
            !(chunks.is_some_and(|c| !c.contains(&key_of(u.2)))
                || (u.3 != NO_FOCUS && u.3 != focus))
        });
        if let Some(c) = chunks {
            self.fence_units.retain(|id, _| c.contains(id));
        }
    }

    /// How many plots' shares are kept (for the tests).
    pub fn plot_units_kept(&self) -> usize {
        self.plot_units.len()
    }

    /// A plot's share of the street with lot `focus` in view.
    fn plan_plot(&mut self, li: usize, focus: f64) -> PlotOut {
        let world = self.world;
        let game = self.mode == Mode::Game;
        let mut parts = Parts::new();
        let l = self.plots[li].clone();
        let kind = self.kind_of(&l, focus);
        let home = kind == Kind::Home;
        let mut silhouettes = None;
        let mut spec_out = None;
        let mut lot = None;
        let dress = if (kind == Kind::Shop || kind == Kind::House) && l.house.is_some() {
            self.dresses
                .iter()
                .find(|(p, _)| *p == l.info.id)
                .map(|(_, d)| d.clone())
        } else {
            None
        };
        let porches: Option<Vec<PorchInfo>> = world
            .porches
            .as_ref()
            .map(|ps| ps.iter().filter(|p| p.plot == l.info.id).cloned().collect());
        let pieces: Option<Vec<PorchPieceInfo>> = world
            .porch_pieces
            .as_ref()
            .map(|ps| ps.iter().filter(|p| p.plot == l.info.id).cloned().collect());
        let lone_garage = if home && game && l.house.is_none() {
            self.garages.get(&key_of(l.info.id)).copied().flatten()
        } else {
            None
        };
        let lone: Option<[f64; 4]> = lone_garage.map(|g| [g.x0, g.z0, g.x1, g.z1]).or_else(|| {
            if home && game && l.house.is_none() {
                pieces
                    .as_ref()
                    .and_then(|p| p.first())
                    .map(|p| [p.x, p.z, p.x + p.w, p.z + p.d])
            } else {
                None
            }
        });
        if (kind == Kind::House || kind == Kind::Shop || home)
            && (l.house.is_some() || lone.is_some())
        {
            let g = if kind == Kind::Shop || dress.is_some() {
                None
            } else if world.garages.is_some() {
                self.garages.get(&key_of(l.info.id)).copied().flatten()
            } else if home {
                None
            } else {
                self.legacy_garage(li, focus)
            };
            let [x0, z0, x1, z1] = l.info.house.or(lone).unwrap();
            let front = if l.turned {
                [-l.front, 0.0]
            } else {
                [0.0, l.front]
            };
            let mut spec = SilhouetteSpec {
                x0,
                z0,
                x1,
                z1,
                lot: [l.info.x, l.info.z],
                home,
                dressing_only: home && game,
                front,
                door: l.door,
                porches: porches.clone(),
                pieces: pieces.clone(),
                walled: None,
                garage: g,
                roof: l.plot.roof,
                cover: Some(self.cover_of(&l)),
                storeys: l.plot.storeys,
                boxes: l.info.house.map(|_| self.boxes_of(&l)),
                lived: kind == Kind::House && self.options.lived,
            };
            if let Some(dress) = &dress {
                self.outdoors(&l, &mut parts);
                let dressed = self.lot_dressed(&l, dress);
                return PlotOut {
                    parts,
                    silhouettes,
                    spec: Some(spec),
                    lot,
                    dressed: Some(dressed),
                };
            }
            let mut near: Vec<usize> = self.openings_near(x0, z0, x1, z1, 2.0);
            near.sort_unstable();
            let openings: Vec<Opening> = near
                .into_iter()
                .map(|i| world.openings[i].clone())
                .collect();
            let plan = {
                let walled = |a: Axis, x: f64, z: f64| self.walled(a, x, z);
                let mut s = spec.clone();
                if s.dressing_only
                    && pieces.as_ref().is_some_and(|p| {
                        p.iter()
                            .any(|p| p.kind == client_base::protocol_world::PorchPieceKind::Canopy)
                    })
                {
                    s.walled = Some(&walled);
                }
                unbind(
                    self.planner
                        .silhouettes(&[s], &openings, Some(&layout_of(world))),
                )
            };
            spec.walled = None;
            if spec.dressing_only {
                let mut lp = LotPlan {
                    silhouettes: plan.clone(),
                    props: Geo::new(),
                    glow: Geo::new(),
                    pools: Geo::new(),
                    porches: Vec::new(),
                };
                let mut looks: Vec<u32> = Vec::new();
                for (_, look) in &plan.lamps {
                    if let Some(look) = look {
                        if !looks.contains(look) {
                            looks.push(*look);
                        }
                    }
                }
                for look in looks {
                    let (mut props, mut glow, mut pools) = (
                        Painter::new(Geo::new()),
                        Painter::new(Geo::new()),
                        Geo::new(),
                    );
                    lamps(
                        plan.lamps.iter().filter(|l| l.1 == Some(look)),
                        &mut props,
                        &mut glow,
                        &mut pools,
                    );
                    lp.porches.push(PorchLamps {
                        look,
                        props: props.geo,
                        glow: glow.geo,
                        pools,
                    });
                }
                let (mut props, mut glow) = (Painter::new(Geo::new()), Painter::new(Geo::new()));
                lamps(
                    plan.lamps.iter().filter(|l| l.1.unwrap_or(0) == 0),
                    &mut props,
                    &mut glow,
                    &mut lp.pools,
                );
                lp.props = props.geo;
                lp.glow = glow.geo;
                lot = Some(lp);
            } else {
                lamps(
                    plan.lamps.iter(),
                    &mut parts.props,
                    &mut parts.glow,
                    &mut parts.pools,
                );
                silhouettes = Some(plan);
            }
            spec_out = Some(spec);
        }
        if kind == Kind::House && l.house.is_some() {
            self.garden(&l, focus, &mut parts);
        }
        if kind == Kind::Shop && l.house.is_some() {
            awning(&l, &mut parts);
        }
        if !home {
            self.outdoors(&l, &mut parts);
        }
        PlotOut {
            parts,
            silhouettes,
            spec: spec_out,
            lot,
            dressed: None,
        }
    }

    /// The things outdoors on a lot not in view (the game's: `StreetSource.look`), into `parts`.
    fn outdoors(&mut self, l: &PlotLayout, parts: &mut Parts) {
        let world = self.world;
        let (Mode::Game, Some(look)) = (self.mode, self.options.look) else {
            return;
        };
        let (w, d) = (self.w, self.d);
        for o in self
            .objects_by_plot
            .get(&key_of(l.info.id))
            .cloned()
            .unwrap_or_default()
        {
            if o.z + o.d > d {
                continue;
            }
            let mut indoors = false;
            let mut z = o.z;
            while z < o.z + o.d {
                let mut x = o.x;
                while x < o.x + o.w {
                    indoors =
                        indoors || world.rooms.get((z * w + x) as usize).copied().unwrap_or(0) != 0;
                    x += 1.0;
                }
                z += 1.0;
            }
            let Some(ObjectLook {
                model,
                footprint,
                stand_in,
            }) = look(&o.def)
            else {
                continue;
            };
            if indoors {
                continue;
            }
            set_in(&mut self.footprints, &model, footprint);
            set_in(&mut self.stand_ins, &model, stand_in);
            let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
            let v = placement_variation((self.options.vary)(&model), o.x, o.z);
            parts.put(
                self.options.has,
                None,
                &model,
                cx,
                cz,
                (o.rot * PI) / 2.0 + (o.turn.unwrap_or(0.0) * PI) / 180.0 + v.turn,
                v.size,
                v.size,
                o.lift.unwrap_or(0.0),
            );
        }
    }

    /// Which end (`-1.0` / `1.0`) a church's tower stands over when its front door faces an end,
    /// matching `lot_dressed`.
    fn church_end(&self, l: &PlotLayout, t: &TownBuilding) -> Option<f64> {
        let (fx, fz) = if l.turned {
            (-l.front, 0.0)
        } else {
            (0.0, l.front)
        };
        let door = self.front_doors(l, fx, fz).into_iter().next()?;
        match crate::street::building_dress::front_side(
            t,
            Some([door[0] + fx * 6.0, door[1] + fz * 6.0]),
        ) {
            3 => Some(-1.0),
            2 => Some(1.0),
            _ => None,
        }
    }

    /// A lot with a look as drawn closed (`lot_look_building` on its walls' box).
    pub(super) fn lot_building(&self, l: &PlotLayout, dress: &LotDress) -> TownBuilding {
        let [x0, z0, x1, z1] = l.info.house.unwrap();
        let pad = self.pad_of(l);
        let mut t = TownBuilding {
            chunk: Some(Self::plot_chunk(l)),
            ..lot_look_building(
                [x0 - T, z0 - T, x1 + T, z1 + T],
                &dress.look,
                l.info.storeys.unwrap_or(1.0),
                pad,
                &|_, _| pad,
                dress.hours.as_ref(),
                dress.flats,
            )
        };
        if dress.look.use_ == client_base::protocol_town::BuildingUse::Church {
            t.tower_end = self.church_end(l, &t);
        }
        t
    }

    /// `lot_building` dressed: its door where the lot's own front door is, the flats' where the next one is.
    fn lot_dressed(&self, l: &PlotLayout, dress: &LotDress) -> Dressed {
        let t = self.lot_building(l, dress);
        let [x0, z0, x1, z1] = l.info.house.unwrap();
        let (fx, fz) = if l.turned {
            (-l.front, 0.0)
        } else {
            (0.0, l.front)
        };
        let doors = self.front_doors(l, fx, fz);
        let door = doors.first().copied();
        let flats = doors.get(1).copied();
        let [mx, mz] = door.unwrap_or([
            (x0 + x1) / 2.0 + (fx * (x1 - x0)) / 2.0,
            (z0 + z1) / 2.0 + (fz * (z1 - z0)) / 2.0,
        ]);
        let d = dress_building(
            &t,
            dress.look.use_,
            Some([mx + fx * 6.0, mz + fz * 6.0]),
            door,
            flats,
        );
        Dressed {
            t,
            parts: d.parts,
            panes: d.panes,
        }
    }

    /// The middles of a lot's front doors.
    fn front_doors(&self, l: &PlotLayout, fx: f64, fz: f64) -> Vec<[f64; 2]> {
        let [x0, z0, x1, z1] = l.info.house.unwrap();
        let along_x = fz != 0.0;
        let line = if fz > 0.0 {
            z1
        } else if fz < 0.0 {
            z0
        } else if fx > 0.0 {
            x1
        } else {
            x0
        };
        let lay = layout_of(self.world);
        let mut tiles: Vec<f64> = Vec::new();
        for i in self.openings_near(x0, z0, x1, z1, 1.0) {
            let o = &self.world.openings[i];
            let e = &o.edge;
            if o.kind != client_base::protocol_build::DoorOrWindow::Door
                || storey_of_row(&lay, e.z) != 0.0
            {
                continue;
            }
            let on = if along_x {
                e.axis == Axis::H && e.z == line && e.x >= x0 && e.x < x1
            } else {
                e.axis == Axis::V && e.x == line && e.z >= z0 && e.z < z1
            };
            let a = if along_x { e.x } else { e.z };
            if on && !tiles.contains(&a) {
                tiles.push(a);
            }
        }
        let mid = if along_x {
            (x0 + x1) / 2.0
        } else {
            (z0 + z1) / 2.0
        };
        let mut order = tiles.clone();
        order.sort_by(|p, q| {
            ((p + 0.5 - mid).abs() - (q + 0.5 - mid).abs())
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut out = Vec::new();
        for a in order {
            if !tiles.contains(&a) {
                continue;
            }
            let (mut lo, mut hi) = (a, a);
            while tiles.contains(&(lo - 1.0)) {
                lo -= 1.0;
            }
            while tiles.contains(&(hi + 1.0)) {
                hi += 1.0;
            }
            tiles.retain(|t| *t < lo || *t > hi);
            let c = (lo + hi + 1.0) / 2.0;
            out.push(if along_x { [c, line] } else { [line, c] });
        }
        out
    }

    /// A neighbour's garden, with lot `focus` in view.
    fn garden(&self, l: &PlotLayout, focus: f64, parts: &mut Parts) {
        let world = self.world;
        let (plot, front, turned) = (&l.plot, l.front, l.turned);
        let h = l.house.unwrap();
        let is_free = |r: Rect, m: f64| self.free(&town_rect(turned, r), m, focus, None, None);
        let front_wall = if front > 0.0 { h[3] + T } else { h[1] - T };
        let has = self.options.has;
        // A game without cars of its own: a car on some driveways, for good.
        let end = if world.cars.is_none() {
            l.drive.map(|d| DriveEnd {
                x: d.x + d.w / 2.0,
                z: if front > 0.0 { d.z } else { d.z + d.d },
                front,
                street: 0.0,
            })
        } else {
            None
        };
        if let Some(car) = end.and_then(|e| park_car(&rect_of(plot), &e, false)) {
            let (x, z) = town_point(turned, car.x, car.z);
            parked(
                parts,
                x,
                z,
                town_yaw(turned, car.yaw),
                &CARS[car.body],
                CAR_PAINT[car.paint],
                0.0,
                1,
            );
        }
        let door = l.door;
        let depth = 0.85;
        let bed_rect = |a: f64, b: f64| Rect {
            x: a,
            z: f64::min(front_wall, front_wall + front * depth),
            w: b - a,
            d: depth,
        };
        let runs: Vec<(f64, f64)> = match door {
            None => vec![(h[0] + 0.1, h[2] - 0.1)],
            Some(d) => vec![(h[0] + 0.1, d - 1.3), (d + 1.3, h[2] - 0.1)],
        };
        let plant = |parts: &mut Parts, kind: usize, x: f64, z: f64, sx: f64, sy: f64, yaw: f64| {
            let (tx, tz) = town_point(turned, x, z);
            parts.plants[kind].push(Inst::new(tx, tz, sx, sy, town_yaw(turned, yaw)));
        };
        for (a0, a1) in runs {
            if a1 - a0 < 1.2 {
                continue;
            }
            let r = bed_rect(a0, a1);
            if !is_free(r, 0.1) {
                continue;
            }
            let (z0, z1) = (r.z, r.z + r.d);
            let (tx, tz) = town_point(turned, 0.0, 0.0);
            parts
                .props
                .at(tx, tz, town_yaw(turned, 0.0), 0.0)
                .paint("#3E2C20", 0.95, 0.0)
                .r#box(a0, 0.0, z0, a1, 0.045, z1, "ny");
            let ez = if front > 0.0 { z1 } else { z0 };
            parts
                .props
                .at(tx, tz, town_yaw(turned, 0.0), 0.0)
                .paint("#B5AEA2", 0.85, 0.0)
                .r#box(
                    a0 - 0.04,
                    0.0,
                    f64::min(ez, ez + front * 0.08),
                    a1 + 0.04,
                    0.08,
                    f64::max(ez, ez + front * 0.08),
                    "ny",
                );
            let mut x = a0 + 0.35;
            while x < a1 - 0.2 {
                let k = hash(x, plot.z, 40.0);
                let back = front_wall + front * 0.3;
                let fore = front_wall + front * 0.62;
                if k < 0.45 {
                    plant(
                        parts,
                        BUSH,
                        x,
                        back,
                        0.42 + hash(x, 1.0, 41.0) * 0.18,
                        0.4 + hash(x, 2.0, 41.0) * 0.25,
                        hash(x, 3.0, 42.0) * 6.28,
                    );
                }
                plant(
                    parts,
                    FLOWERS,
                    x + 0.15,
                    if k < 0.45 { fore } else { (back + fore) / 2.0 },
                    0.85 + hash(x, 4.0, 43.0) * 0.35,
                    0.8 + hash(x, 5.0, 43.0) * 0.4,
                    hash(x, 6.0, 44.0) * 6.28,
                );
                x += 0.62;
            }
        }
        for cx in [h[0] - 0.55, h[2] + 0.55] {
            let cz = front_wall + front * 0.2;
            let r = Rect {
                x: cx - 0.5,
                z: cz - 0.5,
                w: 1.0,
                d: 1.0,
            };
            if is_free(r, 0.0) && !l.drive.is_some_and(|d| overlaps(&r, &d, 0.2)) {
                plant(parts, BUSH, cx, cz, 0.7, 0.75, hash(cx, cz, 45.0) * 6.28);
            }
        }
        if let Some(d) = l.door {
            if hash(plot.x, plot.z, 46.0) < 0.8 {
                for dx in [-0.85, 0.85] {
                    let (px, pz) = (d + dx, front_wall + front * 0.32);
                    if is_free(
                        Rect {
                            x: px - 0.2,
                            z: pz - 0.2,
                            w: 0.4,
                            d: 0.4,
                        },
                        0.0,
                    ) {
                        let (tx, tz) = town_point(turned, px, pz);
                        let s = 0.85 + hash(px, pz, 48.0) * 0.3;
                        parts.put(
                            has,
                            None,
                            prop::POT,
                            tx,
                            tz,
                            town_yaw(turned, hash(px, pz, 47.0) * 6.28),
                            s,
                            s,
                            0.0,
                        );
                    }
                }
            }
        }
        if let Some(path) = l.path {
            if hash(plot.x, plot.z, 49.0) < 0.55 {
                let (a, b) = (
                    f64::min(l.edge, front_wall) + 1.0,
                    f64::max(l.edge, front_wall) - 1.0,
                );
                let (mut z, mut i) = (a, 0);
                while z <= b {
                    let px = if i % 2 != 0 {
                        path.x - 0.22
                    } else {
                        path.x + path.w + 0.22
                    };
                    if is_free(
                        Rect {
                            x: px - 0.1,
                            z: z - 0.1,
                            w: 0.2,
                            d: 0.2,
                        },
                        0.0,
                    ) {
                        let (tx, tz) = town_point(turned, px, z);
                        parts.put(
                            has,
                            None,
                            prop::PATH_LIGHT,
                            tx,
                            tz,
                            town_yaw(turned, 0.0),
                            1.0,
                            1.0,
                            0.0,
                        );
                    }
                    z += 2.2;
                    i += 1;
                }
            }
        }
    }
}
