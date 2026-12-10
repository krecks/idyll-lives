//! Taking a world in: its fences, openings, plots and objects, and the garages they leave room for.

use super::*;

impl<'a> TownStreet<'a> {
    /// Takes the world's things, houses and rooms as they are now (the layout stays: see `layout_key`).
    pub fn set_world(&mut self, world: &'a WorldStructure) {
        self.world = world;
        let meta = world.meta.as_ref();
        let dresses_of = format!(
            "{:?}",
            (
                meta.map(|m| &m.lot_looks),
                meta.map(|m| &m.places),
                &world.plots,
                &world.flats
            )
        );
        if self.dresses_of.as_deref() != Some(&dresses_of) {
            self.dresses_of = Some(dresses_of);
            self.dresses = lot_dresses(world);
            let key = format!("{:?}", self.dresses);
            if key != self.dresses_key {
                self.dresses_key = key;
                self.version += 1;
            }
        }
        self.set_fences(world);
        if self.walls_of.as_ref() != Some(&world.walls) {
            self.walls_of = Some(world.walls.clone());
            self.wall_corner_set = wall_corners(world.walls.iter().map(|w| (w.axis, w.x, w.z)));
            *self.wall_edges.borrow_mut() = None;
            self.fence_units.clear();
            self.version += 1;
        }
        if self.rooms_of.as_ref() != Some(&world.rooms) {
            self.rooms_of = Some(world.rooms.clone());
            self.version += 1;
        }
        self.set_openings(world);
        let porches = format!("{:?}", (&world.porches, &world.porch_pieces));
        if porches != self.porches_key {
            self.porches_key = porches;
            self.version += 1;
        }
        let relaid = self.relay_plots(world);
        if relaid {
            self.legacy.borrow_mut().clear();
        }
        if !relaid
            && self.objects_of.as_ref() == Some(&world.objects)
            && self.garages_of.as_ref() == Some(&world.garages)
        {
            return;
        }
        let poses: Vec<i32> = world
            .objects
            .iter()
            .flat_map(|o| {
                [
                    pose_hash(o),
                    js::to_int32(o.w * 1024.0 + o.d),
                    js::to_int32(o.id),
                ]
            })
            .collect();
        let garages_key = format!("{:?}", world.garages);
        let same_poses = self.poses.as_ref() == Some(&poses);
        self.poses = Some(poses);
        if !relaid && same_poses && garages_key == self.garages_key {
            self.objects_of = Some(world.objects.clone());
            self.garages_of = Some(world.garages.clone());
            return;
        }
        self.garages_key = garages_key;
        self.version += 1;
        self.objects_of = Some(world.objects.clone());
        self.garages_of = Some(world.garages.clone());
        self.block_objects(world);
    }

    /// Takes the world's fences, by chunk and with each post's owner, if they changed.
    fn set_fences(&mut self, world: &WorldStructure) {
        let fences = shown_fences(world, self.options.fence_styles);
        if self.fences_of.as_ref() != Some(&fences) {
            let mut by: Vec<(i64, Vec<FenceEdge>)> = Vec::new();
            let mut owner = HashMap::new();
            for f in &fences {
                if f.z > self.d {
                    continue;
                }
                let id = key_of(if f.axis == Axis::H {
                    chunk_at(f.x + 0.5, f.z)
                } else {
                    chunk_at(f.x, f.z + 0.5)
                });
                match by.iter_mut().find(|(k, _)| *k == id) {
                    Some((_, l)) => l.push(f.clone()),
                    None => by.push((id, vec![f.clone()])),
                }
                let ends = if f.axis == Axis::H {
                    [(f.x, f.z), (f.x + 1.0, f.z)]
                } else {
                    [(f.x, f.z), (f.x, f.z + 1.0)]
                };
                for (x, z) in ends {
                    owner.entry(corner(x, z)).or_insert(id);
                }
            }
            self.fences_of = Some(fences);
            self.fences_by_chunk = by;
            self.post_owner = owner;
            self.version += 1;
        }
    }

    /// Takes the world's openings into the opening grid, if they changed.
    fn set_openings(&mut self, world: &WorldStructure) {
        if self.openings_of.as_ref() != Some(&world.openings) {
            self.openings_of = Some(world.openings.clone());
            *self.wall_edges.borrow_mut() = None;
            let mut grid = RectGrid::new(8.0);
            let lay = layout_of(world);
            for (i, o) in world.openings.iter().enumerate() {
                let k = storey_of_row(&lay, o.edge.z);
                if k < 0.0 {
                    continue;
                }
                let z = if k > 0.0 {
                    o.edge.z - storey_row(&lay, k)
                } else {
                    o.edge.z
                };
                grid.add(OpeningCell {
                    r: Rect {
                        x: o.edge.x - 1.0,
                        z: z - 1.0,
                        w: 2.0,
                        d: 2.0,
                    },
                    i,
                });
            }
            *self.opening_grid.borrow_mut() = grid;
            self.version += 1;
        }
    }

    /// Lays out again each plot whose house changed shape; whether any was.
    fn relay_plots(&mut self, world: &WorldStructure) -> bool {
        let meta = world.meta.as_ref();
        let mut relaid = false;
        let streets = streets_of(world);
        let index: HashMap<i64, usize> = world
            .plots
            .iter()
            .enumerate()
            .map(|(i, p)| (key_of(p.id), i))
            .collect();
        let same = |a: &PlotInfo, b: &PlotInfo| {
            a.public == b.public && a.storeys == b.storeys && a.house == b.house && a.roof == b.roof
        };
        for li in 0..self.plots.len() {
            let Some(&i) = index.get(&key_of(self.plots[li].info.id)) else {
                continue;
            };
            let info = &world.plots[i];
            if *info == self.plots[li].info {
                continue;
            }
            if same(info, &self.plots[li].info) {
                self.plots[li].info = info.clone();
                continue;
            }
            let one = WorldStructure {
                plots: vec![info.clone()],
                ..world.clone()
            };
            let fresh = layout(
                &one,
                &streets,
                &self.paths,
                meta.and_then(|m| m.facing.as_ref())
                    .and_then(|f| f.get(i))
                    .copied(),
            );
            if let Some(fresh) = fresh.into_iter().next() {
                let l = &mut self.plots[li];
                l.info = fresh.info;
                l.house = fresh.house;
                l.plot = fresh.plot;
                l.base = fresh.base;
                l.kind = fresh.base;
            }
            relaid = true;
        }
        relaid
    }

    /// Takes the world's things and garages into the blocked grid and the garages by plot.
    fn block_objects(&mut self, world: &WorldStructure) {
        let mut blocked = RectGrid::new(4.0);
        let mut by_plot: HashMap<i64, Vec<ObjectPlacement>> = HashMap::new();
        for o in &world.objects {
            let plot = self
                .plot_at_tile(o.x, o.z)
                .map_or(-1.0, |l| self.plots[l].info.id);
            blocked.add(Blocker {
                r: Rect {
                    x: o.x,
                    z: o.z,
                    w: o.w,
                    d: o.d,
                },
                plot,
                kind: BlockerKind::Thing,
                hash: pose_hash(o),
            });
            by_plot.entry(key_of(plot)).or_default().push(o.clone());
        }
        self.objects_by_plot = by_plot;
        *self.blocked.borrow_mut() = blocked;
        self.legacy.borrow_mut().clear();
        let mut garages: Vec<(i64, Option<GarageSpec>)> = Vec::new();
        for li in 0..self.plots.len() {
            let l = &self.plots[li];
            if l.base == Kind::Shop || l.base == Kind::Park {
                continue;
            }
            if let Some(list) = &world.garages {
                if let Some(g) = list.iter().find(|g| g.plot == l.plot.id) {
                    if l.house.is_some() || g.rot.is_some() {
                        garages.push((
                            key_of(l.info.id),
                            Some(GarageSpec {
                                x0: g.x0,
                                z0: g.z0,
                                x1: g.x1,
                                z1: g.z1,
                                door: g.rot.map(garage_door),
                            }),
                        ));
                    }
                }
            } else if l.base == Kind::House && l.house.is_some() {
                garages.push((key_of(l.info.id), self.legacy_garage(li, NO_FOCUS)));
            }
        }
        {
            let mut blocked = self.blocked.borrow_mut();
            for (plot, g) in &garages {
                if let Some(g) = g {
                    let h = mix(
                        mix(
                            mix(js::to_int32(g.x0 * 100.0), g.z0 * 100.0),
                            mix(js::to_int32(g.x1 * 100.0), g.z1 * 100.0) as f64,
                        ),
                        g.door.map_or(0.0, |d| d[0] * 3.0 + d[1] + 5.0),
                    );
                    blocked.add(Blocker {
                        r: Rect {
                            x: g.x0 - T,
                            z: g.z0 - T,
                            w: g.x1 - g.x0 + 2.0 * T,
                            d: g.z1 - g.z0 + 2.0 * T,
                        },
                        plot: *plot as f64,
                        kind: if world.garages.is_some() {
                            BlockerKind::Garage
                        } else {
                            BlockerKind::LegacyGarage
                        },
                        hash: h,
                    });
                }
            }
        }
        self.garages = garages.into_iter().collect();
    }

    /// The garage a game from before garages gets beside a neighbour's house.
    pub(super) fn legacy_garage(&self, li: usize, focus: f64) -> Option<GarageSpec> {
        let l = &self.plots[li];
        let variant = if self.mode == Mode::Game
            && self
                .plots_near(&rect_of(&l.info), 2.0)
                .iter()
                .any(|&n| self.plots[n].info.id == focus)
        {
            focus
        } else {
            NO_FOCUS
        };
        let key = (key_of(l.info.id), key_of(variant));
        if let Some(known) = self.legacy.borrow().get(&key) {
            return *known;
        }
        let things: Vec<Rect> = self
            .blocked
            .borrow_mut()
            .near(&crect(&rect_of(&l.info)), 4.0)
            .into_iter()
            .filter(|b| b.kind == BlockerKind::Thing && !self.gone(b, variant))
            .map(|b| b.r)
            .collect();
        let out = garage(l, &things).map(|g| {
            let [x0, z0, x1, z1] = town_box(l.turned, [g.x0, g.z0, g.x1, g.z1]);
            GarageSpec {
                x0,
                z0,
                x1,
                z1,
                door: None,
            }
        });
        self.legacy.borrow_mut().insert(key, out);
        out
    }
}
