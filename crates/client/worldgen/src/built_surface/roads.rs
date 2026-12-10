//! Solving every road's profile: tiers, grades, joins at nodes.

use super::*;

impl<'a> BuiltSurface<'a> {
    pub(super) fn solve_roads(&mut self) {
        let roads = self.roads;
        for road in 0..self.profiles.len() {
            let draped = self.draped(road);
            let land = &self.land;
            let p = &mut self.profiles[road];
            let n = p.y.len();
            p.pin.fill(0);
            p.floor.fill(f32::NEG_INFINITY);
            if draped {
                for i in 0..n {
                    let v = height_at(land, p.x[i] as f64, p.z[i] as f64) as f32;
                    p.ground[i] = v;
                    p.y[i] = v;
                }
                continue;
            }
            ground_of(p, land);
            for span in bridge_spans(&roads[road]) {
                let mut level = f64::NEG_INFINITY;
                for i in 0..n {
                    let s = p.s[i] as f64;
                    if s >= span[0] && s <= span[1] {
                        level = jmax(level, water_at(land, p.x[i] as f64, p.z[i] as f64));
                    }
                }
                if level > f64::NEG_INFINITY {
                    let hump = jmin(HUMP_MOST, HUMP * (span[1] - span[0]));
                    for i in 0..n {
                        let s = p.s[i] as f64;
                        if s < span[0] || s > span[1] {
                            continue;
                        }
                        p.floor[i] = (level
                            + BRIDGE_CLEAR
                            + hump
                                * pmath::sin(
                                    (std::f64::consts::PI * (s - span[0])) / (span[1] - span[0]),
                                )) as f32;
                    }
                }
            }
        }
        for node in &self.nodes {
            for a in &node.atts {
                if a.from >= 0 {
                    self.profiles[a.road].pin[a.from as usize..=a.to as usize].fill(1);
                }
            }
        }
        let decks: Vec<Vec<f32>> = if self.overs.is_empty() {
            Vec::new()
        } else {
            self.profiles.iter().map(|p| p.floor.clone()).collect()
        };
        let merges: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| self.nodes[n].atts.iter().any(|a| a.merge))
            .collect();
        let solid: Vec<usize> = (0..self.profiles.len())
            .filter(|&r| !self.draped(r))
            .collect();
        let mut scratch = vec![0.0_f32; self.profiles.iter().map(|p| p.y.len()).max().unwrap_or(0)];
        self.clear(&decks);
        self.tiered();
        for _ in 0..PASSES {
            for &r in &solid {
                settle_pass(&mut self.profiles[r], &mut scratch);
            }
            self.clear(&decks);
            self.pair_up();
            for n in 0..self.nodes.len() {
                self.join(n);
            }
            for &r in &solid {
                lift(&mut self.profiles[r]);
            }
        }
        self.tiered();
        for &r in &solid {
            lift(&mut self.profiles[r]);
        }
        self.clear(&decks);
        self.pair_up();
        for &r in &solid {
            lift(&mut self.profiles[r]);
        }
        for r in 0..self.profiles.len() {
            if !self.draped(r)
                && (self.pairs[r].is_some() || self.overs.iter().any(|o| o.road == r))
            {
                ramp_up(&mut self.profiles[r]);
            }
        }
        // (Each ramp's end at its carriageway's height once more, the ramp on from it brought within its grade: the lifts
        // since moved them apart. The carriageway left as it is: held level there, it would step up or down either side.)
        for n in merges {
            let atts = self.nodes[n].atts.clone();
            let ways: Vec<(usize, usize, Vec<f32>)> = atts
                .iter()
                .filter(|a| !a.merge && a.from >= 0)
                .map(|a| {
                    let (from, to) = (a.from as usize, a.to as usize);
                    (a.road, from, self.profiles[a.road].y[from..=to].to_vec())
                })
                .collect();
            self.join(n);
            for (road, from, was) in ways {
                self.profiles[road].y[from..from + was.len()].copy_from_slice(&was);
            }
            for a in atts.iter().filter(|a| a.merge && a.from >= 0) {
                ease_out(&mut self.profiles[a.road], a.from as usize, a.to as usize);
            }
        }
    }

    fn clear(&mut self, decks: &[Vec<f32>]) {
        if !self.overs.is_empty() {
            self.clear_over(decks);
        }
    }

    fn clear_over(&mut self, decks: &[Vec<f32>]) {
        for r in 0..self.profiles.len() {
            if self.pairs[r].is_some() || self.overs.iter().any(|o| o.road == r) {
                self.profiles[r].floor.copy_from_slice(&decks[r]);
            }
        }
        for o in 0..self.overs.len() {
            for k in 0..self.overs[o].samples.len() {
                let (i, s) = self.overs[o].samples[k];
                let v = self.road_y(self.overs[o].under, s) + CROSS_CLEAR;
                let f = &mut self.profiles[self.overs[o].road].floor;
                f[i] = jmax(f[i] as f64, v) as f32;
            }
        }
        let floor_at = |profiles: &[Profile], road: usize, s: f64| {
            let n = profiles[road].s.len() as i64;
            let i = 0.max((n - 1).min((s / PROFILE_STEP).floor() as i64));
            let was = &profiles[road].floor;
            jmax(
                was[i as usize] as f64,
                was[(n - 1).min(i + 1) as usize] as f64,
            )
        };
        let shared: Vec<Option<Vec<f32>>> = self
            .pairs
            .iter()
            .enumerate()
            .map(|(a, pair)| {
                let pair = pair.as_ref()?;
                let mut f = self.profiles[a].floor.clone();
                for i in 0..f.len() {
                    if !pair.s[i].is_nan() {
                        f[i] = jmax(
                            f[i] as f64,
                            floor_at(&self.profiles, pair.road, pair.s[i] as f64),
                        ) as f32;
                    }
                }
                Some(f)
            })
            .collect();
        for (a, f) in shared.into_iter().enumerate() {
            if let Some(f) = f {
                self.profiles[a].floor = f;
            }
        }
    }

    fn pair_up(&mut self) {
        if !self.pairs.iter().any(|p| p.is_some()) {
            return;
        }
        let next: Vec<Option<Vec<f32>>> = self
            .pairs
            .iter()
            .enumerate()
            .map(|(a, pair)| {
                let pair = pair.as_ref()?;
                let mut y = self.profiles[a].y.clone();
                for i in 0..y.len() {
                    if !pair.s[i].is_nan() {
                        y[i] =
                            ((y[i] as f64 + self.road_y(pair.road, pair.s[i] as f64)) / 2.0) as f32;
                    }
                }
                Some(y)
            })
            .collect();
        for (a, y) in next.into_iter().enumerate() {
            if let Some(y) = y {
                self.profiles[a].y = y;
            }
        }
    }

    pub(super) fn draped(&self, road: usize) -> bool {
        self.roads[road].kind == Some(RoadKind::Trail)
    }

    fn tier(&self, road: usize) -> u8 {
        let r = &self.roads[road];
        if r.kind == Some(RoadKind::Trail) {
            return 0;
        }
        if r.kind == Some(RoadKind::Country) && (self.apart || self.joins[road] < 2) {
            2
        } else {
            1
        }
    }

    fn tiered(&mut self) {
        let was: Vec<Vec<f32>> = self.profiles.iter().map(|p| p.y.clone()).collect();
        self.apart = false;
        self.within_grades(|me, r| me.tier(r) == 1);
        let town = |me: &Self, r: usize| {
            !matches!(
                me.roads[r].kind.unwrap_or(RoadKind::Street),
                RoadKind::Country | RoadKind::Motorway | RoadKind::Ramp
            ) && !me.draped(r)
        };
        let moved = (0..self.profiles.len()).any(|r| {
            town(self, r)
                && self.profiles[r]
                    .y
                    .iter()
                    .zip(&was[r])
                    .any(|(y, w)| (*y as f64 - *w as f64).abs() > TOWN_GIVE)
        });
        if moved {
            self.apart = true;
            for r in 0..self.profiles.len() {
                if !town(self, r) {
                    self.profiles[r].y.copy_from_slice(&was[r]);
                } else {
                    let p = &mut self.profiles[r];
                    for i in 0..p.y.len() {
                        let w = was[r][i] as f64;
                        p.y[i] = (w + jmax(-TOWN_GIVE, jmin(TOWN_GIVE, p.y[i] as f64 - w))) as f32;
                    }
                }
            }
            self.within_grades(|me, r| me.tier(r) == 1);
        }
        let mut fixed: Vec<Vec<u8>> = (0..self.profiles.len())
            .map(|r| vec![u8::from(self.tier(r) == 1); self.profiles[r].y.len()])
            .collect();
        let mut settled = vec![0_u8; self.nodes.len()];
        let mut touching: Vec<Vec<usize>> = vec![Vec::new(); self.profiles.len()];
        for (n, node) in self.nodes.iter().enumerate() {
            for a in &node.atts {
                touching[a.road].push(n);
            }
        }
        // `road` None: its streets' and lanes'.
        let settle = |me: &mut Self,
                      fixed: &mut [Vec<u8>],
                      settled: &mut [u8],
                      n: usize,
                      road: Option<usize>| {
            let picks = |me: &Self, a: &Attach| match road {
                Some(r) => a.road == r,
                None => me.tier(a.road) == 1,
            };
            let node = &me.nodes[n];
            let merging = node.atts.iter().any(|a| a.merge)
                && node.atts.iter().any(|a| !a.merge && picks(me, a));
            let (mut sum, mut count) = (0.0, 0);
            for a in &node.atts {
                if a.from < 0 || !picks(me, a) || (merging && a.merge) {
                    continue;
                }
                for i in a.from..=a.to {
                    sum += me.profiles[a.road].y[i as usize] as f64;
                }
                count += a.to - a.from + 1;
            }
            if count == 0 {
                return;
            }
            settled[n] = 1;
            let y = sum / count as f64;
            me.nodes[n].y = y;
            for k in 0..me.nodes[n].atts.len() {
                let a = me.nodes[n].atts[k];
                if a.from < 0 {
                    continue;
                }
                me.profiles[a.road].y[a.from as usize..=a.to as usize].fill(y as f32);
                fixed[a.road][a.from as usize..=a.to as usize].fill(1);
            }
        };
        for n in 0..self.nodes.len() {
            settle(self, &mut fixed, &mut settled, n, None);
        }
        for r in 0..self.profiles.len() {
            if self.tier(r) != 2 {
                continue;
            }
            within_road(&mut self.profiles[r], &fixed[r]);
            fixed[r].fill(1);
            for &n in &touching[r] {
                if settled[n] == 0 {
                    settle(self, &mut fixed, &mut settled, n, Some(r));
                }
            }
        }
    }

    fn within_grades(&mut self, only: impl Fn(&Self, usize) -> bool) {
        let mut base: Vec<usize> = Vec::new();
        let mut total = 0;
        for p in &self.profiles {
            base.push(total);
            total += p.y.len();
        }
        let size = total + self.nodes.len();
        let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
        let only_r: Vec<bool> = (0..self.profiles.len()).map(|r| only(self, r)).collect();
        for (r, p) in self.profiles.iter().enumerate() {
            if only_r[r] {
                for i in 0..p.y.len().saturating_sub(1) {
                    pairs.push((
                        base[r] + i,
                        base[r] + i + 1,
                        p.grade * (p.s[i + 1] as f64 - p.s[i] as f64),
                    ));
                }
            }
        }
        for (n, node) in self.nodes.iter().enumerate() {
            for a in &node.atts {
                if only_r[a.road] && a.from >= 0 {
                    for i in a.from..=a.to {
                        pairs.push((total + n, base[a.road] + i as usize, 0.0));
                    }
                }
            }
        }
        let edges = adjacency(size, &pairs);
        let mut start = vec![0.0; size];
        for (r, p) in self.profiles.iter().enumerate() {
            for i in 0..p.y.len() {
                start[base[r] + i] = jmax(p.y[i] as f64, p.floor[i] as f64);
            }
        }
        let hub_of = |start: &mut Vec<f64>, sign: f64| {
            for (n, node) in self.nodes.iter().enumerate() {
                let mut v = sign * f64::INFINITY;
                for a in &node.atts {
                    if a.from < 0 || !only_r[a.road] {
                        continue;
                    }
                    for i in a.from..=a.to {
                        let s = start[base[a.road] + i as usize];
                        v = if sign > 0.0 { jmin(v, s) } else { jmax(v, s) };
                    }
                }
                start[total + n] = if v.is_finite() { v } else { 0.0 };
            }
        };
        hub_of(&mut start, 1.0);
        let upper = envelope(&start, &edges, 1.0);
        hub_of(&mut start, -1.0);
        let lower = envelope(&start, &edges, -1.0);
        let floors = if self.overs.is_empty() {
            None
        } else {
            let mut least = vec![f64::NEG_INFINITY; size];
            for (r, p) in self.profiles.iter().enumerate() {
                for i in 0..p.y.len() {
                    least[base[r] + i] = p.floor[i] as f64;
                }
            }
            Some(envelope(&least, &edges, -1.0))
        };
        for (r, p) in self.profiles.iter_mut().enumerate() {
            if !only_r[r] {
                continue;
            }
            for i in 0..p.y.len() {
                let mid = (upper[base[r] + i] + lower[base[r] + i]) / 2.0;
                p.y[i] = match &floors {
                    Some(f) => jmax(mid, f[base[r] + i]),
                    None => mid,
                } as f32;
            }
        }
    }

    fn join(&mut self, n: usize) {
        let node = &self.nodes[n];
        let first = node
            .atts
            .iter()
            .map(|a| self.tier(a.road))
            .min()
            .unwrap_or(0);
        let merging = node.atts.iter().any(|a| a.merge)
            && node
                .atts
                .iter()
                .any(|a| !a.merge && self.tier(a.road) == first);
        let (mut sum, mut count) = (0.0, 0);
        for a in node
            .atts
            .iter()
            .filter(|o| self.tier(o.road) == first && !(merging && o.merge))
        {
            if a.from < 0 {
                continue;
            }
            let y = &self.profiles[a.road].y;
            for i in a.from..=a.to {
                sum += y[i as usize] as f64;
            }
            count += a.to - a.from + 1;
        }
        let y = if count != 0 { sum / count as f64 } else { 0.0 };
        self.nodes[n].y = y;
        for k in 0..self.nodes[n].atts.len() {
            let a = self.nodes[n].atts[k];
            if a.from >= 0 {
                self.profiles[a.road].y[a.from as usize..=a.to as usize].fill(y as f32);
            }
        }
    }
}
