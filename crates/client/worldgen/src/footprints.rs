//! Polygon helpers for lots.

use client_base::js;
use client_base::pmath;
use client_base::protocol_town::RoadKind;

use crate::roads_basics::{Pt, RoadPlan, centroid, dist, inside, lengths, point_at};
use crate::roads_index::RoadIndex;
use crate::town_types::Rect;

/// `x || 1`: a zero or a NaN is 1.
fn or_one(x: f64) -> f64 {
    if x == 0.0 || x.is_nan() { 1.0 } else { x }
}

/// A building's side runs within this (radians) of the way the road nearest it runs, or square to it.
pub const FACING: f64 = (15.0 * std::f64::consts::PI) / 180.0;

/// `a` moved `k` times `b` along.
pub fn add(a: Pt, b: Pt, k: f64) -> Pt {
    [a[0] + b[0] * k, a[1] + b[1] * k]
}
/// A coordinate rounded to the centimetre, as the town file has it.
pub fn r2(v: f64) -> f64 {
    js::round(v * 100.0) / 100.0
}

/// Twice the signed area of a polygon (x·z' − x'·z summed): negative when it goes counter-clockwise seen from above.
pub fn signed_area2(poly: &[Pt]) -> f64 {
    let mut n = 0.0;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        n += a[0] * b[1] - b[0] * a[1];
    }
    n
}

/// `poly` wound counter-clockwise seen from above (x right, z down the screen: its signed area negative), turned in place if it was not.
pub fn ccw(poly: &mut Vec<Pt>) -> &mut Vec<Pt> {
    if signed_area2(poly) > 0.0 {
        poly.reverse();
    }
    poly
}

/// A rectangle `w` along `t` and `d` along `n` (unit, square to each other) from the middle of its front edge `c`, counter-clockwise seen from above.
pub fn rect_from(c: Pt, t: Pt, n: Pt, w: f64, d: f64) -> Vec<Pt> {
    let a = add(c, t, -w / 2.0);
    let b = add(c, t, w / 2.0);
    let mut poly = vec![a, b, add(b, n, d), add(a, n, d)];
    ccw(&mut poly);
    poly
}

/// Whether two convex polygons overlap by more than `slack` m (separating axes): touching is no overlap.
pub fn overlaps(a: &[Pt], b: &[Pt], slack: f64) -> bool {
    for poly in [a, b] {
        for i in 0..poly.len() {
            let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
            let l = or_one(pmath::hypot(q[0] - p[0], q[1] - p[1]));
            let ax: Pt = [-(q[1] - p[1]) / l, (q[0] - p[0]) / l];
            let span = |ps: &[Pt]| {
                let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
                for v in ps {
                    let d = v[0] * ax[0] + v[1] * ax[1];
                    (lo, hi) = (lo.min(d), hi.max(d));
                }
                [lo, hi]
            };
            let ([a0, a1], [b0, b1]) = (span(a), span(b));
            if a1 - b0 <= slack || b1 - a0 <= slack {
                return false;
            }
        }
    }
    true
}

/// Distance from a point to a polygon's outline.
pub fn to_outline(poly: &[Pt], x: f64, z: f64) -> f64 {
    let mut best = f64::INFINITY;
    for i in 0..poly.len() {
        let ([ax, az], [bx, bz]) = (poly[i], poly[(i + 1) % poly.len()]);
        let (dx, dz) = (bx - ax, bz - az);
        let t = ((x - ax) * dx + (z - az) * dz) / or_one(dx * dx + dz * dz);
        let t = 0.0_f64.max(1.0_f64.min(t));
        best = best.min(pmath::hypot(x - ax - dx * t, z - az - dz * t));
    }
    best
}

fn min_of(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::INFINITY, f64::min)
}
fn max_of(v: impl Iterator<Item = f64>) -> f64 {
    v.fold(f64::NEG_INFINITY, f64::max)
}

/// The tiles a polygon covers or comes within `grow` m of (each tile's middle within `grow` + half its diagonal), as `f(x, z)` calls; true if one returns true.
pub fn tiles_of(poly: &[Pt], grow: f64, f: &mut dyn FnMut(f64, f64) -> bool) -> bool {
    let reach = grow + 0.71;
    let (xlo, xhi) = (
        min_of(poly.iter().map(|p| p[0])),
        max_of(poly.iter().map(|p| p[0])),
    );
    let (zlo, zhi) = (
        min_of(poly.iter().map(|p| p[1])),
        max_of(poly.iter().map(|p| p[1])),
    );
    if poly.len() == 4 {
        // (A rectangle: in its own frame, within `reach` of it each way, a little more at its corners.)
        let (a, b, d) = (poly[0], poly[1], poly[3]);
        let (ul, vl) = (dist(a, b), dist(a, d));
        if ul > 1e-6 && vl > 1e-6 {
            let u: Pt = [(b[0] - a[0]) / ul, (b[1] - a[1]) / ul];
            let v: Pt = [(d[0] - a[0]) / vl, (d[1] - a[1]) / vl];
            if (u[0] * v[0] + u[1] * v[1]).abs() < 1e-6 {
                let mut z = (zlo - reach).floor();
                while z <= (zhi + reach).ceil() {
                    let mut x = (xlo - reach).floor();
                    while x <= (xhi + reach).ceil() {
                        let (px, pz) = (x + 0.5 - a[0], z + 0.5 - a[1]);
                        let (pu, pv) = (px * u[0] + pz * u[1], px * v[0] + pz * v[1]);
                        if pu > -reach
                            && pu < ul + reach
                            && pv > -reach
                            && pv < vl + reach
                            && f(x, z)
                        {
                            return true;
                        }
                        x += 1.0;
                    }
                    z += 1.0;
                }
                return false;
            }
        }
    }
    let mut z = (zlo - reach).floor();
    while z <= (zhi + reach).ceil() {
        let mut x = (xlo - reach).floor();
        while x <= (xhi + reach).ceil() {
            let (cx, cz) = (x + 0.5, z + 0.5);
            if (inside(poly, cx, cz) || to_outline(poly, cx, cz) < reach) && f(x, z) {
                return true;
            }
            x += 1.0;
        }
        z += 1.0;
    }
    false
}

/// Whether a footprint faces the road nearest its middle (not a trail): one of its sides runs
/// within `FACING` of the road's way there, or square to it (`FACING` from that too).
pub fn faces_road(poly: &[Pt], roads: &[RoadPlan], index: &RoadIndex, slack: f64) -> bool {
    let c = centroid(poly);
    let near: Vec<_> = index
        .around(c[0], c[1], 90.0)
        .into_iter()
        .filter(|(r, _)| roads[*r].kind != Some(RoadKind::Trail))
        .collect();
    if near.is_empty() {
        return false;
    }
    let least = min_of(near.iter().map(|(_, hit)| hit.dist));
    // (`slack`: every road about as near, as well: the roads rounded in the file may have another nearest.)
    // (The WeakMap of arc lengths is left out: they are worked out here, each call.)
    let lens: Vec<Vec<f64>> = roads.iter().map(|r| lengths(&r.points)).collect();
    // Whether a side runs along road `r` at `s` (the way it runs over 4 m there: one segment's way at a bend's corner may be off it).
    let along = |r: usize, s: f64| {
        let l_end = lens[r][lens[r].len() - 1];
        let a = point_at(&roads[r].points, 0.0_f64.max(s - 2.0), &lens[r]).p;
        let b = point_at(&roads[r].points, l_end.min(s + 2.0), &lens[r]).p;
        let l = or_one(dist(a, b));
        let t: Pt = [(b[0] - a[0]) / l, (b[1] - a[1]) / l];
        (0..poly.len()).any(|k| {
            let (p, q) = (poly[k], poly[(k + 1) % poly.len()]);
            let e = or_one(pmath::hypot(q[0] - p[0], q[1] - p[1]));
            let cos = (((q[0] - p[0]) * t[0] + (q[1] - p[1]) * t[1]) / e).abs();
            cos >= pmath::cos(FACING) || cos <= pmath::sin(FACING)
        })
    };
    near.iter()
        .filter(|(_, hit)| hit.dist <= least + slack)
        .all(|(r, hit)| {
            let r = *r;
            if !along(r, hit.s) {
                return false;
            }
            // (Inside a bend, as near to the road at more than one place along it: along it at each.)
            if slack == 0.0 {
                return true;
            }
            roads[r]
                .points
                .iter()
                .enumerate()
                .all(|(i, p)| dist(*p, c) > least + slack || along(r, lens[r][i]))
        })
}
// (`faces_road` works the arc lengths out each call: nothing cached.)

/// Calls `f` with the index of every tile (of `W` × `D`) whose middle is inside `poly`.
pub fn fill_poly(poly: &[Pt], w: usize, d: usize, f: &mut dyn FnMut(usize)) {
    let zlo = min_of(poly.iter().map(|p| p[1]));
    let zhi = max_of(poly.iter().map(|p| p[1]));
    let (wf, df) = (w as f64, d as f64);
    // (A row at a time: where the outline crosses the row's middle, inside between each pair, as `inside` says.)
    let mut z = 0.0_f64.max(zlo.floor());
    while z < df.min(zhi.ceil()) {
        let zc = z + 0.5;
        let mut cuts: Vec<f64> = Vec::new();
        let mut j = poly.len().wrapping_sub(1);
        for i in 0..poly.len() {
            let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
            if (zi > zc) != (zj > zc) {
                cuts.push(((xj - xi) * (zc - zi)) / (zj - zi) + xi);
            }
            j = i;
        }
        cuts.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut k = 0;
        while k + 1 < cuts.len() {
            let mut x = 0.0_f64.max((cuts[k] - 0.5).ceil());
            while x < wf.min((cuts[k + 1] - 0.5).ceil()) {
                f((z * wf + x) as usize);
                x += 1.0;
            }
            k += 2;
        }
        z += 1.0;
    }
}

/// A rectangle's corners, counter-clockwise seen from above.
pub fn rect_poly(r: &Rect) -> Vec<Pt> {
    vec![
        [r.x, r.z],
        [r.x, r.z + r.d],
        [r.x + r.w, r.z + r.d],
        [r.x + r.w, r.z],
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::testing::check_golden;
    use serde_json::json;

    // Values below are worked by hand.
    fn rect(x: f64, z: f64, w: f64, d: f64) -> Rect {
        Rect {
            x,
            z,
            w,
            d,
            look: None,
        }
    }

    #[test]
    fn rect_poly_is_counter_clockwise() {
        let p = rect_poly(&rect(0.0, 0.0, 4.0, 2.0));
        assert_eq!(signed_area2(&p), -16.0);
        assert_eq!(r2(1.2), 1.2);
    }

    #[test]
    fn rect_from_winds_ccw() {
        let p = rect_from([0.0, 0.0], [1.0, 0.0], [0.0, 1.0], 4.0, 2.0);
        assert!(signed_area2(&p) < 0.0);
        assert_eq!(p.len(), 4);
    }

    #[test]
    fn overlap_and_touch() {
        let a = rect_poly(&rect(0.0, 0.0, 4.0, 4.0));
        assert!(overlaps(&a, &rect_poly(&rect(2.0, 2.0, 4.0, 4.0)), 0.05));
        assert!(!overlaps(&a, &rect_poly(&rect(4.0, 0.0, 4.0, 4.0)), 0.05));
        assert!(!overlaps(&a, &rect_poly(&rect(10.0, 0.0, 4.0, 4.0)), 0.05));
    }

    #[test]
    fn outline_distance() {
        let a = rect_poly(&rect(0.0, 0.0, 4.0, 4.0));
        assert_eq!(to_outline(&a, 6.0, 2.0), 2.0);
        assert_eq!(to_outline(&a, 2.0, 1.0), 1.0);
    }

    #[test]
    fn fill_poly_covers_tiles() {
        let a = rect_poly(&rect(1.0, 1.0, 2.0, 3.0));
        let mut got = Vec::new();
        fill_poly(&a, 10, 10, &mut |i| got.push(i));
        got.sort();
        assert_eq!(got, vec![11, 12, 21, 22, 31, 32]);
    }

    #[test]
    fn tiles_of_a_square() {
        let a = rect_poly(&rect(1.0, 1.0, 2.0, 2.0));
        let mut n = 0;
        let hit = tiles_of(&a, 0.0, &mut |_, _| {
            n += 1;
            false
        });
        assert!(!hit);
        assert!(n >= 4);
        assert!(tiles_of(&a, 0.0, &mut |x, z| x == 1.0 && z == 1.0));
    }

    /// Against `goldens/footprints.json`.
    #[test]
    fn goldens() {
        #[derive(serde::Deserialize)]
        struct G {
            t: Pt,
            n: Pt,
            penta: Vec<Pt>,
            lots: Vec<Vec<Pt>>,
        }
        let g: G = serde_json::from_str(include_str!("../goldens/footprints.json")).unwrap();
        let rect = rect_from([20.3, 14.1], g.t, g.n, 9.4, 6.2);
        let cw: Vec<Pt> = g.penta.iter().rev().copied().collect();
        let sq = rect_from([13.0, 5.0], [1.0, 0.0], [0.0, 1.0], 4.0, 4.0);
        let tiles = |p: &[Pt], grow: f64| {
            let mut o = Vec::new();
            tiles_of(p, grow, &mut |x, z| {
                o.extend([x, z]);
                false
            });
            o
        };
        let fill = |p: &[Pt], w: usize, d: usize| {
            let mut o = Vec::new();
            fill_poly(p, w, d, &mut |i| o.push(i));
            o
        };
        let roads: Vec<RoadPlan> = serde_json::from_value(json!([
            { "points": [[0, 30], [10, 30.5], [20, 32], [30, 35], [40, 40], [48, 47]], "width": 7, "ends": ["out", "out"] },
            { "points": [[0, 5], [50, 5]], "width": 2, "ends": ["out", "out"], "kind": "trail" },
        ]))
        .unwrap();
        let index = crate::roads_index::road_index(&roads);
        let slack = [0.0, 0.0, 3.0, 0.0];
        let faces: Vec<bool> = (0..4)
            .map(|k| faces_road(&g.lots[k], &roads, &index, slack[k]))
            .collect();
        check_golden(
            "crates/client/worldgen/goldens/footprints.json",
            vec![
                (
                    "/area",
                    json!([
                        signed_area2(&rect),
                        signed_area2(&g.penta),
                        signed_area2(&cw)
                    ]),
                ),
                ("/ccw", json!(*ccw(&mut cw.clone()))),
                (
                    "/overlaps",
                    json!([
                        overlaps(&rect, &g.penta, 0.05),
                        overlaps(&g.penta, &sq, 0.05),
                        overlaps(&g.penta, &sq, 3.0)
                    ]),
                ),
                (
                    "/toOutline",
                    json!([
                        to_outline(&rect, 21.0, 15.0),
                        to_outline(&g.penta, 30.0, -2.0),
                        to_outline(&g.penta, 7.0, 7.0)
                    ]),
                ),
                ("/tiles", json!([tiles(&rect, 0.0), tiles(&g.penta, 0.5)])),
                (
                    "/fill",
                    json!([fill(&rect, 40, 30), fill(&g.penta, 12, 12)]),
                ),
                ("/faces", json!(faces)),
                ("/rect", json!(rect)),
            ],
        );
    }
}
