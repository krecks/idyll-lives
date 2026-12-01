//! Outlines, simplifying, rasterising, run lengths: a port of web/src/game/landMasks.ts (W0-031).

use crate::roads_basics::{Pt, dist, inside, round2};
use client_base::pmath;
use client_base::protocol_town::Rle;
use std::collections::HashMap;

/// The world generator's land cells (m): `outlines`' cells unless told otherwise.
pub const MACRO_CELL: f64 = 8.0;

/// A polyline with the points that hardly change its course taken out (Douglas-Peucker, `tol` m).
pub fn simplify(pts: &[Pt], tol: f64) -> Vec<Pt> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack: Vec<(usize, usize)> = vec![(0, pts.len() - 1)];
    while let Some((a, b)) = stack.pop() {
        let ([ax, az], [bx, bz]) = (pts[a], pts[b]);
        let h = pmath::hypot(bx - ax, bz - az);
        let l = if h == 0.0 || h.is_nan() { 1.0 } else { h };
        let (mut far, mut at) = (0.0_f64, -1_i64);
        for (i, p) in pts.iter().enumerate().take(b).skip(a + 1) {
            let d = ((p[0] - ax) * (bz - az) - (p[1] - az) * (bx - ax)).abs() / l;
            if d > far {
                far = d;
                at = i as i64;
            }
        }
        if far > tol && at > 0 {
            keep[at as usize] = true;
            stack.push((a, at as usize));
            stack.push((at as usize, b));
        }
    }
    pts.iter()
        .zip(keep)
        .filter(|(_, k)| *k)
        .map(|(p, _)| *p)
        .collect()
}

/// A closed polygon simplified as `simplify` does a polyline: in two halves, from its first point and the point furthest from it.
pub fn simplify_ring(ring: &[Pt], tol: f64) -> Vec<Pt> {
    if ring.len() < 4 {
        return ring.to_vec();
    }
    let mut far = 0;
    for i in 1..ring.len() {
        if dist(ring[i], ring[0]) > dist(ring[far], ring[0]) {
            far = i;
        }
    }
    let mut a = simplify(&ring[..far + 1], tol);
    let mut tail: Vec<Pt> = ring[far..].to_vec();
    tail.push(ring[0]);
    let b = simplify(&tail, tol);
    if b.len() >= 2 {
        a.extend_from_slice(&b[1..b.len() - 1]);
    }
    a
}

/// A closed polygon with its corners cut (Chaikin), once.
pub fn chaikin(poly: &[Pt]) -> Vec<Pt> {
    let mut out = Vec::with_capacity(poly.len() * 2);
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        out.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
        out.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
    }
    out
}

fn area2(poly: &[Pt]) -> f64 {
    let mut n = 0.0;
    for (i, p) in poly.iter().enumerate() {
        let q = poly[(i + 1) % poly.len()];
        n += p[0] * q[1] - q[0] * p[1];
    }
    n
}

/// A closed polygon with every edge longer than twice `most` m given a point `most` m in from each end: cut by
/// `chaikin` (a quarter of each edge), a corner then rounds over a quarter of that at most, however long its edges run.
fn corners_held(poly: &[Pt], most: f64) -> Vec<Pt> {
    let mut out = Vec::new();
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        out.push(a);
        let l = dist(a, b);
        if l <= 2.0 * most {
            continue;
        }
        let t = most / l;
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
        out.push([b[0] - (b[0] - a[0]) * t, b[1] - (b[1] - a[1]) * t]);
    }
    out
}

/// The outlines of a cell mask as polygons (m), smoothed: each piece of land one ring, its holes
/// joined to it by a seam (so filled even-odd, as `inside` does, the holes stay open). The mask is
/// `gw` x `gd` cells of `cell` m, row-major; pieces under `min_cells` cells are left out. Each straight
/// run of the mask's edge is one edge, its corners rounded over a quarter of the edges either side of
/// them; with `round`, over `round` m of them at most, so a corner between long straight runs stays
/// within about 0.8 x `round` m of the mask's (with none, a straight cross of rivers 400 m long is rounded
/// some 70 m into its dry corners). The TS defaults are `min_cells` 6, `cell` `MACRO_CELL`, `round` infinity.
pub fn outlines(
    mask: &[u8],
    gw: usize,
    gd: usize,
    min_cells: f64,
    cell: f64,
    round: f64,
) -> Vec<Vec<Pt>> {
    let on = |x: i64, z: i64| {
        x >= 0
            && z >= 0
            && (x as usize) < gw
            && (z as usize) < gd
            && mask[z as usize * gw + x as usize] == 1
    };
    // Edges round each set cell where its neighbour isn't, clockwise (z down the page): corner keys.
    let w1 = gw + 1;
    let key = |x: i64, z: i64| z as usize * w1 + x as usize;
    // `order` is the Map's insertion order of keys.
    let mut next: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut order: Vec<usize> = Vec::new();
    let mut edge = |ax: i64, az: i64, bx: i64, bz: i64| {
        let k = key(ax, az);
        match next.get_mut(&k) {
            Some(list) => list.push(key(bx, bz)),
            None => {
                next.insert(k, vec![key(bx, bz)]);
                order.push(k);
            }
        }
    };
    let mut cells = 0;
    for z in 0..gd as i64 {
        for x in 0..gw as i64 {
            if !on(x, z) {
                continue;
            }
            cells += 1;
            if !on(x, z - 1) {
                edge(x, z, x + 1, z);
            }
            if !on(x + 1, z) {
                edge(x + 1, z, x + 1, z + 1);
            }
            if !on(x, z + 1) {
                edge(x + 1, z + 1, x, z + 1);
            }
            if !on(x - 1, z) {
                edge(x, z + 1, x, z);
            }
        }
    }
    if cells == 0 {
        return vec![];
    }
    let mut loops: Vec<Vec<Pt>> = Vec::new();
    for &start in &order {
        while next.get(&start).is_some_and(|l| !l.is_empty()) {
            let mut lp: Vec<Pt> = Vec::new();
            let mut k = start;
            loop {
                lp.push([(k % w1) as f64 * cell, (k / w1) as f64 * cell]);
                let list = next.get_mut(&k).unwrap();
                let n = list.pop().unwrap();
                if list.is_empty() {
                    next.remove(&k);
                }
                k = n;
                if !(k != start && next.contains_key(&k)) {
                    break;
                }
            }
            // Straight runs as one edge.
            let n = lp.len();
            let corners: Vec<Pt> = (0..n)
                .filter(|&i| {
                    let (a, p, b) = (lp[(i + n - 1) % n], lp[i], lp[(i + 1) % n]);
                    (b[0] - p[0]) * (p[1] - a[1]) != (b[1] - p[1]) * (p[0] - a[0])
                })
                .map(|i| lp[i])
                .collect();
            if corners.len() >= 3 && area2(&corners).abs() / 2.0 >= min_cells * cell * cell {
                let held = if round < f64::INFINITY {
                    corners_held(&corners, round * 4.0)
                } else {
                    corners
                };
                loops.push(chaikin(&chaikin(&held)));
            }
        }
    }
    let mut outer: Vec<Vec<Pt>> = loops.iter().filter(|l| area2(l) > 0.0).cloned().collect();
    outer.sort_by(|a, b| {
        area2(a)
            .partial_cmp(&area2(b))
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let holes: Vec<&Vec<Pt>> = loops.iter().filter(|l| area2(l) < 0.0).collect();
    let mut rings: Vec<Vec<Pt>> = outer.clone();
    for hole in holes {
        let Some(o) = rings
            .iter()
            .enumerate()
            .position(|(i, ring)| inside(&outer[i], hole[0][0], hole[0][1]) && !ring.is_empty())
        else {
            continue;
        };
        let ring = &rings[o];
        let (mut bi, mut bj, mut bd) = (0, 0, f64::INFINITY);
        for i in (0..ring.len()).step_by(2) {
            for j in (0..hole.len()).step_by(2) {
                let d = dist(ring[i], hole[j]);
                if d < bd {
                    (bi, bj, bd) = (i, j, d);
                }
            }
        }
        let mut joined: Vec<Pt> = ring[..bi + 1].to_vec();
        joined.extend_from_slice(&hole[bj..]);
        joined.extend_from_slice(&hole[..bj + 1]);
        joined.extend_from_slice(&ring[bi..]);
        rings[o] = joined;
    }
    rings
        .iter()
        .map(|r| {
            simplify_ring(r, 0.6)
                .into_iter()
                .map(|[x, z]| [round2(x), round2(z)])
                .collect()
        })
        .collect()
}

/// Tiles (1 m) of a `W` x `D` world inside any of `polys` (even-odd, at the tiles' middles).
#[allow(non_snake_case)]
pub fn rasterize(polys: &[Vec<Pt>], W: usize, D: usize) -> Vec<u8> {
    let mut mask = vec![0u8; W * D];
    for poly in polys {
        for z in 0..D {
            let zc = z as f64 + 0.5;
            let mut xs: Vec<f64> = Vec::new();
            let mut j = poly.len().wrapping_sub(1);
            for i in 0..poly.len() {
                let ([xi, zi], [xj, zj]) = (poly[i], poly[j]);
                if (zi > zc) != (zj > zc) {
                    xs.push(((xj - xi) * (zc - zi)) / (zj - zi) + xi);
                }
                j = i;
            }
            xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
            let mut k = 0;
            while k + 1 < xs.len() {
                let hi = (W as f64).min((xs[k + 1] - 0.5).ceil());
                let mut x = 0.0_f64.max((xs[k] - 0.5).ceil());
                while x < hi {
                    mask[z * W + x as usize] ^= 1;
                    x += 1.0;
                }
                k += 2;
            }
        }
    }
    mask
}

/// A 0/1 mask, run-length (`Rle`): [run, value, run, value, ...] from tile 0.
pub fn rle(mask: &[u8]) -> Rle {
    let mut out: Rle = Vec::new();
    let (mut run, mut value) = (0.0_f64, mask.first().copied().unwrap_or(0));
    for &v in mask {
        if v == value {
            run += 1.0;
        } else {
            out.push(run);
            out.push(value as f64);
            run = 1.0;
            value = v;
        }
    }
    if run != 0.0 {
        out.push(run);
        out.push(value as f64);
    }
    out
}

/// A run-length mask (`Rle`) back to one value per tile.
pub fn unrle(runs: &[f64], size: usize) -> Vec<u8> {
    let mut mask = vec![0u8; size];
    let mut at = 0.0_f64;
    let mut i = 0;
    while i + 1 < runs.len() {
        let v = runs[i + 1];
        if v != 0.0 && !v.is_nan() {
            let s = at.clamp(0.0, size as f64) as usize;
            let e = (at + runs[i]).min(size as f64).max(0.0) as usize;
            if s < e {
                mask[s..e].fill(1);
            }
        }
        at += runs[i];
        i += 2;
    }
    mask
}

// not ported: no TS test file of its own.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simplify_drops_collinear_points() {
        let pts = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [2.0, 2.0]];
        assert_eq!(
            simplify(&pts, 0.1),
            vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0]]
        );
        assert_eq!(simplify(&pts[..2], 0.1), pts[..2].to_vec());
    }

    #[test]
    fn simplify_ring_keeps_a_square() {
        let ring = [[0.0, 0.0], [1.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]];
        assert_eq!(
            simplify_ring(&ring, 0.1),
            vec![[0.0, 0.0], [2.0, 0.0], [2.0, 2.0], [0.0, 2.0]]
        );
    }

    #[test]
    fn chaikin_cuts_corners() {
        let out = chaikin(&[[0.0, 0.0], [4.0, 0.0], [0.0, 4.0]]);
        assert_eq!(out.len(), 6);
        assert_eq!(out[0], [1.0, 0.0]);
        assert_eq!(out[1], [3.0, 0.0]);
    }

    #[test]
    fn rle_round_trips() {
        let mask = [0u8, 0, 1, 1, 1, 0];
        let runs = rle(&mask);
        assert_eq!(runs, vec![2.0, 0.0, 3.0, 1.0, 1.0, 0.0]);
        assert_eq!(unrle(&runs, 6), mask.to_vec());
        assert_eq!(rle(&[]), Vec::<f64>::new());
    }

    #[test]
    fn rasterize_fills_a_square() {
        let sq = vec![[1.0, 1.0], [3.0, 1.0], [3.0, 3.0], [1.0, 3.0]];
        let m = rasterize(&[sq], 4, 4);
        assert_eq!(m, vec![0, 0, 0, 0, 0, 1, 1, 0, 0, 1, 1, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn outlines_of_a_block_is_one_ring_inside_it() {
        let mut mask = vec![0u8; 25];
        for z in 1..4 {
            for x in 1..4 {
                mask[z * 5 + x] = 1;
            }
        }
        let rings = outlines(&mask, 5, 5, 6.0, MACRO_CELL, f64::INFINITY);
        assert_eq!(rings.len(), 1);
        for p in &rings[0] {
            assert!(p[0] >= 8.0 && p[0] <= 32.0 && p[1] >= 8.0 && p[1] <= 32.0);
        }
        assert!(outlines(&mask, 5, 5, 100.0, MACRO_CELL, f64::INFINITY).is_empty());
    }

    /// Each function on two inputs, against `goldens/land_masks.json` (from `bun` on game/landMasks.ts).
    #[test]
    fn bun_goldens() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct G {
            wiggle: Vec<Pt>,
            ring: Vec<Pt>,
            mask: Vec<u8>,
            simplify: [Vec<Pt>; 2],
            simplify_ring: [Vec<Pt>; 2],
            chaikin: [Vec<Pt>; 2],
            outlines: [Vec<Vec<Pt>>; 2],
            rasterize: [Vec<u8>; 2],
            rle: [Vec<f64>; 2],
        }
        let g: G = serde_json::from_str(include_str!("../goldens/land_masks.json")).unwrap();
        assert_eq!(simplify(&g.wiggle, 0.5), g.simplify[0]);
        assert_eq!(simplify(&g.wiggle, 1.5), g.simplify[1]);
        assert_eq!(simplify_ring(&g.ring, 0.3), g.simplify_ring[0]);
        assert_eq!(simplify_ring(&g.ring, 1.0), g.simplify_ring[1]);
        assert_eq!(chaikin(&g.wiggle[..6]), g.chaikin[0]);
        assert_eq!(chaikin(&g.ring[..5]), g.chaikin[1]);
        assert_eq!(
            outlines(&g.mask, 14, 12, 6.0, MACRO_CELL, f64::INFINITY),
            g.outlines[0]
        );
        assert_eq!(outlines(&g.mask, 14, 12, 3.0, 8.0, 5.0), g.outlines[1]);
        let moved: Vec<Pt> = g.ring.iter().map(|[x, z]| [x + 12.0, z + 12.0]).collect();
        assert_eq!(rasterize(&[moved], 24, 24), g.rasterize[0]);
        let polys = vec![
            vec![[1.5, 0.5], [9.2, 2.0], [4.0, 7.7]],
            vec![[5.0, 5.0], [7.0, 5.0], [7.0, 7.0], [5.0, 7.0]],
        ];
        assert_eq!(rasterize(&polys, 10, 8), g.rasterize[1]);
        assert_eq!(rle(&g.mask), g.rle[0]);
        assert_eq!(unrle(&g.rle[0], g.mask.len()), g.mask);
        assert_eq!(rle(&[1, 1, 0, 2, 2, 2]), g.rle[1]);
    }
}
