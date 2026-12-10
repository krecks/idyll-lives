//! What the painted layout grows: farm plants, orchards, woods' and lawns' blocks.

use super::*;

impl<'l, 'w> Painter<'l, 'w> {
    /// The farmland's hedgerows and hay in a box (m), into `near` or `far` as the woods'.
    pub(super) fn farm_plants(
        &self,
        bx: [f64; 4],
        near: &mut Placements,
        far: &mut Placements,
        plants: &mut Vec<PlantPlacement>,
    ) {
        let Some(pw) = &self.pw else { return };
        let l = self.l;
        let seed = l.seed;
        let in_box = |x: f64, z: f64| x >= bx[0] && x < bx[2] && z >= bx[1] && z < bx[3];
        let clear = |x: f64, z: f64| {
            if l.distance_to_town(x, z) < APRON {
                return false;
            }
            if l.watered() && l.water_edge(x, z) > -l.beach * 0.8 {
                return false;
            }
            l.roads
                .near(x, z)
                .is_none_or(|r| r.dist >= r.width / 2.0 + 2.5)
        };
        let mut put = |kind: &str, x: f64, z: f64, scale: f64, up: f64, yaw: f64| {
            put_plant(
                kind,
                x,
                l.height_at(x, z) - 0.05,
                z,
                scale,
                up,
                yaw,
                l.built.is_none() && l.distance_to_town(x, z) < SHADOW_RANGE,
                near,
                far,
                plants,
            )
        };
        for e in pw.edges(&bx) {
            if !e.hedge {
                continue;
            }
            let len = libm::hypot(e.b[0] - e.a[0], e.b[1] - e.a[1]);
            if e.contour {
                let key = js::round(e.a[0] * 4.0) * 7919.0 + js::round(e.a[1] * 4.0);
                let h = hash(
                    key,
                    js::round(e.b[0] * 4.0) + js::round(e.b[1] * 4.0) * 131.0,
                    seed + 721.0,
                );
                if h * HEDGE_STEP >= len {
                    continue;
                }
                let [x, z] = pw.xz((e.a[0] + e.b[0]) / 2.0, (e.a[1] + e.b[1]) / 2.0);
                if !in_box(x, z) || !clear(x, z) {
                    continue;
                }
                let s = 1.55 + 0.5 * hash(key, 3.0, seed + 715.0);
                if hash(key, 5.0, seed + 709.0) < (0.55 * HEDGE_STEP) / HEDGE_TREE_EVERY {
                    put(
                        if h < 0.25 {
                            "model.tree.maple"
                        } else {
                            "model.tree"
                        },
                        x,
                        z,
                        0.85 + 0.4 * h,
                        0.9 + 0.3 * h,
                        h * PI * 2.0,
                    );
                } else {
                    put(
                        if h < 0.9 {
                            "model.bush"
                        } else {
                            "model.bush.small"
                        },
                        x,
                        z,
                        s,
                        s * (0.8 + 0.25 * h),
                        h * PI * 2.0,
                    );
                }
                continue;
            }
            let n = 1f64.max(js::round(len / HEDGE_STEP));
            let key = js::round(e.a[0] * 2.0) * 7919.0 + js::round(e.b[0] * 2.0);
            let lane = js::round(e.a[1] * 2.0) + js::round(e.b[1] * 2.0) * 131.0;
            // A tree in the hedge every `HEDGE_TREE_EVERY` m or so, not at every one.
            let mut tree_at: HashSet<i64> = HashSet::new();
            let mut k = 0.0;
            while (k + 0.5) * HEDGE_TREE_EVERY < len {
                if hash(key + k, lane, seed + 709.0) < 0.55 {
                    tree_at.insert(
                        (n - 1.0).min(
                            (((k + 0.2 + 0.6 * hash(k, key, seed + 711.0)) * HEDGE_TREE_EVERY)
                                / (len / n))
                                .floor(),
                        ) as i64,
                    );
                }
                k += 1.0;
            }
            let mut i = 0.0;
            while i < n {
                let h = hash(key + i * 3.0, lane, seed + 703.0);
                let t = (i + 0.5 + (h - 0.5) * 0.4) / n;
                let off = (hash(i, key + lane, seed + 705.0) - 0.5) * 0.6;
                let (ux, uz) = ((e.b[0] - e.a[0]) / len, (e.b[1] - e.a[1]) / len);
                let [x, z] = pw.xz(
                    e.a[0] + (e.b[0] - e.a[0]) * t - uz * off,
                    e.a[1] + (e.b[1] - e.a[1]) * t + ux * off,
                );
                if in_box(x, z) && clear(x, z) {
                    let yaw = h * PI * 2.0;
                    if tree_at.contains(&(i as i64)) {
                        let s = 0.85 + 0.4 * hash(i, key, seed + 713.0);
                        put(
                            if h < 0.5 {
                                "model.tree"
                            } else if h < 0.85 {
                                "model.tree.maple"
                            } else {
                                "model.tree.birch"
                            },
                            x,
                            z,
                            s,
                            s * (0.95 + 0.15 * h),
                            yaw,
                        );
                    } else {
                        let s = 1.55 + 0.5 * hash(i, key, seed + 715.0);
                        put(
                            if h < 0.9 {
                                "model.bush"
                            } else {
                                "model.bush.small"
                            },
                            x,
                            z,
                            s,
                            s * (0.8 + 0.25 * h),
                            yaw,
                        );
                    }
                }
                i += 1.0;
            }
        }
        for f in pw.fields(&bx) {
            if f.crop != Crop::Stubble {
                continue;
            }
            for [u, v, turn] in pw.bales(&f) {
                let [x, z] = pw.xz(u, v);
                if in_box(x, z) && clear(x, z) {
                    put("model.farm.hayBale", x, z, 1.0, 1.0, pw.grid.angle + turn);
                }
            }
        }
    }

    /// Whether a tree, bush or rock of the woods grows at (x, z) and which, by the draws of `rand` (always in the same
    /// order), into `near` or `far` (and `plants`, those near the town). `thin`: the share of the roll kept.
    pub(super) fn plant(
        &self,
        x: f64,
        z: f64,
        rand: &mut Mulberry32,
        rules: &WoodsRules,
        thin: f64,
        near: &mut Placements,
        far: &mut Placements,
        plants: &mut Vec<PlantPlacement>,
    ) {
        let l = self.l;
        let WoodsRules {
            beach,
            treeline,
            scatter,
            bush_to,
            small_to,
            top,
        } = *rules;
        let dist = l.distance_to_town(x, z);
        let ll = &l.land;
        if dist < APRON + ll.treeline {
            return;
        }
        let forest = fbm(x * 0.025, z * 0.025, l.seed + 7.0, 3, 0.0);
        let mut density =
            smoothstep(0.42 - ll.forest, 0.62 - ll.forest, forest) * 0.85 + 0.06 + ll.forest * 0.25
                - if dist < 14.0 { 0.05 } else { 0.0 };
        if let Some(zones) = l.zones() {
            if zones.edge(ZoneKind::Orchard, x, z) > -3.0 {
                return;
            }
            let wood = zones.share(ZoneKind::Woods, x, z, 8.0);
            density = wood * (0.6 + 0.3 * smoothstep(0.3, 0.6, forest))
                + (1.0 - wood) * (0.12 + 0.08 * smoothstep(0.42, 0.7, forest)) * scatter;
            density *= 1.0 - 0.6 * zones.share(ZoneKind::Meadow, x, z, 6.0);
        }
        if let Some(field) = self.field_point(x, z) {
            if field.hedge < HEDGE_WIDTH {
                return;
            }
            if field.farmed {
                if field.crop != Crop::Pasture {
                    return;
                }
                density *= 0.15;
            }
        }
        if l.watered() && l.water_edge(x, z) > -beach * 0.8 {
            return;
        }
        if top != 0.0 && l.height_at(x, z) > treeline + forest * 10.0 {
            return;
        }
        if let Some(road) = l.roads.near(x, z) {
            if road.dist < road.width / 2.0 + 2.5 {
                return;
            }
        }
        if l.ring > RING && dist > RING && rand.next() < 0.45 {
            return;
        }
        if rand.next() > density * thin {
            return;
        }
        let grove = fbm(x * 0.06 + 40.0, z * 0.06 - 15.0, l.seed + 3.0, 2, 0.0);
        let roll = rand.next();
        let kind = if roll < 0.08 {
            "model.rock"
        } else if roll < bush_to {
            "model.bush"
        } else if roll < small_to {
            "model.bush.small"
        } else if (forest > 0.56 && rand.next() < 1f64.min((0.62 * ll.conifers) / 0.5))
            || (ll.conifers > 0.5 && rand.next() < (ll.conifers - 0.5) * 1.6)
        {
            if rand.next() < 0.4 {
                "model.spruce"
            } else {
                "model.pine"
            }
        } else if grove > 0.55 - 0f64.max(ll.birches - 0.5) * 0.3
            && rand.next() < 1f64.min((0.7 * ll.birches) / 0.5)
        {
            "model.tree.birch"
        } else if rand.next() < 0.35 {
            "model.tree.maple"
        } else {
            "model.tree"
        };
        let tree = kind.starts_with("model.tree") || kind == "model.pine" || kind == "model.spruce";
        let scale = if kind == "model.rock" {
            0.6 + rand.next() * 0.7
        } else if tree {
            0.75 + rand.next() * 0.6
        } else {
            0.8 + rand.next() * 0.6
        };
        let up = scale * (0.9 + rand.next() * 0.25);
        let yaw = rand.next() * PI * 2.0;
        put_plant(
            kind,
            x,
            l.height_at(x, z) - 0.05,
            z,
            scale,
            up,
            yaw,
            l.built.is_none() && dist < SHADOW_RANGE && kind != "model.rock",
            near,
            far,
            plants,
        );
    }

    /// A big world's orchards into `far`: fruit trees in rows across each, by the draws of `draw`.
    pub(super) fn plant_orchards(&self, draw: &mut Mulberry32, far: &mut Placements) {
        let l = self.l;
        if l.zones().is_none() {
            return;
        }
        for zone in &l.orchards {
            let (mut x0o, mut x1o, mut z0o, mut z1o) = (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            );
            for p in &zone.poly {
                x0o = x0o.min(p[0]);
                x1o = x1o.max(p[0]);
                z0o = z0o.min(p[1]);
                z1o = z1o.max(p[1]);
            }
            let along = x1o - x0o >= z1o - z0o;
            let (len, across) = if along {
                (x1o - x0o, z1o - z0o)
            } else {
                (z1o - z0o, x1o - x0o)
            };
            let rows = 1f64.max(((across - 2.0) / ORCHARD_ROWS).floor());
            let per = 1f64.max(((len - 2.0) / ORCHARD_STEP).floor());
            let mut r = 0.0;
            while r < rows {
                let mut k = 0.0;
                while k < per {
                    let u = (len - (per - 1.0) * ORCHARD_STEP) / 2.0
                        + k * ORCHARD_STEP
                        + (draw.next() - 0.5) * 0.6;
                    let v = (across - (rows - 1.0) * ORCHARD_ROWS) / 2.0
                        + r * ORCHARD_ROWS
                        + (draw.next() - 0.5) * 0.6;
                    let (x, z) = if along {
                        (x0o + u, z0o + v)
                    } else {
                        (x0o + v, z0o + u)
                    };
                    let scale = 0.85 + draw.next() * 0.3;
                    let sy = scale * (0.95 + draw.next() * 0.1);
                    let yaw = draw.next() * PI * 2.0;
                    far.entry("model.tree.fruit".into())
                        .or_default()
                        .push(placed(
                            scale,
                            sy,
                            scale,
                            yaw,
                            x,
                            l.height_at(x, z) - 0.05,
                            z,
                        ));
                    k += 1.0;
                }
                r += 1.0;
            }
        }
    }

    /// Grows the woods of the squares a box (m) reaches again (all: None) from each square's own stream. Says which
    /// models' trees changed.
    pub(super) fn woods_blocks(
        &self,
        blocks: &mut [Option<WoodBlock>],
        bx: Option<[f64; 4]>,
    ) -> HashSet<String> {
        let l = self.l;
        let (bx0, bz0, n) = l.block_grid();
        let rules = l.woods_rules();
        let spacing = LAND_BLOCK / BLOCK_GRID as f64;
        let thin = libm::pow(spacing / 4.2, 2.0);
        let mut changed = HashSet::new();
        let size = l.w.max(l.d) + l.ring * 2.0;
        let (x0, z0) = (l.w / 2.0 - size / 2.0, l.d / 2.0 - size / 2.0);
        for b in l.blocks_in(bx) {
            let (bxi, bzi) = (bx0 + (b % n) as f64, bz0 + (b / n) as f64);
            let mut rand = mulberry32(
                (hash(bxi, bzi, f64::from(js::to_int32(l.seed) ^ 0x5eed)) * 4294967296.0).floor(),
            );
            let mut block = WoodBlock::default();
            for gz in 0..BLOCK_GRID {
                for gx in 0..BLOCK_GRID {
                    let x = bxi * LAND_BLOCK + (gx as f64 + rand.next()) * spacing;
                    let z = bzi * LAND_BLOCK + (gz as f64 + rand.next()) * spacing;
                    if x < x0 || z < z0 || x >= x0 + size || z >= z0 + size {
                        continue;
                    }
                    self.plant(
                        x,
                        z,
                        &mut rand,
                        &rules,
                        thin,
                        &mut block.near,
                        &mut block.far,
                        &mut block.plants,
                    );
                }
            }
            self.farm_plants(
                [
                    x0.max(bxi * LAND_BLOCK),
                    z0.max(bzi * LAND_BLOCK),
                    (x0 + size).min((bxi + 1.0) * LAND_BLOCK),
                    (z0 + size).min((bzi + 1.0) * LAND_BLOCK),
                ],
                &mut block.near,
                &mut block.far,
                &mut block.plants,
            );
            if let Some(old) = &blocks[b] {
                changed.extend(old.near.keys().cloned());
                changed.extend(old.far.keys().cloned());
            }
            changed.extend(block.near.keys().cloned());
            changed.extend(block.far.keys().cloned());
            blocks[b] = Some(block);
        }
        changed
    }

    /// The squares' woods gathered into `near` and `far` (square by square, in order), and those near the town.
    pub(super) fn gather_woods(
        &self,
        blocks: &[Option<WoodBlock>],
        near: &mut Placements,
        far: &mut Placements,
        plants: &mut Vec<PlantPlacement>,
    ) {
        for block in blocks.iter().flatten() {
            for (from, into) in [(&block.near, &mut *near), (&block.far, &mut *far)] {
                for (key, list) in from {
                    into.entry(key.clone()).or_default().extend_from_slice(list);
                }
            }
            plants.extend_from_slice(&block.plants);
        }
    }

    /// A height field's lawn flowers of the squares a box reaches grown again into `blocks`; which models' changed.
    pub(super) fn lawn_blocks(
        &self,
        world: &WorldStructure,
        blocks: &mut [Option<FlowerBlock>],
        bx: Option<[f64; 4]>,
    ) -> HashSet<String> {
        let l = self.l;
        let fd = &*FLOWER_DRIFTS;
        let fp = &*FLOWER_PATCHES;
        let (bx0, bz0, n) = l.block_grid();
        let (ww, dd) = (world.width, ground_depth(world));
        let (wu, du) = (ww as usize, dd as usize);
        let paved = super::super::unlawned(world, false);
        let paved_near = super::super::unlawned(world, true);
        let mown = mown_tiles(world, wu, du);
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
        let wet = |x: f64, z: f64| l.watered() && l.water_edge(x, z) > -l.beach * 0.6;
        // (Round the town as one stream's 5000 tries over the town and its apron, as many a square.)
        let (ax0, az0, ax1, az1) = (
            -APRON - 30.0,
            -APRON - 30.0,
            ww + APRON + 30.0,
            dd + APRON + 30.0,
        );
        let tries =
            js::round((5000.0 * LAND_BLOCK * LAND_BLOCK) / ((ax1 - ax0) * (az1 - az0)) * 10.0)
                / 10.0;
        let d = l.growth.lawn_density;
        let mut changed = HashSet::new();
        let standing = |x: f64, z: f64, r: &mut Mulberry32, scale: f64| -> Matrix {
            let yaw = r.next() * PI * 2.0;
            let (px, pz) = (x + r.next(), z + r.next());
            placed(scale, scale, scale, yaw, px, l.height_at(px, pz), pz)
        };
        for b in l.blocks_in(bx) {
            let (bxi, bzi) = (bx0 + (b % n) as f64, bz0 + (b / n) as f64);
            let mut rand = mulberry32(
                (hash(bxi, bzi, f64::from(js::to_int32(l.seed) ^ 0x1a3d)) * 4294967296.0).floor(),
            );
            let mut patch_rand = mulberry32(
                (hash(bxi, bzi, f64::from(js::to_int32(l.seed) ^ 0x5d21f)) * 4294967296.0).floor(),
            );
            let mut out: FlowerBlock = Vec::new();
            let put = |out: &mut FlowerBlock, key: &str, m: Matrix, tile: i32| match out
                .iter_mut()
                .find(|(k, _, _)| k == key)
            {
                Some((_, ms, ts)) => {
                    ms.push(m);
                    ts.push(tile);
                }
                None => out.push((key.to_string(), vec![m], vec![tile])),
            };
            let (tx0, tz0) = (0f64.max(bxi * LAND_BLOCK), 0f64.max(bzi * LAND_BLOCK));
            let (tx1, tz1) = (
                ww.min((bxi + 1.0) * LAND_BLOCK),
                dd.min((bzi + 1.0) * LAND_BLOCK),
            );
            let mut z = tz0;
            while z < tz1 {
                let mut x = tx0;
                while x < tx1 {
                    let i = (z * ww + x) as usize;
                    if paved[i] == 0 {
                        let drift = smoothstep(
                            fd.from,
                            fd.full,
                            value_noise(x / fd.span, z / fd.span, l.seed + 421.0, 0.0),
                        );
                        if rand.next() < fd.single + fd.dense * drift && !wet(x + 0.5, z + 0.5) {
                            let s = 0.8 + rand.next() * 0.5;
                            let m = standing(x, z, &mut rand, s);
                            put(&mut out, "model.flowers", m, i as i32);
                        }
                        if !(d < 1.0 || mown[i] == 0 || !clear_of_paving(x as usize, z as usize)) {
                            let many = smoothstep(
                                fp.from,
                                fp.full,
                                value_noise(x / fd.span, z / fd.span, l.seed + 421.0, 0.0),
                            );
                            if !(many <= 0.0 || wet(x + 0.5, z + 0.5)) {
                                let which = value_noise(
                                    x / fp.kind_span,
                                    z / fp.kind_span,
                                    l.seed + 433.0,
                                    0.0,
                                );
                                let kind = &fp.kinds[if which < fp.split[0] {
                                    0
                                } else if which < fp.split[1] {
                                    1
                                } else {
                                    2
                                }];
                                let copies = (many * fp.dense + patch_rand.next()).floor() as usize;
                                for _ in 0..copies {
                                    let s = 0.85 + patch_rand.next() * 0.5;
                                    let m = standing(x, z, &mut patch_rand, s);
                                    put(&mut out, kind, m, i as i32);
                                }
                            }
                        }
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
            // Lawn detail round the town too, thinning out with distance.
            let count = tries.floor() as usize + usize::from(rand.next() < tries % 1.0);
            for _ in 0..count {
                let x = bxi * LAND_BLOCK + rand.next() * LAND_BLOCK;
                let z = bzi * LAND_BLOCK + rand.next() * LAND_BLOCK;
                if x < ax0 || z < az0 || x >= ax1 || z >= az1 {
                    continue;
                }
                let dist = l.distance_to_town(x, z);
                if dist == 0.0 || rand.next() < dist / 40.0 || wet(x, z) {
                    continue;
                }
                if let Some(road) = l.roads.near(x, z) {
                    if road.dist < road.width / 2.0 + 0.3 {
                        continue;
                    }
                }
                if rand.next() >= 0.1 {
                    continue;
                }
                let s = 0.8 + rand.next() * 0.7;
                let m = standing(x - 0.5, z - 0.5, &mut rand, s);
                if l.roads.on_link(f64::from(m[12]), f64::from(m[14]), 0.0) {
                    continue;
                }
                put(&mut out, "model.flowers", m, -1);
            }
            for at in out.iter_mut() {
                at.1 = thin(std::mem::take(&mut at.1), d);
                at.2 = thin(std::mem::take(&mut at.2), d);
            }
            for (key, _, _) in blocks[b].iter().flatten().chain(out.iter()) {
                changed.insert(key.clone());
            }
            blocks[b] = Some(out);
        }
        changed
    }
}
