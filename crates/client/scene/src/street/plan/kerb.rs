//! A road side's kerb furnished: the taxi rank, streetlights, mailboxes, hydrants, bins, benches and signs.

use super::*;

/// A plot along the kerb: where its frontage, door and driveway are along it.
struct Front {
    l: usize,
    kind: Kind,
    s0: f64,
    s1: f64,
    door: Option<f64>,
    drive: Option<[f64; 2]>,
}

/// The kerb being furnished: where it runs, what is already on it and the parts planned so far by chunk.
struct KerbRun<'k> {
    r: usize,
    side: i8,
    focus: f64,
    kerb: Kerb<'k>,
    has: &'k dyn Fn(&str) -> bool,
    ground: Option<&'k dyn Fn(f64, f64) -> f64>,
    kerb_d: f64,
    mouths: Vec<(f64, f64)>,
    used: Vec<f64>,
    chunks: Vec<(i64, Parts)>,
    touched: HashSet<i64>,
    cells: Vec<Rect>,
}

/// The parts of chunk at (`x`, `z`), added if new.
fn at(chunks: &mut Vec<(i64, Parts)>, x: f64, z: f64) -> &mut Parts {
    let id = key_of(chunk_at(x, z));
    let i = match chunks.iter().position(|(k, _)| *k == id) {
        Some(i) => i,
        None => {
            chunks.push((id, Parts::new()));
            chunks.len() - 1
        }
    };
    &mut chunks[i].1
}

/// Whether `s` is on open kerb, at least `m` from every mouth.
fn clear(kerb: &Kerb, mouths: &[(f64, f64)], s: f64, m: f64) -> bool {
    s > 1.0
        && s < kerb.length - 1.0
        && kerb.open(s)
        && !mouths.iter().any(|(a, b)| s > a - m && s < b + m)
}

/// Whether something already stands within `m` of `s`.
fn near(used: &[f64], s: f64, m: f64) -> bool {
    used.iter().any(|u| (u - s).abs() < m)
}

impl TownStreet<'_> {
    pub(super) fn plan_kerb(&self, r: usize, side: i8, row_ids: &[usize], focus: f64) -> KerbOut {
        let world = self.world;
        let road = self.road(r);
        let has = self.options.has;
        let mut out = KerbOut {
            chunks: Vec::new(),
            touched: HashSet::new(),
            cells: Vec::new(),
            rank: None,
        };
        let Some(kerb) = self.kerb(r, side) else {
            return out;
        };
        let ground_fn = self
            .levels
            .as_ref()
            .map(|lv| move |x: f64, z: f64| lv.at(x, z));
        let ground: Option<&dyn Fn(f64, f64) -> f64> =
            ground_fn.as_ref().map(|g| g as &dyn Fn(f64, f64) -> f64);
        let row = self.kerb_fronts(&kerb, row_ids, focus);
        let mouths = self.kerb_mouths(r, side, &kerb);
        let keep = world
            .pull_over_streets
            .iter()
            .flatten()
            // (The town file numbers its roads in the whole list; `r` counts the streets alone.)
            .find(|b| self.base.roads_at[r].is_some_and(|at| b.road == at as f64))
            .map(|b| b.keep);
        let kerb_d = match keep {
            None => SIDEWALK - KERB - 0.3,
            Some(k) => f64::min(SIDEWALK - KERB - 0.3, k - KERBSIDE_REACH),
        };
        let mut run = KerbRun {
            r,
            side,
            focus,
            kerb,
            has,
            ground,
            kerb_d,
            mouths,
            used: Vec::new(),
            chunks: Vec::new(),
            touched: HashSet::new(),
            cells: Vec::new(),
        };
        let rank = self.kerb_rank(&mut run, &row);
        self.kerb_lights(&mut run, &row);
        self.kerb_mailboxes(&mut run, &row);
        self.kerb_hydrants(&mut run, &row);
        self.kerb_bins(&mut run, &row);
        self.kerb_public(&mut run, &row);
        self.kerb_corner_signs(&mut run, &row);
        self.kerb_verge(&mut run, &row, road);
        if let Some((shelter, sign)) = rank {
            out.rank = Some(RankKerb {
                shelter,
                sign,
                others: run
                    .used
                    .iter()
                    .copied()
                    .filter(|&s| Some(s) != sign && (s - shelter).abs() < RANK_SPAN)
                    .collect(),
            });
        }
        out.touched = run.touched;
        out.cells = run.cells;
        for (id, mut parts) in run.chunks {
            parts.drape(ground);
            let sig = parts.signature();
            out.chunks.push((id, parts, sig));
        }
        out
    }

    /// The plots fronting this kerb, in order along it.
    fn kerb_fronts(&self, kerb: &Kerb, row_ids: &[usize], focus: f64) -> Vec<Front> {
        let along = |(x, z): (f64, f64)| kerb.along(x, z);
        let mut row: Vec<Front> = row_ids
            .iter()
            .map(|&i| {
                let li = self.fronting[i].as_ref().unwrap().l;
                let l = &self.plots[li];
                let at = |u: f64| town_point(l.turned, u, l.edge);
                let (a, b) = (along(at(l.plot.x)), along(at(l.plot.x + l.plot.w)));
                let drive = l.drive.map(|d| {
                    let (p, q) = (along(at(d.x)), along(at(d.x + d.w)));
                    if p <= q { [p, q] } else { [q, p] }
                });
                Front {
                    l: li,
                    kind: self.kind_of(l, focus),
                    s0: f64::min(a, b),
                    s1: f64::max(a, b),
                    door: l.door.map(|d| along(at(d))),
                    drive,
                }
            })
            .collect();
        row.sort_by(|a, b| a.s0.partial_cmp(&b.s0).unwrap_or(std::cmp::Ordering::Equal));
        row
    }

    /// The taxi rank's shelter and sign, if this side has a rank and room for it.
    fn kerb_rank(&self, run: &mut KerbRun, row: &[Front]) -> Option<(f64, Option<f64>)> {
        let kerb = &run.kerb;
        let mouths = &mut run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let r = run.r;
        let side = run.side;
        let has = run.has;
        let ground = run.ground;
        let kerb_d = run.kerb_d;
        let focus = run.focus;
        let touched = &mut run.touched;
        let cells = &mut run.cells;
        let index = &self.index;
        let on = |s: f64, d: f64| kerb.at(s, d);
        macro_rules! free {
            ($r:expr, $m:expr) => {
                self.free(&$r, $m, focus, Some(&mut *touched), Some(&mut *cells))
            };
        }
        let mut rank: Option<(f64, Option<f64>)> = None;
        if !row.is_empty() && self.ranks.iter().any(|(k, _)| *k == (r, side)) {
            let first = side > 0;
            let outward = if first { -1.0 } else { 1.0 };
            let cs = (if first {
                row[0].s0
            } else {
                row[row.len() - 1].s1
            }) + outward * RANK_OUT;
            let [cx, cz] = kerb.at(cs, -RANK_BACK);
            let shelter = Rect {
                x: cx - 1.6,
                z: cz - 1.6,
                w: 3.2,
                d: 3.2,
            };
            if clear(kerb, mouths, cs, 1.6)
                && free!(shelter, 0.2)
                && !index.on_road(cx, cz, 1.0, Some(r))
            {
                let p = at(chunks, cx, cz);
                p.put(
                    has,
                    ground,
                    prop::SHELTER,
                    cx,
                    cz,
                    kerb.yaw(cs),
                    1.0,
                    1.0,
                    0.0,
                );
                blob(&mut p.shadows, cx, cz, 1.7, 0.6, kerb.yaw(cs), 0.35, 0.02);
                rank = Some((cs, None));
                let ss = cs + outward * (RANK_HALF + RANK_GAP + 0.1);
                if clear(kerb, mouths, ss, 0.3) && !near(used, ss, RANK_GAP) {
                    used.push(ss);
                    let [x, z] = on(ss, kerb_d);
                    at(chunks, x, z).put(
                        has,
                        ground,
                        prop::TAXI_SIGN,
                        x,
                        z,
                        kerb.yaw(ss),
                        1.0,
                        1.0,
                        0.0,
                    );
                    rank = Some((cs, Some(ss)));
                    mouths.push((ss - RANK_GAP, ss + RANK_GAP));
                }
                mouths.push((cs - RANK_HALF - RANK_GAP, cs + RANK_HALF + RANK_GAP));
            }
        }
        rank
    }

    /// Streetlights, one per plot width, staggered between the two sides.
    fn kerb_lights(&self, run: &mut KerbRun, row: &[Front]) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let side = run.side;
        let ground = run.ground;
        let kerb_d = run.kerb_d;
        let on = |s: f64, d: f64| kerb.at(s, d);
        let mut lights: Vec<f64> = row
            .iter()
            .map(|f| f.s0 + if side > 0 { 1.2 } else { (f.s1 - f.s0) / 2.0 })
            .collect();
        if let Some(last) = row.last() {
            lights.push(last.s1 + if side > 0 { 1.2 } else { -1.2 });
        }
        for s0 in lights {
            let Some(s) = [0.0, 1.5, -1.5, 3.0, -3.0]
                .iter()
                .map(|d| s0 + d)
                .find(|&s| clear(kerb, mouths, s, 1.2) && !near(used, s, 1.5))
            else {
                continue;
            };
            used.push(s);
            let [x, z] = on(s, kerb_d);
            let p = at(chunks, x, z);
            let yaw = kerb.yaw(s);
            p.props.at_on(x, z, yaw, WALK_Y, ground);
            p.glow.at_on(x, z, yaw, WALK_Y, ground);
            streetlight(&mut p.props, &mut p.glow);
            blob(&mut p.shadows, x, z, 0.32, 0.32, 0.0, 0.45, WALK_Y + 0.004);
            let [px, pz] = on(s, kerb_d + 0.5);
            pool(&mut p.pools, px, pz, 4.2, ground);
        }
    }

    /// Mailboxes in front of every house.
    fn kerb_mailboxes(&self, run: &mut KerbRun, row: &[Front]) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let ground = run.ground;
        let kerb_d = run.kerb_d;
        let on = |s: f64, d: f64| kerb.at(s, d);
        for f in row {
            let Some(door) = f.door else { continue };
            if f.kind != Kind::House && f.kind != Kind::Home {
                continue;
            }
            let away = if f.drive.is_some_and(|d| (d[0] + d[1]) / 2.0 > door) {
                -1.0
            } else {
                1.0
            };
            let Some(s) = [0.95 * away, -0.95 * away, 1.6 * away]
                .iter()
                .map(|d| door + d)
                .find(|&s| clear(kerb, mouths, s, 0.25) && !near(used, s, 0.6))
            else {
                continue;
            };
            used.push(s);
            let [x, z] = on(s, kerb_d);
            let p = at(chunks, x, z);
            let pl = &self.plots[f.l].plot;
            p.props.at_on(
                x,
                z,
                kerb.yaw(s) + (hash(x, z, 9.0) - 0.5) * 0.5,
                WALK_Y,
                ground,
            );
            mailbox(&mut p.props, pick(&MAILBOX, pl.x, pl.z, 3.0));
            blob(
                &mut p.shadows,
                x,
                z,
                0.2,
                0.3,
                kerb.yaw(s),
                0.35,
                WALK_Y + 0.004,
            );
        }
    }

    /// A hydrant every other plot.
    fn kerb_hydrants(&self, run: &mut KerbRun, row: &[Front]) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let side = run.side;
        let ground = run.ground;
        let kerb_d = run.kerb_d;
        let on = |s: f64, d: f64| kerb.at(s, d);
        for (i, f) in row.iter().enumerate() {
            if (i + if side > 0 { 0 } else { 1 }) % 2 != 0 {
                continue;
            }
            let Some(s) = [6.0, 8.0, 4.0, 10.0]
                .iter()
                .map(|d| f.s0 + d)
                .find(|&s| s < f.s1 && clear(kerb, mouths, s, 0.8) && !near(used, s, 1.2))
            else {
                continue;
            };
            used.push(s);
            let [x, z] = on(s, kerb_d);
            let p = at(chunks, x, z);
            p.props
                .at_on(x, z, kerb.yaw(s) + hash(x, z, 5.0) * 0.6, WALK_Y, ground);
            hydrant(
                &mut p.props,
                if hash(x, z, 4.0) < 0.75 {
                    "#B32B24"
                } else {
                    "#D9A520"
                },
            );
            blob(&mut p.shadows, x, z, 0.22, 0.22, 0.0, 0.4, WALK_Y + 0.004);
        }
    }

    /// Bins out by some driveways, on the garden side of the sidewalk.
    fn kerb_bins(&self, run: &mut KerbRun, row: &[Front]) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let ground = run.ground;
        let on = |s: f64, d: f64| kerb.at(s, d);
        for f in row {
            let pl = &self.plots[f.l].plot;
            let Some(drive) = f.drive else { continue };
            if (f.kind != Kind::House && f.kind != Kind::Home) || hash(pl.x, pl.z, 12.0) > 0.6 {
                continue;
            }
            let outer = if (drive[0] + drive[1]) / 2.0 > (f.s0 + f.s1) / 2.0 {
                1.0
            } else {
                -1.0
            };
            let n = if hash(pl.x, pl.z, 13.0) < 0.5 { 2 } else { 1 };
            for k in 0..n {
                let s = (if outer > 0.0 {
                    drive[1] + 0.45
                } else {
                    drive[0] - 0.45
                }) + outer * k as f64 * 0.7;
                if !clear(kerb, mouths, s, 0.35)
                    || near(used, s, 0.5)
                    || s > f.s1 - 0.3
                    || s < f.s0 + 0.3
                {
                    continue;
                }
                used.push(s);
                let [x, z] = on(s, 0.4);
                let p = at(chunks, x, z);
                p.props.at_on(
                    x,
                    z,
                    kerb.yaw(s) + PI + (hash(x, z, 6.0) - 0.5) * 0.3,
                    WALK_Y,
                    ground,
                );
                bin(
                    &mut p.props,
                    BIN[(k + (hash(pl.x, 1.0, 14.0) * 3.0).floor() as usize) % BIN.len()],
                );
                blob(&mut p.shadows, x, z, 0.36, 0.4, 0.0, 0.4, WALK_Y + 0.004);
            }
        }
    }

    /// In front of the public places: planters, benches, litter bins.
    fn kerb_public(&self, run: &mut KerbRun, row: &[Front]) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let has = run.has;
        let ground = run.ground;
        let kerb_d = run.kerb_d;
        let on = |s: f64, d: f64| kerb.at(s, d);
        for f in row {
            if f.kind != Kind::Park && f.kind != Kind::Shop {
                continue;
            }
            let pl = &self.plots[f.l].plot;
            let mut k = (hash(pl.x, pl.z, 70.0) * 2.0).floor() as i64;
            let mut s0 = f.s0 + 2.2;
            while s0 < f.s1 - 2.0 {
                let bench = k % 2 == 1;
                k += 1;
                let found = [0.0, 0.6, -0.6].iter().map(|d| s0 + d).find(|&s| {
                    clear(kerb, mouths, s, if bench { 1.3 } else { 0.8 })
                        && !near(used, s, if bench { 1.5 } else { 1.0 })
                });
                s0 += 3.6;
                let Some(s) = found else { continue };
                used.push(s);
                let [x, z] = on(s, kerb_d);
                let yaw = kerb.yaw(s);
                if bench {
                    let p = at(chunks, x, z);
                    p.put(has, ground, prop::BENCH, x, z, yaw + PI, 1.0, 1.0, 0.0);
                    blob(&mut p.shadows, x, z, 0.95, 0.3, yaw, 0.35, WALK_Y + 0.004);
                    let bs = s + if hash(x, z, 71.0) < 0.5 { -1.2 } else { 1.2 };
                    if clear(kerb, mouths, bs, 0.3) && !near(used, bs, 0.5) {
                        used.push(bs);
                        let [bx, bz] = on(bs, kerb_d);
                        p.put(
                            has,
                            ground,
                            prop::LITTER_BIN,
                            bx,
                            bz,
                            kerb.yaw(bs) + (hash(x, z, 72.0) - 0.5) * 0.5,
                            0.9,
                            0.9,
                            0.0,
                        );
                    }
                } else {
                    let p = at(chunks, x, z);
                    let sc = 0.9 + hash(x, z, 75.0) * 0.15;
                    p.put(
                        has,
                        ground,
                        if hash(x, z, 73.0) < 0.75 {
                            prop::PLANTER
                        } else {
                            prop::FLOWER_TUB
                        },
                        x,
                        z,
                        hash(x, z, 74.0) * 6.28,
                        sc,
                        sc,
                        0.0,
                    );
                    blob(&mut p.shadows, x, z, 0.5, 0.5, 0.0, 0.4, WALK_Y + 0.004);
                }
            }
        }
    }

    /// A street-name sign on the corner at the row's ends.
    fn kerb_corner_signs(&self, run: &mut KerbRun, row: &[Front]) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let side = run.side;
        let has = run.has;
        let ground = run.ground;
        let kerb_d = run.kerb_d;
        let on = |s: f64, d: f64| kerb.at(s, d);
        if !row.is_empty() && side > 0 {
            for s in [row[0].s0 - 0.9, row[row.len() - 1].s1 + 0.9] {
                if !clear(kerb, mouths, s, 0.3) || near(used, s, 0.8) {
                    continue;
                }
                used.push(s);
                let [x, z] = on(s, kerb_d);
                at(chunks, x, z).put(
                    has,
                    ground,
                    prop::SIGN,
                    x,
                    z,
                    kerb.yaw(s) + PI / 4.0,
                    1.0,
                    1.0,
                    0.0,
                );
            }
        }
    }

    /// Where nobody lives along the road: a promenade on the water's side, else now and then a bench with a view.
    fn kerb_verge(&self, run: &mut KerbRun, row: &[Front], road: &RoadPlan) {
        let kerb = &run.kerb;
        let mouths = &run.mouths;
        let used = &mut run.used;
        let chunks = &mut run.chunks;
        let r = run.r;
        let side = run.side;
        let focus = run.focus;
        let ground = run.ground;
        let touched = &mut run.touched;
        let cells = &mut run.cells;
        let on = |s: f64, d: f64| kerb.at(s, d);
        let empty = |s: f64| !row.iter().any(|f| s > f.s0 - 6.0 && s < f.s1 + 6.0);
        if road.lots.is_some_and(|l| l != 0 && l != side) {
            let (mut s, mut k) = (6.0, 0);
            while s < kerb.length - 6.0 {
                if empty(s) && clear(kerb, mouths, s, 1.4) && !near(used, s, 2.0) {
                    if k % 2 == 0 {
                        self.verge_bench(
                            kerb, r, s, -1.1, focus, chunks, used, touched, cells, ground,
                        );
                    } else {
                        let [x, z] = on(s, 0.35);
                        used.push(s);
                        let p = at(chunks, x, z);
                        p.props.at_on(x, z, kerb.yaw(s) + PI, WALK_Y, ground);
                        p.glow.at_on(x, z, kerb.yaw(s) + PI, WALK_Y, ground);
                        streetlight(&mut p.props, &mut p.glow);
                        let [px, pz] = on(s, -0.6);
                        pool(&mut p.pools, px, pz, 4.2, ground);
                    }
                }
                s += 7.0;
                k += 1;
            }
        } else {
            let (mut s, mut run) = (12.0, 0i64);
            while s < kerb.length - 12.0 {
                run = if empty(s) && kerb.open(s) { run + 1 } else { 0 };
                if run >= 40
                    && hash(s, (r * 7) as f64 + side as f64, 81.0) <= 0.6
                    && self.verge_bench(
                        kerb,
                        r,
                        s - 20.0,
                        -1.3,
                        focus,
                        chunks,
                        used,
                        touched,
                        cells,
                        ground,
                    )
                {
                    run = -40;
                }
                s += 1.0;
            }
        }
    }

    /// A bench with a view on the verge at `s`, `d` in from the sidewalk's edge, if there's room (`planKerb`'s `bench`).
    #[allow(clippy::too_many_arguments)]
    fn verge_bench(
        &self,
        kerb: &Kerb,
        r: usize,
        s: f64,
        d: f64,
        focus: f64,
        chunks: &mut Vec<(i64, Parts)>,
        used: &mut Vec<f64>,
        touched: &mut HashSet<i64>,
        cells: &mut Vec<Rect>,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
    ) -> bool {
        let [x, z] = kerb.at(s, d);
        let on_verge = x > 1.0
            && z > 1.0
            && x < self.world.width - 1.0
            && z < self.d - 1.0
            && !self.index.on_road(x, z, 0.4, Some(r))
            && self.free(
                &Rect {
                    x: x - 1.0,
                    z: z - 1.0,
                    w: 2.0,
                    d: 2.0,
                },
                0.2,
                focus,
                Some(touched),
                Some(cells),
            );
        if !on_verge {
            return false;
        }
        used.push(s);
        let id = key_of(chunk_at(x, z));
        let i = match chunks.iter().position(|(k, _)| *k == id) {
            Some(i) => i,
            None => {
                chunks.push((id, Parts::new()));
                chunks.len() - 1
            }
        };
        let p = &mut chunks[i].1;
        p.put(
            self.options.has,
            ground,
            prop::BENCH,
            x,
            z,
            kerb.yaw(s) + PI,
            1.0,
            1.0,
            0.0,
        );
        blob(
            &mut p.shadows,
            x,
            z,
            0.95,
            0.3,
            kerb.yaw(s),
            0.35,
            WALK_Y + 0.004,
        );
        true
    }
}
