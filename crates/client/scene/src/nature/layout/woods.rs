//! The woods and the lawn's flowers laid out: their rules, blocks and sectors.

use super::*;

/// The tiles of the plots' mown lawns.
pub(super) fn mown_tiles(world: &WorldStructure, wu: usize, du: usize) -> Vec<u8> {
    let mut mown = vec![0u8; wu * du];
    for p in &world.plots {
        let mut z = p.z.max(0.0);
        while z < (du as f64).min(p.z + p.d) {
            let (a, b) = (
                z as usize * wu + p.x.max(0.0) as usize,
                z as usize * wu + (wu as f64).min(p.x + p.w) as usize,
            );
            if a < b {
                mown[a..b].fill(1);
            }
            z += 1.0;
        }
    }
    mown
}

/// A lighter lawn keeps every so many of them, the same ones each time.
pub(super) fn thin<T>(list: Vec<T>, d: f64) -> Vec<T> {
    if d >= 1.0 {
        return list;
    }
    list.into_iter()
        .enumerate()
        .filter(|(k, _)| ((*k as f64 + 1.0) * d).floor() > (*k as f64 * d).floor())
        .map(|(_, v)| v)
        .collect()
}

impl<'w> LandscapeLayout<'w> {
    /// The woods' trees and bushes within `range` m of a point (those near the town only), for the birds.
    pub fn woods_near(&self, x: f64, z: f64, range: f64) -> Vec<PlantPlacement> {
        self.near_woods
            .iter()
            .filter(|p| libm::hypot(p.x - x, p.z - z) < range)
            .cloned()
            .collect()
    }

    /// No trees above this (m) among mountains, give or take, and the alpine meadow from about here.
    pub(super) fn tree_top(&self) -> f64 {
        let top = self.peaks();
        if self.relief.is_some() && top != 0.0 {
            top * RELIEF_TREELINE
        } else {
            TREELINE
        }
    }

    /// The terrain's square (m across, centred on the town) and its quads across.
    pub fn terrain_grid(&self) -> (f64, f64) {
        let size = self.w.max(self.d) + self.ring * 2.0;
        (size, TERRAIN_SEGMENTS.min(js::round(size / TERRAIN_STEP)))
    }

    /// The sheet of the sea or the lake: its size, at the water line under the whole landscape: (size, x, y, z).
    pub fn water_sheet(&self) -> [f64; 4] {
        [self.terrain_grid().0, self.w / 2.0, WATER_Y, self.d / 2.0]
    }

    /// The layout as it paints and grows: with the farmland's patchwork made for as long as it is borrowed.
    pub fn painter(&self) -> Painter<'_, 'w> {
        Painter {
            l: self,
            pw: self.patchwork(),
        }
    }

    /// The farmland's patchwork: a big world's fields where its field zones are (a height field's cover), an older
    /// town's in a ring round it. None: no farmland.
    fn patchwork(&self) -> Option<Patchwork<'_>> {
        let zones = self.zones();
        let grid = match zones {
            Some(z) => {
                if z.has(ZoneKind::Fields) {
                    Some(self.land.fields.as_ref().map_or(
                        FieldGrid {
                            size: 34.0,
                            angle: hash(3.0, 5.0, self.seed) * PI,
                        },
                        |g| FieldGrid {
                            size: g.size,
                            angle: g.angle,
                        },
                    ))
                } else {
                    None
                }
            }
            None => self.land.fields.as_ref().map(|g| FieldGrid {
                size: g.size,
                angle: g.angle,
            }),
        }?;
        let top = self.peaks();
        let clip: FieldClip<'_> = Box::new(move |x, z| self.field_clip(x, z));
        let test: FieldTest<'_> = Box::new(move |x, z| {
            // (No fields up a mountain past its trees.)
            if top != 0.0 && self.height_at(x, z) > self.tree_top() {
                return FieldVerdict::Never;
            }
            let [edge, dry] = self.field_clip(x, z);
            if dry <= 0.0 || self.distance_to_town(x, z) < APRON + 3.0 {
                return FieldVerdict::Out;
            }
            let inside = if self.zones().is_some() {
                edge > 0.0
            } else {
                self.distance_to_town(x, z) < self.ring * 0.72
            };
            if inside {
                FieldVerdict::In
            } else {
                FieldVerdict::Out
            }
        });
        Some(Patchwork::new(grid, self.seed, test, Some(clip)))
    }

    /// Where the fields stop: the farmland's own edge (a big world's field zones), and the dry land's.
    fn field_clip(&self, x: f64, z: f64) -> [f64; 2] {
        let zones = self.zones();
        let mut dry = if self.watered() {
            -self.water_edge(x, z) - self.beach
        } else {
            f64::INFINITY
        };
        if zones.is_some() {
            dry = dry.min(x).min(z).min(self.w - x).min(self.d - z);
        }
        [
            zones.map_or(f64::INFINITY, |z0| z0.edge(ZoneKind::Fields, x, z)),
            dry,
        ]
    }

    /// The woods' numbers as the landscape has them.
    pub(super) fn woods_rules(&self) -> WoodsRules {
        let scrub = self.land.scrub.map(|s| 0.92f64.min(s.max(0.0)));
        let (bush_to, small_to) = match scrub {
            None => (0.2, 0.26),
            Some(s) => (0.08 + (s * 2.0) / 3.0, 0.08 + s),
        };
        WoodsRules {
            beach: self.beach,
            treeline: self.tree_top(),
            scatter: self.land.scatter.unwrap_or(1.0),
            bush_to,
            small_to,
            top: self.peaks(),
        }
    }

    /// How the woods' squares are named.
    pub fn woods_sectors(&self) -> Sectors {
        let cell = if self.built.is_some() {
            self.growth.big_woods_cell
        } else {
            self.growth.woods_cell
        };
        if cell > 0.0 {
            Sectors::Squares(cell)
        } else {
            Sectors::Round {
                cx: self.w / 2.0,
                cz: self.d / 2.0,
            }
        }
    }

    /// The landscape's square and its `LAND_BLOCK` squares: the first's indices and how many across.
    pub(super) fn block_grid(&self) -> (f64, f64, usize) {
        let size = self.w.max(self.d) + self.ring * 2.0;
        let x0 = self.w / 2.0 - size / 2.0;
        let z0 = self.d / 2.0 - size / 2.0;
        let bx0 = (x0 / LAND_BLOCK).floor();
        let bz0 = (z0 / LAND_BLOCK).floor();
        let n = (((x0 + size) / LAND_BLOCK).floor() - bx0)
            .max(((z0 + size) / LAND_BLOCK).floor() - bz0)
            + 1.0;
        (bx0, bz0, n as usize)
    }

    /// The squares (`block_grid` indices) a box (m) reaches, or all of them.
    pub(super) fn blocks_in(&self, bx: Option<[f64; 4]>) -> Vec<usize> {
        let (bx0, bz0, n) = self.block_grid();
        let nf = n as f64;
        let [i0, j0, i1, j1] = match bx {
            Some(b) => [
                (b[0] / LAND_BLOCK).floor() - bx0,
                (b[1] / LAND_BLOCK).floor() - bz0,
                (b[2] / LAND_BLOCK).floor() - bx0,
                (b[3] / LAND_BLOCK).floor() - bz0,
            ],
            None => [0.0, 0.0, nf - 1.0, nf - 1.0],
        };
        let mut out = Vec::new();
        let mut j = j0.max(0.0);
        while j <= (nf - 1.0).min(j1) {
            let mut i = i0.max(0.0);
            while i <= (nf - 1.0).min(i1) {
                out.push((j * nf + i) as usize);
                i += 1.0;
            }
            j += 1.0;
        }
        out
    }

    /// Woods outside the town: mixed deciduous / birch / conifer stands with bushes and rocks.
    pub fn woods(&mut self) -> Woods {
        let mut near = Placements::new();
        let mut far = Placements::new();
        let mut plants = Vec::new();
        let size = self.w.max(self.d) + self.ring * 2.0;
        let x0 = self.w / 2.0 - size / 2.0;
        let z0 = self.d / 2.0 - size / 2.0;
        let mut rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x5eed));
        let blocks = if self.height_field().is_some() {
            // A height field's woods in squares, each from its own stream.
            let (_, _, n) = self.block_grid();
            let mut blocks = vec![None; n * n];
            let p = self.painter();
            p.woods_blocks(&mut blocks, None);
            p.gather_woods(&blocks, &mut near, &mut far, &mut plants);
            rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x0c4a2d));
            p.plant_orchards(&mut rand, &mut far);
            Some(blocks)
        } else {
            let p = self.painter();
            let rules = self.woods_rules();
            let spacing = 4.2;
            let mut gx = 0.0;
            while gx * spacing < size {
                let mut gz = 0.0;
                while gz * spacing < size {
                    let x = x0 + (gx + rand.next()) * spacing;
                    let z = z0 + (gz + rand.next()) * spacing;
                    p.plant(
                        x,
                        z,
                        &mut rand,
                        &rules,
                        1.0,
                        &mut near,
                        &mut far,
                        &mut plants,
                    );
                    gz += 1.0;
                }
                gx += 1.0;
            }
            p.farm_plants(
                [x0, z0, x0 + size, z0 + size],
                &mut near,
                &mut far,
                &mut plants,
            );
            p.plant_orchards(&mut rand, &mut far);
            None
        };
        self.wood_blocks = blocks;
        self.near_woods = plants;
        Woods {
            near,
            far,
            sectors: self.woods_sectors(),
        }
    }

    /// A height field's woods grown again where a box (m) reaches (a stroke's, done): the squares there from their own
    /// streams, the orchards on the land as it is now; all of the woods as placed, and which models' trees changed.
    pub fn woods_again(&mut self, bx: Option<[f64; 4]>) -> (Woods, HashSet<String>) {
        let (_, _, n) = self.block_grid();
        let mut blocks = self.wood_blocks.take().unwrap_or_else(|| vec![None; n * n]);
        let mut near = Placements::new();
        let mut far = Placements::new();
        let mut plants = Vec::new();
        let changed = {
            let p = self.painter();
            let mut changed = p.woods_blocks(&mut blocks, bx);
            p.gather_woods(&blocks, &mut near, &mut far, &mut plants);
            p.plant_orchards(
                &mut mulberry32(f64::from(js::to_int32(self.seed) ^ 0x0c4a2d)),
                &mut far,
            );
            if !self.orchards.is_empty() {
                changed.insert("model.tree.fruit".to_string());
            }
            changed
        };
        self.wood_blocks = Some(blocks);
        self.near_woods = plants;
        (
            Woods {
                near,
                far,
                sectors: self.woods_sectors(),
            },
            changed,
        )
    }

    /// Wildflowers on the town's tiles and round it (the grass itself is drawn on the GPU). The draws are the ones the
    /// lawn's tufts were placed with, in their order, so the flowers stand where they always have.
    pub fn lawns(&mut self, world: &WorldStructure) -> Vec<LawnPlacement> {
        if self.height_field().is_some() {
            self.flower_blocks = None;
            return self.lawns_again(world, None).0;
        }
        let fd = &*FLOWER_DRIFTS;
        let fp = &*FLOWER_PATCHES;
        let (ww, dd) = (world.width, ground_depth(world));
        let (wu, du) = (ww as usize, dd as usize);
        let mut rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x1a3d));
        // (Tiles whose middle is paved.)
        let paved = super::super::unlawned(world, false);
        let mut flowers: Vec<Matrix> = Vec::new();
        let mut flower_tiles: Vec<i32> = Vec::new();
        for z in 0..du {
            for x in 0..wu {
                let i = z * wu + x;
                if paved[i] != 0 {
                    continue;
                }
                // (Where the tufts were, before the grass: one or two a tile.)
                let n = if rand.next() < 0.5 { 2 } else { 1 };
                for _ in 0..n * TUFT_DRAWS {
                    rand.next();
                }
                let (xf, zf) = (x as f64, z as f64);
                let drift = smoothstep(
                    fd.from,
                    fd.full,
                    value_noise(xf / fd.span, zf / fd.span, self.seed + 421.0, 0.0),
                );
                if rand.next() < fd.single + fd.dense * drift
                    && !(self.zones().is_some()
                        && self.water_edge(xf + 0.5, zf + 0.5) > -self.beach * 0.6)
                {
                    let s = 0.8 + rand.next() * 0.5;
                    flowers.push(scatter(xf, zf, &mut rand, s));
                    flower_tiles.push(i as i32);
                }
            }
        }
        // Lawn detail around the town too, thinning out with distance.
        for _ in 0..5000 {
            let x = -APRON - 30.0 + rand.next() * (ww + APRON * 2.0 + 60.0);
            let z = -APRON - 30.0 + rand.next() * (dd + APRON * 2.0 + 60.0);
            let dist = self.distance_to_town(x, z);
            if dist == 0.0 || rand.next() < dist / 40.0 || self.water_edge(x, z) > -self.beach * 0.6
            {
                continue;
            }
            if let Some(road) = self.roads.near(x, z) {
                if road.dist < road.width / 2.0 + 0.3 {
                    continue;
                }
            }
            let scale = 0.8 + rand.next() * 0.7;
            let yaw = rand.next() * PI * 2.0;
            let px = x - 0.5 + rand.next();
            let pz = z - 0.5 + rand.next();
            if rand.next() >= 0.1 || self.roads.on_link(px, pz, 0.0) {
                continue;
            }
            flowers.push(placed(
                scale,
                scale,
                scale,
                yaw,
                px,
                self.height_at(x, z),
                pz,
            ));
            flower_tiles.push(-1);
        }
        // Where they gather, patches of one kind of small flower (draws of their own).
        let mut patch_rand = mulberry32(f64::from(js::to_int32(self.seed) ^ 0x5d21f));
        let mut patches: Vec<(Vec<Matrix>, Vec<i32>)> = vec![(Vec::new(), Vec::new()); 3];
        let paved_near = super::super::unlawned(world, true);
        let clear_of_paving = |x: usize, z: usize| -> bool {
            for dz in -1i64..=1 {
                for dx in -1i64..=1 {
                    let (nx, nz) = (x as i64 + dx, z as i64 + dz);
                    if nx >= 0
                        && nx < wu as i64
                        && nz >= 0
                        && nz < du as i64
                        && paved_near[nz as usize * wu + nx as usize] != 0
                    {
                        return false;
                    }
                }
            }
            true
        };
        let mown = mown_tiles(world, wu, du);
        // (None on a lighter lawn, Low's.)
        let rows = if self.growth.lawn_density >= 1.0 {
            du
        } else {
            0
        };
        for z in 0..rows {
            for x in 0..wu {
                let i = z * wu + x;
                if paved[i] != 0 || mown[i] == 0 || !clear_of_paving(x, z) {
                    continue;
                }
                let (xf, zf) = (x as f64, z as f64);
                let drift = smoothstep(
                    fp.from,
                    fp.full,
                    value_noise(xf / fd.span, zf / fd.span, self.seed + 421.0, 0.0),
                );
                if drift <= 0.0
                    || (self.zones().is_some()
                        && self.water_edge(xf + 0.5, zf + 0.5) > -self.beach * 0.6)
                {
                    continue;
                }
                let which =
                    value_noise(xf / fp.kind_span, zf / fp.kind_span, self.seed + 433.0, 0.0);
                let into = &mut patches[if which < fp.split[0] {
                    0
                } else if which < fp.split[1] {
                    1
                } else {
                    2
                }];
                let n = (drift * fp.dense + patch_rand.next()).floor() as usize;
                for _ in 0..n {
                    let s = 0.85 + patch_rand.next() * 0.5;
                    into.0.push(scatter(xf, zf, &mut patch_rand, s));
                    into.1.push(i as i32);
                }
            }
        }
        let d = self.growth.lawn_density;
        let cell = self.built.is_some().then_some(BIG_FLOWERS_CELL);
        let patch_cell = cell.unwrap_or(fp.cell);
        let mut out = vec![LawnPlacement {
            key: "model.flowers".into(),
            matrices: thin(flowers, d),
            tiles: thin(flower_tiles, d),
            cell,
            clear: false,
        }];
        for (k, (m, t)) in patches.into_iter().enumerate() {
            if m.is_empty() {
                continue;
            }
            out.push(LawnPlacement {
                key: fp.kinds[k].clone(),
                matrices: thin(m, d),
                tiles: thin(t, d),
                cell: Some(patch_cell),
                clear: true,
            });
        }
        out
    }

    /// A height field's lawn flowers grown again where a box (m) reaches (all: None), square by square from each one's
    /// own streams, standing on the land: all of them as placed, and which models' changed.
    pub fn lawns_again(
        &mut self,
        world: &WorldStructure,
        bx: Option<[f64; 4]>,
    ) -> (Vec<LawnPlacement>, HashSet<String>) {
        let (_, _, n) = self.block_grid();
        let mut blocks = self
            .flower_blocks
            .take()
            .unwrap_or_else(|| vec![None; n * n]);
        let changed = self.painter().lawn_blocks(world, &mut blocks, bx);
        let fp = &*FLOWER_PATCHES;
        let mut all: Vec<(String, Vec<Matrix>, Vec<i32>)> =
            std::iter::once("model.flowers".to_string())
                .chain(fp.kinds.iter().cloned())
                .map(|k| (k, Vec::new(), Vec::new()))
                .collect();
        for block in blocks.iter().flatten() {
            for (key, m, t) in block {
                let into = all
                    .iter_mut()
                    .find(|(k, _, _)| k == key)
                    .expect("a flower kind");
                into.1.extend_from_slice(m);
                into.2.extend_from_slice(t);
            }
        }
        self.flower_blocks = Some(blocks);
        let cell = if self.built.is_some() {
            BIG_FLOWERS_CELL
        } else {
            fp.cell
        };
        let lawns = all
            .into_iter()
            .filter(|(_, m, _)| !m.is_empty())
            .map(|(key, matrices, tiles)| LawnPlacement {
                clear: key != "model.flowers",
                key,
                matrices,
                tiles,
                cell: Some(cell),
            })
            .collect();
        (lawns, changed)
    }
}
