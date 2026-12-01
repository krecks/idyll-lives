//! Road points, curves and lengths: a port of web/src/game/roads.ts:17-135,1095-1113 (W0-026).

use client_base::{js, noise::lerp, pmath};

pub use client_base::protocol_town::{RoadEnd, RoadPlan};

type Rand<'a> = &'a mut dyn FnMut() -> f64;
pub type Pt = [f64; 2];

/// Road widths (m, kerb to kerb with the sidewalks): the main road and the lanes off it.
pub const MAIN_WIDTH: f64 = 7.0;
pub const LANE_WIDTH: f64 = 6.0;
/// Sidewalk width (including the kerb) on each side of a road.
pub const SIDEWALK: f64 = 1.35;

/// The area a town's roads are laid out in (m).
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct Box {
    pub w: f64,
    pub d: f64,
}

/// How far apart two points are (m).
pub fn dist(a: Pt, b: Pt) -> f64 {
    pmath::hypot(a[0] - b[0], a[1] - b[1])
}
/// `v` to the centimetre, as the roads' points are kept.
pub fn round2(v: f64) -> f64 {
    js::round(v * 100.0) / 100.0
}
/// `lo..hi`, evenly.
pub fn range(rand: Rand, lo: f64, hi: f64) -> f64 {
    lerp(lo, hi, rand())
}

/// Points along a Catmull-Rom curve through `ctrl` (its ends included), about `step` m apart.
pub fn curve(ctrl: &[Pt], step: f64, closed: bool) -> Vec<Pt> {
    let n = ctrl.len() as i64;
    let at = |i: i64| -> Pt {
        if closed {
            ctrl[(((i % n) + n) % n) as usize]
        } else {
            ctrl[i.clamp(0, n - 1) as usize]
        }
    };
    let mut out: Vec<Pt> = Vec::new();
    let spans = if closed { n } else { n - 1 };
    for i in 0..spans {
        let [p0, p1, p2, p3] = [at(i - 1), at(i), at(i + 1), at(i + 2)];
        let k = f64::max(
            2.0,
            (pmath::hypot(p2[0] - p1[0], p2[1] - p1[1]) / step).ceil(),
        ) as i64;
        for j in 0..k {
            let t = j as f64 / k as f64;
            let (t2, t3) = (t * t, t * t * t);
            let c = |a: f64, b: f64, c: f64, d: f64| {
                0.5 * (2.0 * b
                    + (-a + c) * t
                    + (2.0 * a - 5.0 * b + 4.0 * c - d) * t2
                    + (-a + 3.0 * b - 3.0 * c + d) * t3)
            };
            out.push([c(p0[0], p1[0], p2[0], p3[0]), c(p0[1], p1[1], p2[1], p3[1])]);
        }
    }
    out.push(if closed {
        out[0]
    } else {
        ctrl[(n - 1) as usize]
    });
    out
}

/// Arc length at each point of a polyline.
pub fn lengths(pts: &[Pt]) -> Vec<f64> {
    let mut out = vec![0.0];
    for i in 1..pts.len() {
        let prev = out[i - 1];
        out.push(prev + pmath::hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
    }
    out
}

// cache: roads.ts:69 (`roadLengths` and its WeakMap are left out; call `lengths(&road.points)`).

/// The unit direction along a polyline at point `i` (over `span` points either side).
pub fn tangent(pts: &[Pt], i: usize, span: usize) -> Pt {
    let (a, b) = (
        pts[i.saturating_sub(span)],
        pts[(i + span).min(pts.len() - 1)],
    );
    let h = pmath::hypot(b[0] - a[0], b[1] - a[1]);
    let l = if h == 0.0 || h.is_nan() { 1.0 } else { h };
    [(b[0] - a[0]) / l, (b[1] - a[1]) / l]
}

/// The left of a direction (x, z): a quarter turn, as seen from above with z down the page.
pub fn left_of([x, z]: Pt) -> Pt {
    [z, -x]
}
/// The right of a direction (x, z) as seen from above with z down the page and north up (`left_of` turned over).
pub fn right_of([x, z]: Pt) -> Pt {
    [-z, x]
}

/// The point at arc length `s` along a polyline, and the direction there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PointAt {
    pub p: Pt,
    pub t: Pt,
    pub i: usize,
}

/// The point at arc length `s` along a polyline, and the direction there (`ls`: its `lengths`).
pub fn point_at(pts: &[Pt], s: f64, ls: &[f64]) -> PointAt {
    let i = segment_at(ls, s, None);
    let f = fraction_at(ls, i, s);
    let (a, b) = (pts[i], *pts.get(i + 1).unwrap_or(&pts[i]));
    PointAt {
        p: [lerp(a[0], b[0], f), lerp(a[1], b[1], f)],
        t: tangent(pts, if f < 0.5 { i } else { i + 1 }, 1),
        i,
    }
}

/// The segment (its first point) arc length `s` lies on, of arc lengths `ls`: the first whose end is as far as `s`
/// (else the last). Halved down from the whole; walked on from segment `from` (no further back than `s`) if given.
fn segment_at(ls: &[f64], s: f64, from: Option<usize>) -> usize {
    let last = ls.len() as i64 - 2;
    if let Some(from) = from {
        let mut i = from;
        while (i as i64) < last && ls[i + 1] < s {
            i += 1;
        }
        return i;
    }
    let (mut lo, mut hi) = (0usize, last.max(0) as usize);
    while lo < hi {
        let mid = (lo + hi) >> 1;
        if ls[mid + 1] < s {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    lo
}
/// How far along segment `i` arc length `s` is (0..1).
fn fraction_at(ls: &[f64], i: usize, s: f64) -> f64 {
    let d = ls.get(i + 1).copied().unwrap_or(f64::NAN) - ls[i];
    let d = if d == 0.0 || d.is_nan() { 1.0 } else { d };
    let v = (s - ls[i]) / d;
    if v.is_nan() { v } else { v.clamp(0.0, 1.0) }
}

/// A polyline evenly `step` m apart or so (`point_at` at every step from its start to its end, both kept), walked once.
pub fn resample(pts: &[Pt], step: f64, ls: &[f64]) -> Vec<Pt> {
    let l_total = ls[ls.len() - 1];
    let n = f64::max(1.0, js::round(l_total / step)) as usize;
    let mut out: Vec<Pt> = Vec::new();
    let mut i = 0;
    for k in 0..=n {
        let s = (l_total * k as f64) / n as f64;
        i = segment_at(ls, s, Some(i));
        let f = fraction_at(ls, i, s);
        let (a, b) = (pts[i], *pts.get(i + 1).unwrap_or(&pts[i]));
        out.push([lerp(a[0], b[0], f), lerp(a[1], b[1], f)]);
    }
    out
}

/// Whether a polyline turns no more than `most` radians from `half` m before arc length `s` to `half` m after it (its directions there).
pub fn straight_around(pts: &[Pt], s: f64, half: f64, most: f64, ls: &[f64]) -> bool {
    let (a, b) = (point_at(pts, s - half, ls).t, point_at(pts, s + half, ls).t);
    a[0] * b[0] + a[1] * b[1] >= pmath::cos(most)
}

/// A polygon's middle (the mean of its points).
pub fn centroid(poly: &[Pt]) -> Pt {
    let n = poly.len() as f64;
    [
        poly.iter().fold(0.0, |n, p| n + p[0]) / n,
        poly.iter().fold(0.0, |n, p| n + p[1]) / n,
    ]
}

/// Whether a point is inside a polygon (even-odd).
pub fn inside(poly: &[Pt], x: f64, z: f64) -> bool {
    let mut hit = false;
    let mut j = poly.len().wrapping_sub(1);
    for i in 0..poly.len() {
        let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
        if (zi > z) != (zj > z) && x < ((xj - xi) * (z - zi)) / (zj - zi) + xi {
            hit = !hit;
        }
        j = i;
    }
    hit
}

// not ported: roads.test.ts has no case of its own for these functions (it tests render/shared/roads and needs other modules).
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn curve_lengths_point_at() {
        let c = curve(&[[0.0, 0.0], [10.0, 0.0]], 1.0, false);
        assert_eq!(c.len(), 11);
        assert_eq!(c[10], [10.0, 0.0]);
        let ls = lengths(&c);
        assert!((ls[10] - 10.0).abs() < 1e-9);
        let p = point_at(&c, 5.5, &ls);
        assert!((p.p[0] - 5.5).abs() < 1e-9);
        assert_eq!(p.t, [1.0, 0.0]);
        assert_eq!(resample(&c, 5.0, &ls).len(), 3);
        assert!(straight_around(&c, 5.0, 2.0, 0.1, &ls));
    }

    #[test]
    fn polygon_helpers() {
        let sq = [[0.0, 0.0], [4.0, 0.0], [4.0, 4.0], [0.0, 4.0]];
        assert_eq!(centroid(&sq), [2.0, 2.0]);
        assert!(inside(&sq, 1.0, 1.0));
        assert!(!inside(&sq, 5.0, 1.0));
        assert_eq!(round2(1.005 + 0.2), 1.2);
    }
}
