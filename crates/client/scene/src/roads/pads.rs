//! The lots of a land the town follows as the ground draws them (engine-neutral): a port of
//! web/src/render/shared/pads.ts (S-05).
//!
//! Each lot is a level pad (`built_surface`), and a 2 m terrain can't hold the step at its edge, so inside a lot the terrain
//! isn't drawn (`pad_mask`) and the pad is a slab of its own at its level, coloured as the terrain round it; where the land
//! beside a lot stands higher or lower than its pad by `STEP_LEAST` or more, a retaining edge stands from the lower to the
//! higher, `EDGE_FOOT` into the ground (`pad_geometry`).

use crate::geometry::{Geo, V3};
use client_base::pmath;
use client_worldgen::built_surface::BuiltSurface;
use std::collections::HashMap;

/// The least step (m) between a pad and the land beside it that gets a retaining edge.
pub const STEP_LEAST: f64 = 0.04;
/// How far a retaining edge reaches below the lower of the two (m): no gap under it where the land dips.
pub const EDGE_FOOT: f64 = 0.3;
/// A slab's edges hang this far down (m), and reach a third as far out under the land beside, in the slab's own colours,
/// where the land meets the pad at its edge (no retaining edge).
pub const SLAB_LIP: f64 = 0.15;
/// A slab's points are this far apart (m) on the land's grain (its colours follow the terrain's).
const SLAB_STEP: f64 = 2.0;
/// A retaining edge's pieces are this long at most (m).
const EDGE_STEP: f64 = 1.0;
/// The retaining edges' tint over the foundations' stone (sRGB).
const EDGE_TINT: &str = "#E2DCD2";

/// A lot as the pads take it: its rectangle and its pad (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pad {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub y: f64,
}

/// The pads of the first `count` of `surface`'s plots (the world's lots).
pub fn pads_of(surface: &BuiltSurface, count: usize) -> Vec<Pad> {
    let mut out = Vec::new();
    for i in 0..count.min(surface.plots.len()) {
        let p = &surface.plots[i];
        if p.w > 0.0 && p.d > 0.0 {
            out.push(Pad {
                x: p.x,
                z: p.z,
                w: p.w,
                d: p.d,
                y: surface.pad_y(i),
            });
        }
    }
    out
}

/// The pad mask: a byte a metre over a `w` x `d` m world from its corner, 255 where the metre's middle is inside a lot.
pub fn pad_mask(pads: &[Pad], w: f64, d: f64) -> Vec<u8> {
    let (cols, rows) = (
        f64::max(1.0, w.ceil()) as i64,
        f64::max(1.0, d.ceil()) as i64,
    );
    let mut out = vec![0u8; (cols * rows) as usize];
    for p in pads {
        let (i0, i1) = (
            f64::max(0.0, (p.x - 0.5).ceil()) as i64,
            f64::min((cols - 1) as f64, (p.x + p.w - 0.5).floor()) as i64,
        );
        let (j0, j1) = (
            f64::max(0.0, (p.z - 0.5).ceil()) as i64,
            f64::min((rows - 1) as f64, (p.z + p.d - 0.5).floor()) as i64,
        );
        for j in j0..=j1 {
            for i in i0..=i1 {
                out[(j * cols + i) as usize] = 255;
            }
        }
    }
    out
}

/// The slabs and retaining edges of one group of lots (a ground tile's).
pub struct PadGeometry {
    pub slabs: Geo,
    pub edges: Geo,
}

/// Groups by an id, in the order first made.
pub struct Groups {
    pub list: Vec<(f64, PadGeometry)>,
    at: HashMap<i64, usize>,
}

impl Groups {
    pub fn get(&self, id: f64) -> Option<&PadGeometry> {
        self.at.get(&(id as i64)).map(|&i| &self.list[i].1)
    }
}

/// The slabs and retaining edges of `pads`, grouped by `group_of` (where a slab's lot's middle is, where an edge piece's
/// middle is). `colour(x, z, y, out)`: the terrain's colour there (sRGB 0..1 into `out`) and how much of it is lawn (the
/// slab's vertex alpha, as the terrain's). `uv(x, z)`: the ground's texture coordinates there. The land beside a lot is
/// `land` at its edge, or the pad of a lot beside it (the higher of two draws the edge between them).
pub fn pad_geometry(
    land: &dyn Fn(f64, f64) -> f64,
    pads: &[Pad],
    group_of: &dyn Fn(f64, f64) -> f64,
    colour: &dyn Fn(f64, f64, f64, &mut [f64; 3]) -> f64,
    uv: &dyn Fn(f64, f64) -> [f64; 2],
) -> Groups {
    let mut out = Groups {
        list: Vec::new(),
        at: HashMap::new(),
    };
    let group = |x: f64, z: f64, out: &mut Groups| -> usize {
        let k = group_of(x, z);
        if let Some(i) = out.at.get(&(k as i64)) {
            return *i;
        }
        let (mut slabs, mut edges) = (Geo::new(), Geo::new());
        slabs.color("#FFFFFF", 1.0);
        edges.color(EDGE_TINT, 1.0);
        out.list.push((k, PadGeometry { slabs, edges }));
        out.at.insert(k as i64, out.list.len() - 1);
        out.list.len() - 1
    };
    let up: V3 = [0.0, 1.0, 0.0];
    // Which pad holds a point (the highest), and the land beside a lot.
    // (Pads by 16 m cell: a town's edges asked each pad otherwise.)
    const CELL: f64 = 16.0;
    let cell = |v: f64| (v / CELL).floor() as i64;
    let mut by_cell: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (n, q) in pads.iter().enumerate() {
        for i in cell(q.x - 1e-6)..=cell(q.x + q.w + 1e-6) {
            for j in cell(q.z - 1e-6)..=cell(q.z + q.d + 1e-6) {
                by_cell.entry((i, j)).or_default().push(n);
            }
        }
    }
    let pad_at = |x: f64, z: f64, not: usize| -> f64 {
        let mut best = f64::NEG_INFINITY;
        for &n in by_cell.get(&(cell(x), cell(z))).map_or(&[][..], |v| &v[..]) {
            let q = &pads[n];
            if n != not
                && x >= q.x - 1e-6
                && x <= q.x + q.w + 1e-6
                && z >= q.z - 1e-6
                && z <= q.z + q.d + 1e-6
            {
                best = best.max(q.y);
            }
        }
        best
    };
    for (pi, p) in pads.iter().enumerate() {
        // The slab: on the land's 2 m grid inside it, its own edges too.
        let xs = steps(p.x, p.x + p.w, SLAB_STEP);
        let zs = steps(p.z, p.z + p.d, SLAB_STEP);
        let g = group(p.x + p.w / 2.0, p.z + p.d / 2.0, &mut out);
        struct Vert {
            at: V3,
            tint: V3,
            lawn: f64,
            uv: [f64; 2],
        }
        let vert = |x: f64, z: f64| {
            let mut tmp = [0.0; 3];
            let lawn = colour(x, z, p.y, &mut tmp);
            Vert {
                at: [x, p.y, z],
                tint: tmp,
                lawn,
                uv: uv(x, z),
            }
        };
        let row: Vec<Vec<Vert>> = zs
            .iter()
            .map(|z| xs.iter().map(|x| vert(*x, *z)).collect())
            .collect();
        for j in 0..zs.len() - 1 {
            for i in 0..xs.len() - 1 {
                let q = [
                    &row[j][i],
                    &row[j][i + 1],
                    &row[j + 1][i + 1],
                    &row[j + 1][i],
                ];
                let pts: Vec<V3> = q.iter().map(|v| v.at).collect();
                let uvs: Vec<[f64; 2]> = q.iter().map(|v| v.uv).collect();
                let lawns: Vec<f64> = q.iter().map(|v| v.lawn).collect();
                let tints: Vec<V3> = q.iter().map(|v| v.tint).collect();
                out.list[g]
                    .1
                    .slabs
                    .poly(&pts, up, Some(&uvs), Some(&lawns), Some(&tints));
            }
        }
        // Its retaining edges, a piece a metre round it.
        let sides: [[f64; 6]; 4] = [
            // (from x, z, to x, z, outward x, z)
            [p.x, p.z, p.x + p.w, p.z, 0.0, -1.0],
            [p.x + p.w, p.z, p.x + p.w, p.z + p.d, 1.0, 0.0],
            [p.x + p.w, p.z + p.d, p.x, p.z + p.d, 0.0, 1.0],
            [p.x, p.z + p.d, p.x, p.z, -1.0, 0.0],
        ];
        for [ax, az, bx, bz, nx, nz] in sides {
            let len = pmath::hypot(bx - ax, bz - az);
            let n = f64::max(1.0, (len / EDGE_STEP - 1e-6).ceil());
            let beside = |x: f64, z: f64| -> f64 {
                let other = pad_at(x + nx * 0.01, z + nz * 0.01, pi);
                if other > f64::NEG_INFINITY {
                    return if other > p.y { f64::NAN } else { other };
                }
                land(x, z)
            };
            let at = |t: f64| [ax + ((bx - ax) * t) / n, az + ((bz - az) * t) / n];
            let mut k = 0.0;
            while k < n {
                let ([x0, z0], [x1, z1]) = (at(k), at(k + 1.0));
                k += 1.0;
                let (o0, o1) = (beside(x0, z0), beside(x1, z1));
                if o0.is_nan() || o1.is_nan() {
                    continue;
                }
                if (o0 - p.y).abs() < STEP_LEAST && (o1 - p.y).abs() < STEP_LEAST {
                    // Where no retaining edge stands (the land beside within `STEP_LEAST` of the pad), the slab's lip: down
                    // from its edge, both faces, and out under the land beside. (Not where an edge stands: in its plane, the two fought.)
                    let lip = |q: [V3; 4], n: V3, slabs: &mut Geo| {
                        let mut lawn = Vec::new();
                        let mut tint: Vec<V3> = Vec::new();
                        for v in &q {
                            let mut tmp = [0.0; 3];
                            lawn.push(colour(v[0], v[2], p.y, &mut tmp));
                            tint.push(tmp);
                        }
                        let l = pmath::hypot3(n[0], n[1], n[2]);
                        let uvs: Vec<[f64; 2]> = q.iter().map(|v| uv(v[0], v[2])).collect();
                        slabs.poly(
                            &q,
                            [n[0] / l, n[1] / l, n[2] / l],
                            Some(&uvs),
                            Some(&lawn),
                            Some(&tint),
                        );
                    };
                    let (t0, t1, d0, d1): (V3, V3, V3, V3) = (
                        [x0, p.y, z0],
                        [x1, p.y, z1],
                        [x0, p.y - SLAB_LIP, z0],
                        [x1, p.y - SLAB_LIP, z1],
                    );
                    // (Each face lit nearly as the top, tipped its own way a little: enough to face it so.)
                    let gi = group(p.x + p.w / 2.0, p.z + p.d / 2.0, &mut out);
                    for s in [1.0, -1.0] {
                        lip(
                            [t0, t1, d1, d0],
                            [nx * s * 0.2, 1.0, nz * s * 0.2],
                            &mut out.list[gi].1.slabs,
                        );
                    }
                    // (Steeply: a land a little lower than the pad stays over it.)
                    let o = SLAB_LIP / 3.0;
                    lip(
                        [
                            t0,
                            t1,
                            [x1 + nx * o, p.y - SLAB_LIP, z1 + nz * o],
                            [x0 + nx * o, p.y - SLAB_LIP, z0 + nz * o],
                        ],
                        up,
                        &mut out.list[gi].1.slabs,
                    );
                    continue;
                }
                let (top0, top1) = (o0.max(p.y), o1.max(p.y));
                let (low0, low1) = (o0.min(p.y) - EDGE_FOOT, o1.min(p.y) - EDGE_FOOT);
                // (Facing the lower side: out from a pad over the land, in from the land over a pad.)
                let face: V3 = if (o0 + o1) / 2.0 < p.y {
                    [nx, 0.0, nz]
                } else {
                    [-nx, 0.0, -nz]
                };
                let ge = group((x0 + x1) / 2.0, (z0 + z1) / 2.0, &mut out);
                out.list[ge].1.edges.poly(
                    &[
                        [x0, low0, z0],
                        [x1, low1, z1],
                        [x1, top1, z1],
                        [x0, top0, z0],
                    ],
                    face,
                    None,
                    None,
                    None,
                );
            }
        }
    }
    out
}

/// `a` to `b` by the land's grain: `a`, every multiple of `step` strictly between, `b`.
fn steps(a: f64, b: f64, step: f64) -> Vec<f64> {
    let mut out = vec![a];
    let mut v = (a / step + 1e-6).floor() * step + step;
    while v < b - 1e-6 {
        if v > a + 1e-6 {
            out.push(v);
        }
        v += step;
    }
    out.push(b);
    out
}
