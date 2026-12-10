//! One road's profile on its own: sampling a line, smoothing, easing, grade clamps, and the graph helpers they use.

use super::*;

/// A profile's height `s` m along it (its ends' past them).
pub(super) fn profile_y(p: &Profile, s: f64) -> f64 {
    let n = p.y.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 || s <= 0.0 {
        return p.y[0] as f64;
    }
    if s >= p.len {
        return p.y[n - 1] as f64;
    }
    let i = ((n - 2) as f64).min((s / PROFILE_STEP).floor()) as usize;
    let gap = p.s[i + 1] as f64 - p.s[i] as f64;
    let t = (s - p.s[i] as f64) / if gap == 0.0 || gap.is_nan() { 1.0 } else { gap };
    p.y[i] as f64 + (p.y[i + 1] as f64 - p.y[i] as f64) * t
}

/// A network's links by node (CSR).
pub(super) struct Adjacency {
    first: Vec<usize>,
    to: Vec<usize>,
    cost: Vec<f64>,
}

pub(super) fn adjacency(size: usize, pairs: &[(usize, usize, f64)]) -> Adjacency {
    let mut first = vec![0_usize; size + 1];
    for &(a, b, _) in pairs {
        first[a + 1] += 1;
        first[b + 1] += 1;
    }
    for v in 0..size {
        first[v + 1] += first[v];
    }
    let mut fill = first[..size].to_vec();
    let mut to = vec![0_usize; first[size]];
    let mut cost = vec![0.0; first[size]];
    for &(a, b, w) in pairs {
        to[fill[a]] = b;
        cost[fill[a]] = w;
        fill[a] += 1;
        to[fill[b]] = a;
        cost[fill[b]] = w;
        fill[b] += 1;
    }
    Adjacency { first, to, cost }
}

/// One road brought within its grade, moved as little as it can be, held to the samples `fixed`.
pub(super) fn within_road(p: &mut Profile, fixed: &[u8]) {
    let n = p.y.len();
    if n == 0 {
        return;
    }
    let (y, s, floor) = (&mut p.y, &p.s, &p.floor);
    let mut grade = p.grade;
    let mut last: Option<usize> = None;
    for i in 0..n {
        if fixed[i] == 0 {
            continue;
        }
        if let Some(l) = last
            && s[i] > s[l]
        {
            grade = jmax(
                grade,
                (y[i] as f64 - y[l] as f64).abs() / (s[i] as f64 - s[l] as f64),
            );
        }
        last = Some(i);
    }
    let mut up = vec![0.0; n];
    let mut down = vec![0.0; n];
    let mut hi = vec![0.0; n];
    let mut lo = vec![0.0; n];
    for i in 0..n {
        up[i] = jmax(y[i] as f64, floor[i] as f64);
        down[i] = up[i];
        hi[i] = if fixed[i] != 0 {
            y[i] as f64
        } else {
            f64::INFINITY
        };
        lo[i] = if fixed[i] != 0 {
            y[i] as f64
        } else {
            f64::NEG_INFINITY
        };
    }
    let mut sweep = |i: usize, j: usize| {
        let g = grade * (s[i] as f64 - s[j] as f64).abs();
        up[i] = jmin(up[i], up[j] + g);
        down[i] = jmax(down[i], down[j] - g);
        hi[i] = jmin(hi[i], hi[j] + g);
        lo[i] = jmax(lo[i], lo[j] - g);
    };
    for i in 1..n {
        sweep(i, i - 1);
    }
    for i in (0..n - 1).rev() {
        sweep(i, i + 1);
    }
    for i in 0..n {
        if fixed[i] != 0 {
            continue;
        }
        let mid = (up[i] + down[i]) / 2.0;
        y[i] = (if lo[i] <= hi[i] {
            jmin(hi[i], jmax(lo[i], mid))
        } else {
            (lo[i] + hi[i]) / 2.0
        }) as f32;
    }
}

/// The grade-limited envelope of `start` over a network (`sign` 1: each node's least `start[u] + cost`; -1: the greatest less). Dijkstra from every node at once.
pub(super) fn envelope(start: &[f64], edges: &Adjacency, sign: f64) -> Vec<f64> {
    let n = start.len();
    let mut out: Vec<f64> = start.iter().map(|v| sign * v).collect();
    let mut done = vec![false; n];
    let mut heap = MinHeap::default();
    for (v, &key) in out.iter().enumerate() {
        heap.push(v, key);
    }
    while !heap.items.is_empty() {
        let v = heap.pop();
        if done[v] {
            continue;
        }
        done[v] = true;
        for k in edges.first[v]..edges.first[v + 1] {
            let u = edges.to[k];
            let via = out[v] + edges.cost[k];
            if done[u] || via >= out[u] {
                continue;
            }
            out[u] = via;
            heap.push(u, via);
        }
    }
    for v in out.iter_mut() {
        *v *= sign;
    }
    out
}

/// A binary heap of indices by key (its tie order pinned).
#[derive(Default)]
struct MinHeap {
    items: Vec<usize>,
    keys: Vec<f64>,
}

impl MinHeap {
    fn push(&mut self, item: usize, key: f64) {
        self.items.push(item);
        self.keys.push(key);
        let mut i = self.items.len() - 1;
        while i > 0 {
            let p = (i - 1) >> 1;
            if self.keys[p] <= key {
                break;
            }
            self.items.swap(i, p);
            self.keys.swap(i, p);
            i = p;
        }
    }

    fn pop(&mut self) -> usize {
        let top = self.items[0];
        let last_item = self.items.pop().unwrap();
        let last_key = self.keys.pop().unwrap();
        if !self.items.is_empty() {
            self.items[0] = last_item;
            self.keys[0] = last_key;
            let len = self.items.len();
            let mut i = 0;
            loop {
                let (l, r) = (i * 2 + 1, i * 2 + 2);
                let mut m = i;
                if l < len && self.keys[l] < self.keys[m] {
                    m = l;
                }
                if r < len && self.keys[r] < self.keys[m] {
                    m = r;
                }
                if m == i {
                    break;
                }
                self.items.swap(i, m);
                self.keys.swap(i, m);
                i = m;
            }
        }
        top
    }
}

/// `values` along a road (at arc lengths `s`), each averaged with those within `PROFILE_REACH` m of it.
fn averaged(s: &[f32], values: &[f32]) -> Vec<f32> {
    let n = values.len();
    let mut out = vec![0.0_f32; n];
    let (mut a, mut b, mut sum) = (0, 0, 0.0);
    for i in 0..n {
        while b < n && s[b] as f64 <= s[i] as f64 + PROFILE_REACH {
            sum += values[b] as f64;
            b += 1;
        }
        while (s[a] as f64) < s[i] as f64 - PROFILE_REACH {
            sum -= values[a] as f64;
            a += 1;
        }
        out[i] = (sum / (b - a) as f64) as f32;
    }
    out
}

/// A polyline's samples every `PROFILE_STEP` m from its start, its end last, as a profile of `grade`.
pub(super) fn sample_line(points: &[[f64; 2]], ls: &[f64], grade: f64) -> Profile {
    let len = ls.last().copied().unwrap_or(0.0);
    let n = if points.len() < 2 {
        points.len().min(1)
    } else {
        (len / PROFILE_STEP - 1e-6).ceil() as usize + 1
    };
    let (mut s, mut x, mut z) = (vec![0.0_f32; n], vec![0.0_f32; n], vec![0.0_f32; n]);
    let mut k = 0;
    for i in 0..n {
        let at = if i == n - 1 {
            len
        } else {
            i as f64 * PROFILE_STEP
        };
        while k + 2 < ls.len() && ls[k + 1] < at {
            k += 1;
        }
        let a = points[k];
        let b = points.get(k + 1).copied().unwrap_or(a);
        let gap = ls.get(k + 1).map_or(f64::NAN, |l| l - ls[k]);
        let f = clamp01((at - ls[k]) / if gap == 0.0 || gap.is_nan() { 1.0 } else { gap });
        s[i] = at as f32;
        x[i] = (a[0] + (b[0] - a[0]) * f) as f32;
        z[i] = (a[1] + (b[1] - a[1]) * f) as f32;
    }
    Profile {
        len,
        s,
        x,
        z,
        ground: vec![0.0; n],
        y: vec![0.0; n],
        floor: vec![f32::NEG_INFINITY; n],
        pin: vec![0; n],
        grade,
    }
}

/// A road's first height (into `ground` and `y`): the land along its middle line averaged twice over `PROFILE_REACH`.
pub(super) fn ground_of(p: &mut Profile, land: &Land) {
    let n = p.y.len();
    let raw: Vec<f32> = (0..n)
        .map(|i| surface_at(land, p.x[i] as f64, p.z[i] as f64) as f32)
        .collect();
    let mean = averaged(&p.s, &raw);
    // (`Float32Array.map`: each difference rounded to a float.)
    let rest_in: Vec<f32> = raw
        .iter()
        .zip(&mean)
        .map(|(v, m)| (*v as f64 - *m as f64) as f32)
        .collect();
    let rest = averaged(&p.s, &rest_in);
    for i in 0..n {
        p.ground[i] = (mean[i] as f64 + rest[i] as f64) as f32;
    }
    p.y.copy_from_slice(&p.ground);
}

pub(super) fn settle_pass(p: &mut Profile, scratch: &mut [f32]) {
    smooth(p, scratch);
    lift(p);
    clamp_grade(p, true);
    clamp_grade(p, false);
}

/// Three-tap smoothing of a road's heights where it bends by more than `BEND` (not where held, nor at its ends).
fn smooth(p: &mut Profile, scratch: &mut [f32]) {
    let n = p.y.len();
    if n < 3 {
        return;
    }
    scratch[..n].copy_from_slice(&p.y);
    for i in 1..n - 1 {
        let (a, b, c) = (
            scratch[i - 1] as f64,
            scratch[i] as f64,
            scratch[i + 1] as f64,
        );
        if p.pin[i] != 0 || (a - 2.0 * b + c).abs() <= BEND {
            continue;
        }
        p.y[i] = ((a + 2.0 * b + c) / 4.0) as f32;
    }
}

/// A road's samples out either way from its held ones `from`..`to` brought within its grade of them (each of the one
/// before it, outwards, till one already is, or one another junction holds): not below its floor.
pub(super) fn ease_out(p: &mut Profile, from: usize, to: usize) {
    for dir in [1_i64, -1] {
        let mut i = if dir > 0 {
            to as i64 + 1
        } else {
            from as i64 - 1
        };
        while i >= 0 && (i as usize) < p.y.len() && p.pin[i as usize] == 0 {
            let (k, b) = (i as usize, (i - dir) as usize);
            let most = p.grade * (p.s[k] as f64 - p.s[b] as f64).abs();
            let before = p.y[b] as f64;
            let want = jmax(
                p.floor[k] as f64,
                jmin(before + most, jmax(before - most, p.y[k] as f64)),
            );
            if want == p.y[k] as f64 {
                break;
            }
            p.y[k] = want as f32;
            i += dir;
        }
    }
}

/// A road raised where it is lower than its grade allows below its neighbours (never lowered).
pub(super) fn ramp_up(p: &mut Profile) {
    let n = p.y.len();
    for i in 1..n {
        p.y[i] = jmax(
            p.y[i] as f64,
            p.y[i - 1] as f64 - p.grade * (p.s[i] as f64 - p.s[i - 1] as f64),
        ) as f32;
    }
    for i in (0..n.saturating_sub(1)).rev() {
        p.y[i] = jmax(
            p.y[i] as f64,
            p.y[i + 1] as f64 - p.grade * (p.s[i + 1] as f64 - p.s[i] as f64),
        ) as f32;
    }
}

/// A bridge's deck up to its floor.
pub(super) fn lift(p: &mut Profile) {
    for i in 0..p.y.len() {
        if p.y[i] < p.floor[i] {
            p.y[i] = p.floor[i];
        }
    }
}

/// A road's grade clamped to its kind's, sweeping along it (`forward`: from its start).
fn clamp_grade(p: &mut Profile, forward: bool) {
    let n = p.y.len();
    for k in 0..n.saturating_sub(1) {
        let (a, b) = if forward {
            (k, k + 1)
        } else {
            (n - 1 - k, n - 2 - k)
        };
        let most = p.grade * (p.s[b] as f64 - p.s[a] as f64).abs();
        let d = p.y[b] as f64 - p.y[a] as f64;
        if d.abs() <= most {
            continue;
        }
        let excess = d.abs() - most;
        let (up, down) = if d > 0.0 { (a, b) } else { (b, a) };
        let lower = jmin(
            jmax(0.0, p.y[down] as f64 - p.floor[down] as f64),
            excess / 2.0,
        );
        let raise = excess - lower;
        p.y[down] = (p.y[down] as f64 - lower) as f32;
        p.y[up] = (p.y[up] as f64 + raise) as f32;
    }
}
