//! Where roads meet and cross: junction nodes, overpasses and the pairs held level.

use super::*;

impl<'a> BuiltSurface<'a> {
    /// Where the roads meet.
    pub(super) fn find_nodes(&self) -> Vec<Node> {
        let (roads, lens) = (self.roads, &self.lens);
        struct Found {
            x: f64,
            z: f64,
            atts: Vec<(usize, f64)>,
        }
        let mut found: Vec<Found> = Vec::new();
        let widest = self.widest;
        for (i, r) in roads.iter().enumerate() {
            if r.points.len() < 2 {
                continue;
            }
            let big_l = *lens[i].last().unwrap();
            if r.ends[0] == RoadEnd::Loop {
                found.push(Found {
                    x: r.points[0][0],
                    z: r.points[0][1],
                    atts: vec![(i, 0.0), (i, big_l)],
                });
                continue;
            }
            for (k, s) in [(0, 0.0), (r.points.len() - 1, big_l)] {
                let [x, z] = r.points[k];
                for (q, m) in self.index.around(x, z, widest / 2.0 + JOIN_MARGIN) {
                    if q == i || m.dist > jmax(roads[q].width, r.width) / 2.0 + JOIN_MARGIN {
                        continue;
                    }
                    let p = point_at(&roads[q].points, m.s, &lens[q]).p;
                    found.push(Found {
                        x: p[0],
                        z: p[1],
                        atts: vec![(i, s), (q, m.s)],
                    });
                }
            }
        }
        for (x, z, atts) in self.crossings() {
            found.push(Found { x, z, atts });
        }
        let mut parent: Vec<usize> = (0..found.len()).collect();
        fn root(parent: &mut [usize], i: usize) -> usize {
            if parent[i] == i {
                return i;
            }
            let r = root(parent, parent[i]);
            parent[i] = r;
            r
        }
        for a in 0..found.len() {
            for b in a + 1..found.len() {
                if pmath::hypot(found[a].x - found[b].x, found[a].z - found[b].z) <= NODE_MERGE {
                    let rb = root(&mut parent, b);
                    let ra = root(&mut parent, a);
                    parent[rb] = ra;
                }
            }
        }
        // (A `Map` by root, in the order the roots are first met.)
        let mut group_of: HashMap<usize, usize> = HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for i in 0..found.len() {
            let r = root(&mut parent, i);
            match group_of.get(&r) {
                Some(&g) => groups[g].push(i),
                None => {
                    group_of.insert(r, groups.len());
                    groups.push(vec![i]);
                }
            }
        }
        struct Raw {
            x: f64,
            z: f64,
            atts: Vec<(usize, f64)>,
            reach: HashMap<usize, f64>,
        }
        let mut raw: Vec<Raw> = Vec::new();
        for list in &groups {
            let mut atts: Vec<(usize, f64)> = Vec::new();
            for &f in list {
                for &(road, s) in &found[f].atts {
                    let big_l = *lens[road].last().unwrap();
                    let had = atts
                        .iter()
                        .position(|&(r, t)| r == road && (t - s).abs() <= NODE_MERGE);
                    match had {
                        None => atts.push((road, s)),
                        Some(h) if s < END_NEAR || s > big_l - END_NEAR => atts[h] = (road, s),
                        _ => {}
                    }
                }
            }
            let x = list.iter().fold(0.0, |a, &f| a + found[f].x) / list.len() as f64;
            let z = list.iter().fold(0.0, |a, &f| a + found[f].z) / list.len() as f64;
            raw.push(Raw {
                x,
                z,
                atts,
                reach: HashMap::new(),
            });
        }
        for j in &self.junctions {
            let at = match raw
                .iter()
                .position(|n| pmath::hypot(n.x - j.x, n.z - j.z) <= PLAN_MATCH)
            {
                Some(a) => a,
                None => {
                    let mut ids: Vec<usize> = Vec::new();
                    for a in &j.arms {
                        let r = a.road as usize;
                        if !ids.contains(&r) {
                            ids.push(r);
                        }
                    }
                    let atts = ids
                        .into_iter()
                        .filter(|&r| roads.get(r).is_some_and(|q| q.points.len() >= 2))
                        .map(|r| (r, nearest(&roads[r].points, j.x, j.z, Some(&lens[r])).s))
                        .collect();
                    raw.push(Raw {
                        x: j.x,
                        z: j.z,
                        atts,
                        reach: HashMap::new(),
                    });
                    raw.len() - 1
                }
            };
            for a in &j.arms {
                let e = raw[at].reach.entry(a.road as usize).or_insert(0.0);
                *e = jmax(*e, a.reach);
            }
        }
        raw.into_iter()
            .map(|mut n| {
                n.atts.retain(|&(r, _)| !self.draped(r));
                n
            })
            .filter(|n| n.atts.len() >= 2)
            .map(|n| self.node_of(n.x, n.z, &n.atts, &n.reach))
            .collect()
    }

    /// Whether roads `a` and `b` pass over or under each other without meeting.
    fn passes(&self, a: usize, b: usize) -> bool {
        let r = self.roads;
        r[a].crosses
            .as_ref()
            .is_some_and(|c| c.iter().any(|c| c.road as usize == b))
            || r[b]
                .crosses
                .as_ref()
                .is_some_and(|c| c.iter().any(|c| c.road as usize == a))
    }

    pub(super) fn find_overs(&self) -> Vec<Over> {
        let (roads, lens, profiles) = (self.roads, &self.lens, &self.profiles);
        let mut out: Vec<Over> = Vec::new();
        for (road, r) in roads.iter().enumerate() {
            for c in r.crosses.as_deref().unwrap_or(&[]) {
                let cu = c.road as usize;
                let Some(under) = roads.get(cu) else { continue };
                if cu == road || under.points.len() < 2 || !within(&self.decks[road], c.s) {
                    continue;
                }
                let p = &profiles[road];
                let at = point_at(&r.points, c.s, &lens[road]).p;
                let s_under = nearest(&under.points, at[0], at[1], Some(&lens[cu])).s;
                let mut samples: Vec<(usize, f64)> = Vec::new();
                let (mut closest, mut best) = (None, f64::INFINITY);
                for i in 0..p.y.len() {
                    let off = (p.s[i] as f64 - c.s).abs();
                    if off > CROSS_REACH {
                        continue;
                    }
                    let m = nearest(&under.points, p.x[i] as f64, p.z[i] as f64, Some(&lens[cu]));
                    if m.dist <= under.width / 2.0 + CROSS_MARGIN + PROFILE_STEP {
                        samples.push((i, m.s));
                    } else if off < best {
                        (closest, best) = (Some(i), off);
                    }
                }
                if samples.is_empty()
                    && let Some(i) = closest
                {
                    samples.push((i, s_under));
                }
                out.push(Over {
                    road,
                    under: cu,
                    s: c.s,
                    s_under,
                    samples,
                });
            }
        }
        out
    }

    pub(super) fn find_pairs(&self) -> Vec<Option<Pair>> {
        let roads = self.roads;
        let motor = |r: &RoadPlan| r.kind == Some(RoadKind::Motorway);
        if roads.iter().filter(|r| motor(r)).count() < 2 {
            return roads.iter().map(|_| None).collect();
        }
        roads
            .iter()
            .enumerate()
            .map(|(a, r)| {
                if !motor(r) {
                    return None;
                }
                let p = &self.profiles[a];
                let mut votes: Vec<(usize, usize)> = Vec::new();
                let near: Vec<Vec<(usize, Around)>> = (0..p.y.len())
                    .map(|i| self.index.around(p.x[i] as f64, p.z[i] as f64, PAIR_REACH))
                    .collect();
                for found in &near {
                    let (mut best, mut dist) = (None, PAIR_REACH);
                    for (b, m) in found {
                        if *b != a && motor(&roads[*b]) && m.dist < dist {
                            (best, dist) = (Some(*b), m.dist);
                        }
                    }
                    if let Some(b) = best {
                        match votes.iter_mut().find(|v| v.0 == b) {
                            Some(v) => v.1 += 1,
                            None => votes.push((b, 1)),
                        }
                    }
                }
                votes.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
                let b = votes.first()?.0;
                let mut at = vec![f32::NAN; p.y.len()];
                for (i, found) in near.iter().enumerate() {
                    if let Some((_, m)) = found.iter().find(|f| f.0 == b)
                        && m.dist < PAIR_REACH
                    {
                        at[i] = m.s as f32;
                    }
                }
                Some(Pair { road: b, s: at })
            })
            .collect()
    }

    /// Where two roads' middles cross away from their ends (each road's segments filed by 8 m cell).
    fn crossings(&self) -> Vec<Crossing> {
        // (A `Map` by cell, in the order the cells are first filed.)
        let mut cell_of: HashMap<i64, usize> = HashMap::new();
        let mut cells: Vec<Vec<(usize, usize, f64)>> = Vec::new();
        for (road, r) in self.roads.iter().enumerate() {
            let ls = &self.lens[road];
            for k in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[k], r.points[k + 1]);
                let mut cz = (jmin(az, bz) / 8.0).floor();
                while cz <= (jmax(az, bz) / 8.0).floor() {
                    let mut cx = (jmin(ax, bx) / 8.0).floor();
                    while cx <= (jmax(ax, bx) / 8.0).floor() {
                        let key = cell_key(cx, cz);
                        let seg = (road, k, ls[k]);
                        match cell_of.get(&key) {
                            Some(&c) => cells[c].push(seg),
                            None => {
                                cell_of.insert(key, cells.len());
                                cells.push(vec![seg]);
                            }
                        }
                        cx += 1.0;
                    }
                    cz += 1.0;
                }
            }
        }
        let mut out = Vec::new();
        let mut seen: HashSet<(usize, usize, usize, usize)> = HashSet::new();
        for list in &cells {
            for a in 0..list.len() {
                for b in a + 1..list.len() {
                    let (ra, ka, sa) = list[a];
                    let (rb, kb, sb) = list[b];
                    if ra == rb || self.passes(ra, rb) {
                        continue;
                    }
                    let key = if ra < rb {
                        (ra, ka, rb, kb)
                    } else {
                        (rb, kb, ra, ka)
                    };
                    if !seen.insert(key) {
                        continue;
                    }
                    let (p0, p1) = (self.roads[ra].points[ka], self.roads[ra].points[ka + 1]);
                    let (q0, q1) = (self.roads[rb].points[kb], self.roads[rb].points[kb + 1]);
                    let (dx, dz, ex, ez) =
                        (p1[0] - p0[0], p1[1] - p0[1], q1[0] - q0[0], q1[1] - q0[1]);
                    let det = dx * ez - dz * ex;
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let t = ((q0[0] - p0[0]) * ez - (q0[1] - p0[1]) * ex) / det;
                    let u = ((q0[0] - p0[0]) * dz - (q0[1] - p0[1]) * dx) / det;
                    if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let (s1, s2) = (sa + t * pmath::hypot(dx, dz), sb + u * pmath::hypot(ex, ez));
                    let (l1, l2) = (
                        *self.lens[ra].last().unwrap(),
                        *self.lens[rb].last().unwrap(),
                    );
                    if s1 < END_NEAR || s1 > l1 - END_NEAR || s2 < END_NEAR || s2 > l2 - END_NEAR {
                        continue;
                    }
                    out.push((p0[0] + dx * t, p0[1] + dz * t, vec![(ra, s1), (rb, s2)]));
                }
            }
        }
        out
    }

    fn node_of(
        &self,
        x: f64,
        z: f64,
        list: &[(usize, f64)],
        planned: &HashMap<usize, f64>,
    ) -> Node {
        let (roads, profiles) = (self.roads, &self.profiles);
        let mut atts: Vec<Attach> = list
            .iter()
            .map(|&(road, s)| {
                let r = &roads[road];
                let big_l = profiles[road].len;
                let ring = r.ends[0] == RoadEnd::Loop;
                let through = !ring && s >= END_NEAR && s <= big_l - END_NEAR;
                let merge = !through && r.ends[if s < END_NEAR { 0 } else { 1 }] == RoadEnd::Merge;
                Attach {
                    road,
                    s,
                    from: -1,
                    to: -1,
                    car: r.kind != Some(RoadKind::Trail),
                    through,
                    merge,
                }
            })
            .collect();
        let arms: usize = atts
            .iter()
            .map(|a| {
                if a.car && !a.merge {
                    if a.through { 2 } else { 1 }
                } else {
                    0
                }
            })
            .sum();
        let hold = arms >= 3;
        let copy = atts.clone();
        for (ai, a) in atts.iter_mut().enumerate() {
            let p = &profiles[a.road];
            let n = p.y.len() as i64;
            if n == 0 {
                continue;
            }
            let below = 0.max((n - 1).min((a.s / PROFILE_STEP).floor() as i64));
            let above = (n - 1).min(if a.s >= p.len { n - 1 } else { below + 1 });
            let at = if a.s < END_NEAR {
                0
            } else if a.s > p.len - END_NEAR {
                n - 1
            } else {
                -1
            };
            if hold {
                let half = copy
                    .iter()
                    .enumerate()
                    .filter(|(oi, o)| *oi != ai && o.car)
                    .fold(0.0, |m, (_, o)| jmax(m, carriageway(&roads[o.road]) / 2.0));
                let q = if at >= 0 { at } else { below } as usize;
                let off = pmath::hypot(p.x[q] as f64 - x, p.z[q] as f64 - z);
                let reach = jmax(
                    0.0,
                    jmax(
                        half + KERB_RETURN + CROSSWALK,
                        planned.get(&a.road).copied().unwrap_or(0.0),
                    ) - off,
                );
                let fwd = a.through || at == 0;
                let back = a.through || at == n - 1;
                let lo = if back { a.s - reach } else { a.s };
                let hi = if fwd { a.s + reach } else { a.s };
                let (mut from, mut to) = (n, -1);
                for i in 0..n {
                    let si = p.s[i as usize] as f64;
                    if si < lo - 1e-4 || si > hi + 1e-4 {
                        continue;
                    }
                    from = from.min(i);
                    to = to.max(i);
                }
                if at >= 0 {
                    (from, to) = (from.min(at), to.max(at));
                } else {
                    (from, to) = (from.min(below), to.max(above));
                }
                a.from = from;
                a.to = to;
            } else if at >= 0 {
                a.from = at;
                a.to = at;
            } else {
                (a.from, a.to) = (below, above);
            }
        }
        Node {
            x,
            z,
            atts,
            hold,
            y: 0.0,
        }
    }
}
