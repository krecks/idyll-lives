//! Nearest point, crossings, side-by-side, sharpest turn: a port of web/src/game/roads.ts:136-383 (W0-027).

use std::collections::HashMap;

use client_base::{noise::lerp, pmath};

use crate::roads_basics::{Pt, RoadPlan};
use client_base::protocol_town::RoadKind;

/// One pair `sideBySide` found: the roads' indexes, the stretch's length (m) and where it starts.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SideBySide {
    pub a: usize,
    pub b: usize,
    pub length: f64,
    pub at: Pt,
}

/// Two roads (not trails) running side by side a little apart: per pair, the longest stretch (m) of
/// the first that runs along the second (heading its way within about 25°) with their middle lines
/// more than `same` m apart (on one middle line the simulation takes them for one road there) and
/// less than their widths' mean (their lanes overlap: cars on them meet nose to nose). Those
/// longer than `longest` m, the longest first; `only`: pairs one of which is of that kind.
/// (TS defaults: `longest` 0, `only` none, `same` 0.1.)
pub fn side_by_side(
    roads: &[RoadPlan],
    longest: f64,
    only: Option<RoadKind>,
    same: f64,
) -> Vec<SideBySide> {
    let mut out: Vec<SideBySide> = Vec::new();
    let boxes: Vec<[f64; 4]> = roads.iter().map(box_of).collect();
    let mut grids: Vec<Option<SegmentGrid>> = (0..roads.len()).map(|_| None).collect();
    for (i, ra) in roads.iter().enumerate() {
        if ra.kind == Some(RoadKind::Trail) {
            continue;
        }
        let a_pts = metres(&ra.points);
        for (j, rb) in roads.iter().enumerate() {
            if j <= i
                || rb.kind == Some(RoadKind::Trail)
                || (only.is_some() && ra.kind != only && rb.kind != only)
            {
                continue;
            }
            if apart(&boxes[i], &boxes[j], (ra.width + rb.width) / 2.0) {
                continue;
            }
            let (mut run, mut best, mut at) = (0.0_f64, 0.0_f64, a_pts[0]);
            let grid = grids[j].get_or_insert_with(|| segment_grid(&rb.points));
            for (k, by) in beside_mask(&a_pts, ra, rb, same, Some(grid))
                .into_iter()
                .enumerate()
            {
                run = if by { run + 1.0 } else { 0.0 };
                // (A run of n points a metre apart is n - 1 m long.)
                if run - 1.0 > best {
                    best = run - 1.0;
                    at = a_pts[k];
                }
            }
            if best > longest {
                out.push(SideBySide {
                    a: i,
                    b: j,
                    length: best,
                    at,
                });
            }
        }
    }
    out.sort_by(|x, y| {
        (y.length - x.length)
            .partial_cmp(&0.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    out
}

/// The longest stretch (m) of `road` that runs side by side with any of `others` (not trails), as
/// `side_by_side` measures it against one: a stretch beside one road and then straight on beside the
/// next counts whole. (TS default: `same` 0.1.)
pub fn beside_any(road: &RoadPlan, others: &[RoadPlan], same: f64) -> f64 {
    let a_pts = metres(&road.points);
    let bx = box_of(road);
    let mut by = vec![false; a_pts.len()];
    for rb in others {
        if rb.kind == Some(RoadKind::Trail)
            || apart(&bx, &box_of(rb), (road.width + rb.width) / 2.0)
        {
            continue;
        }
        for (k, b) in beside_mask(&a_pts, road, rb, same, None)
            .into_iter()
            .enumerate()
        {
            by[k] = by[k] || b;
        }
    }
    let (mut run, mut best) = (0.0_f64, 0.0_f64);
    for b in by {
        run = if b { run + 1.0 } else { 0.0 };
        best = best.max(run - 1.0);
    }
    best
}

/// A polyline's bounds: least x, least z, most x, most z.
fn box_of(r: &RoadPlan) -> [f64; 4] {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for p in &r.points {
        b = [
            b[0].min(p[0]),
            b[1].min(p[1]),
            b[2].max(p[0]),
            b[3].max(p[1]),
        ];
    }
    b
}

/// Whether two bounds are further apart than `far` m.
fn apart(p: &[f64; 4], q: &[f64; 4], far: f64) -> bool {
    p[0] > q[2] + far || q[0] > p[2] + far || p[1] > q[3] + far || q[1] > p[3] + far
}

/// Every metre along a polyline.
fn metres(pts: &[Pt]) -> Vec<Pt> {
    let mut at: Vec<Pt> = Vec::new();
    for i in 1..pts.len() {
        let (a, b) = (pts[i - 1], pts[i]);
        let n = f64::max(1.0, pmath::hypot(b[0] - a[0], b[1] - a[1]).ceil()) as usize;
        for k in 0..n {
            at.push([
                lerp(a[0], b[0], k as f64 / n as f64),
                lerp(a[1], b[1], k as f64 / n as f64),
            ]);
        }
    }
    at.push(pts[pts.len() - 1]);
    at
}

/// A polyline's segments (by their end's index, from 1) filed by the `SEG_CELL` m cells their bounds cover.
/// (Looked up only, never walked: a `HashMap`; each cell's list keeps push order.)
pub type SegmentGrid = HashMap<i64, Vec<usize>>;
pub const SEG_CELL: f64 = 16.0;
/// A `SegmentGrid`'s key for cell (`cx`, `cz`).
pub fn grid_key(cx: i64, cz: i64) -> i64 {
    cx * 65536 + cz
}
pub fn segment_grid(pts: &[Pt]) -> SegmentGrid {
    let mut grid: SegmentGrid = HashMap::new();
    for s in 1..pts.len() {
        let ([ax, az], [bx, bz]) = (pts[s - 1], pts[s]);
        let cz0 = (az.min(bz) / SEG_CELL).floor() as i64;
        let cz1 = (az.max(bz) / SEG_CELL).floor() as i64;
        let cx0 = (ax.min(bx) / SEG_CELL).floor() as i64;
        let cx1 = (ax.max(bx) / SEG_CELL).floor() as i64;
        for cz in cz0..=cz1 {
            for cx in cx0..=cx1 {
                grid.entry(grid_key(cx, cz)).or_default().push(s);
            }
        }
    }
    grid
}

/// Per point of `a_pts` (`ra`'s `metres`), whether it runs alongside `rb` there (`side_by_side`). `grid`:
/// `rb`'s segments filed (`segment_grid`): only those within reach of a point are looked at (the
/// nearest is one of them whenever it is near enough to count), in the same order.
fn beside_mask(
    a_pts: &[Pt],
    ra: &RoadPlan,
    rb: &RoadPlan,
    same: f64,
    grid: Option<&SegmentGrid>,
) -> Vec<bool> {
    let far = (ra.width + rb.width) / 2.0;
    let all: Vec<usize> = (1..rb.points.len()).collect();
    a_pts
        .iter()
        .enumerate()
        .map(|(k, pt)| {
            // The nearest of the second's segments: how far, the way it runs, and whether it's past
            // either end of it (beyond its end it isn't alongside it).
            let (mut d, mut tx, mut tz, mut past) = (f64::INFINITY, 0.0, 0.0, false);
            let near: Vec<usize>;
            let segs: &[usize] = if let Some(grid) = grid {
                let mut found: Vec<usize> = Vec::new();
                let cz1 = ((pt[1] + far) / SEG_CELL).floor() as i64;
                let cx1 = ((pt[0] + far) / SEG_CELL).floor() as i64;
                for cz in ((pt[1] - far) / SEG_CELL).floor() as i64..=cz1 {
                    for cx in ((pt[0] - far) / SEG_CELL).floor() as i64..=cx1 {
                        if let Some(list) = grid.get(&grid_key(cx, cz)) {
                            found.extend_from_slice(list);
                        }
                    }
                }
                // (None within reach: not alongside, whichever is nearest.)
                if found.is_empty() {
                    return false;
                }
                found.sort_unstable();
                found.dedup();
                near = found;
                &near
            } else {
                &all
            };
            for &s in segs {
                let ([ax, az], [bx, bz]) = (rb.points[s - 1], rb.points[s]);
                let (dx, dz) = (bx - ax, bz - az);
                let l2 = nz(dx * dx + dz * dz);
                let f = (((pt[0] - ax) * dx + (pt[1] - az) * dz) / l2).clamp(0.0, 1.0);
                let e = pmath::hypot(pt[0] - ax - f * dx, pt[1] - az - f * dz);
                if e < d {
                    d = e;
                    tx = dx / l2.sqrt();
                    tz = dz / l2.sqrt();
                    past = (f == 0.0 && s == 1) || (f == 1.0 && s == rb.points.len() - 1);
                }
            }
            let (u, v) = (
                a_pts[k.saturating_sub(1)],
                a_pts[(k + 1).min(a_pts.len() - 1)],
            );
            let l = nz(pmath::hypot(v[0] - u[0], v[1] - u[1]));
            let along = (((v[0] - u[0]) * tx + (v[1] - u[1]) * tz) / l).abs() > 0.9;
            d > same && d < far && along && !past
        })
        .collect()
}

/// JS `x || 1` for a number.
fn nz(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() { 1.0 } else { x }
}

/// The sharpest turn of a polyline and where.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Turn {
    pub angle: f64,
    pub s: f64,
}

/// The sharpest a polyline turns over two spans of `span` m: at each arc length `s` (a metre
/// apart), the angle (radians) between its chords from `s - span` to `s` and from `s` to
/// `s + span`. The worst, and where (`s`); 0 for a line shorter than two spans. (TS default: `span` 20.)
pub fn sharpest_turn(pts: &[Pt], span: f64) -> Turn {
    let ls = crate::roads_basics::lengths(pts);
    let l_total = ls[ls.len() - 1];
    let mut i = 0usize;
    // (Walking along: each `s` asked for is further than the last.)
    let at = |s: f64, from: usize| -> (Pt, usize) {
        let mut k = from;
        while (k as i64) < ls.len() as i64 - 2 && ls[k + 1] < s {
            k += 1;
        }
        let d = ls.get(k + 1).copied().unwrap_or(f64::NAN) - ls[k];
        let f = ((s - ls[k]) / nz(d)).clamp(0.0, 1.0);
        let (a, b) = (pts[k], *pts.get(k + 1).unwrap_or(&pts[k]));
        ([lerp(a[0], b[0], f), lerp(a[1], b[1], f)], k)
    };
    let (mut j, mut k) = (0usize, 0usize);
    let mut best = Turn { angle: 0.0, s: 0.0 };
    let mut s = span;
    while s <= l_total - span {
        let (p0, i0) = at(s - span, i);
        let (p1, i1) = at(s, j);
        let (p2, i2) = at(s + span, k);
        (i, j, k) = (i0, i1, i2);
        let turn = pmath::atan2(
            (p1[0] - p0[0]) * (p2[1] - p1[1]) - (p1[1] - p0[1]) * (p2[0] - p1[0]),
            (p1[0] - p0[0]) * (p2[0] - p1[0]) + (p1[1] - p0[1]) * (p2[1] - p1[1]),
        )
        .abs();
        if turn > best.angle {
            best = Turn { angle: turn, s };
        }
        s += 1.0;
    }
    best
}

/// The nearest point of a polyline: its distance, arc length and which side (+1: the left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Nearest {
    pub dist: f64,
    pub s: f64,
    pub side: i8,
}

/// The nearest point of a polyline: its distance, arc length and which side (+1: the left).
pub fn nearest(pts: &[Pt], x: f64, z: f64, ls: Option<&[f64]>) -> Nearest {
    let (mut dist, mut at, mut along, mut side) = (f64::INFINITY, 0usize, 0.0, 1i8);
    for i in 0..pts.len().saturating_sub(1) {
        let ([ax, az], [bx, bz]) = (pts[i], pts[i + 1]);
        let (dx, dz) = (bx - ax, bz - az);
        let l2 = nz(dx * dx + dz * dz);
        let t = (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0);
        let d = pmath::hypot(x - (ax + dx * t), z - (az + dz * t));
        if d < dist {
            // Left of the way along: (dx, dz) turned a quarter, as `left_of`.
            let cross = (x - ax) * dz - (z - az) * dx;
            (dist, at, along, side) = (d, i, t * l2.sqrt(), if cross >= 0.0 { 1 } else { -1 });
        }
    }
    // (The arc length to the nearest segment's start, summed as `lengths` sums it, only that far: most ask how far only.)
    let mut s = ls.map_or(0.0, |ls| ls.get(at).copied().unwrap_or(0.0));
    if ls.is_none() {
        for i in 1..=at {
            s += pmath::hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]);
        }
    }
    Nearest {
        dist,
        s: s + along,
        side,
    }
}

/// A long polyline's segments in runs of `NEAR_RUN`, each with its bounds (`nearest_on`).
const NEAR_RUN: usize = 16;
// cache: roads.ts:323 (`nearRuns` WeakMap left out; the runs' bounds are recomputed per call).

/// `nearest` for a long polyline (`pts`, its arc lengths `ls`) asked many times: the same answer, looking only at
/// the runs of its segments whose bounds come nearer than the nearest found yet.
pub fn nearest_on(pts: &[Pt], ls: &[f64], x: f64, z: f64) -> Nearest {
    let n = pts.len().saturating_sub(1);
    let runs = n.div_ceil(NEAR_RUN);
    let mut boxes = vec![0.0_f64; runs * 4];
    for r in 0..runs {
        let (mut x0, mut z0, mut x1, mut z1) = (
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        );
        for p in &pts[r * NEAR_RUN..=n.min((r + 1) * NEAR_RUN)] {
            (x0, z0, x1, z1) = (x0.min(p[0]), z0.min(p[1]), x1.max(p[0]), z1.max(p[1]));
        }
        boxes[r * 4..r * 4 + 4].copy_from_slice(&[x0, z0, x1, z1]);
    }
    let (mut dist, mut at, mut along, mut side) = (f64::INFINITY, 0usize, 0.0, 1i8);
    for r in 0..runs {
        // (A run whose bounds lie further off than the nearest yet has nothing nearer: past it, with a hair to spare.)
        let off = pmath::hypot(
            (boxes[r * 4] - x).max(0.0).max(x - boxes[r * 4 + 2]),
            (boxes[r * 4 + 1] - z).max(0.0).max(z - boxes[r * 4 + 3]),
        );
        if off > dist + 1e-6 {
            continue;
        }
        for i in r * NEAR_RUN..n.min((r + 1) * NEAR_RUN) {
            let ([ax, az], [bx, bz]) = (pts[i], pts[i + 1]);
            let (dx, dz) = (bx - ax, bz - az);
            let l2 = nz(dx * dx + dz * dz);
            let t = (((x - ax) * dx + (z - az) * dz) / l2).clamp(0.0, 1.0);
            let d = pmath::hypot(x - (ax + dx * t), z - (az + dz * t));
            if d < dist {
                let cross = (x - ax) * dz - (z - az) * dx;
                (dist, at, along, side) = (d, i, t * l2.sqrt(), if cross >= 0.0 { 1 } else { -1 });
            }
        }
    }
    Nearest {
        dist,
        s: ls[at] + along,
        side,
    }
}

/// Where two segments' lines cross: how far along each (`t` on the first, `u` on the second).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cross {
    pub t: f64,
    pub u: f64,
}

/// Where segment `p`→`q` crosses segment `a`→`b`: how far along each (0..1, either may be outside: the lines' crossing);
/// None if they run side by side.
pub fn segment_cross(p: Pt, q: Pt, a: Pt, b: Pt) -> Option<Cross> {
    let (ux, uz, vx, vz) = (q[0] - p[0], q[1] - p[1], b[0] - a[0], b[1] - a[1]);
    let den = ux * vz - uz * vx;
    if den.abs() < 1e-12 {
        return None;
    }
    Some(Cross {
        t: ((a[0] - p[0]) * vz - (a[1] - p[1]) * vx) / den,
        u: ((a[0] - p[0]) * uz - (a[1] - p[1]) * ux) / den,
    })
}

/// How square segments `p`→`q` and `a`→`b` are to each other (radians from along, 0..π/2).
pub fn segment_angle(p: Pt, q: Pt, a: Pt, b: Pt) -> f64 {
    let (ux, uz, vx, vz) = (q[0] - p[0], q[1] - p[1], b[0] - a[0], b[1] - a[1]);
    pmath::acos(f64::min(
        1.0,
        (ux * vx + uz * vz).abs() / (nz(pmath::hypot(ux, uz)) * nz(pmath::hypot(vx, vz))),
    ))
}

// not ported: roads.test.ts "grass down its middle ..." (the one case using `nearest`) needs the road meshes (render/shared/roads).
#[cfg(test)]
mod tests {
    use super::*;

    fn line(a: Pt, b: Pt, n: usize) -> Vec<Pt> {
        (0..=n)
            .map(|i| {
                [
                    a[0] + ((b[0] - a[0]) * i as f64) / n as f64,
                    a[1] + ((b[1] - a[1]) * i as f64) / n as f64,
                ]
            })
            .collect()
    }
    /// A steady bend of radius `r`, `len` m long, a point a metre.
    fn arc(r: f64, len: usize) -> Vec<Pt> {
        (0..=len)
            .map(|i| [r * libm::sin(i as f64 / r), r - r * libm::cos(i as f64 / r)])
            .collect()
    }
    fn close(a: f64, x: f64, d: i32) -> bool {
        (a - x).abs() < 0.5 * 10f64.powi(-d)
    }

    #[test]
    fn a_straight_road_turns_nowhere() {
        assert!(close(
            sharpest_turn(&line([0.0, 0.0], [100.0, 30.0], 100), 20.0).angle,
            0.0,
            2
        ));
    }

    #[test]
    fn a_corner_turns_by_its_whole_angle_where_it_is() {
        let mut pts = line([0.0, 0.0], [60.0, 0.0], 60);
        pts.extend(line([60.0, 0.0], [60.0, -60.0], 60).into_iter().skip(1));
        let Turn { angle, s } = sharpest_turn(&pts, 20.0);
        assert!(close(angle, std::f64::consts::FRAC_PI_2, 2));
        assert!(close(s, 60.0, 2));
    }

    #[test]
    fn a_hairpin_turns_by_half_a_turn() {
        let mut pts = line([0.0, 0.0], [60.0, 0.0], 60);
        pts.extend(line([60.0, 0.0], [60.0, 4.0], 4).into_iter().skip(1));
        pts.extend(line([60.0, 4.0], [0.0, 4.0], 60).into_iter().skip(1));
        assert!(sharpest_turn(&pts, 20.0).angle > (150.0 * std::f64::consts::PI) / 180.0);
    }

    #[test]
    fn a_steady_bend_turns_20_over_r() {
        for r in [16.0, 25.0, 40.0] {
            assert!(close(sharpest_turn(&arc(r, 80), 20.0).angle, 20.0 / r, 2));
        }
    }

    #[test]
    fn a_road_shorter_than_two_spans_has_nothing_to_measure() {
        assert_eq!(
            sharpest_turn(&line([0.0, 0.0], [30.0, 0.0], 30), 20.0),
            Turn { angle: 0.0, s: 0.0 }
        );
    }
}
