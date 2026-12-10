//! A big world's distance from anything built and its relief over the built level.

use super::*;

/// A relief grid's checksum (for `LandscapeLayout::key`).
pub(super) fn relief_sum(cols: f64, rows: f64, h: &[f64]) -> String {
    let mut s: u32 = 0x811c9dc5;
    for &v in h {
        s = js::imul(s as i32 ^ js::to_int32(v), 0x01000193) as u32;
    }
    format!(
        "{}x{}:{}",
        js::number_to_string(cols),
        js::number_to_string(rows),
        js::to_radix(u64::from(s), 36)
    )
}

/// A big world's relief grid in metres over the built level, and how steeply the land may rise from what is built.
#[derive(Clone)]
pub(super) struct ReliefGrid {
    pub(super) cell: f64,
    pub(super) cols: f64,
    pub(super) rows: f64,
    pub(super) h: Vec<f32>,
    pub(super) slope: f64,
}

/// A big world's distance (m) from anything built, on a `BUILT_CELL` m grid.
#[derive(Clone, Debug, PartialEq)]
pub struct BuiltField {
    gw: usize,
    gd: usize,
    dist: Vec<f32>,
}

impl BuiltField {
    /// `LandscapeLayout::built_changed` of two fields: None when their sizes differ.
    fn changed_from(&self, a: &BuiltField, reach: f64) -> Option<[f64; 4]> {
        let b = self;
        if (a.gw, a.gd) != (b.gw, b.gd) {
            return None;
        }
        let mut bx = [
            f64::INFINITY,
            f64::INFINITY,
            f64::NEG_INFINITY,
            f64::NEG_INFINITY,
        ];
        let r = reach as f32;
        for (k, (&p, &q)) in a.dist.iter().zip(&b.dist).enumerate() {
            if p == q || p.min(q) >= r {
                continue;
            }
            let (cx, cz) = (k % b.gw, k / b.gw);
            let (x, z) = (cx as f64 * BUILT_CELL, cz as f64 * BUILT_CELL);
            let out = |c: usize, n: usize| {
                if c == 0 {
                    -reach
                } else if c + 1 == n {
                    reach
                } else {
                    0.0
                }
            };
            let (ox, oz) = (out(cx, b.gw), out(cz, b.gd));
            bx = [
                bx[0].min(x + ox.min(0.0)),
                bx[1].min(z + oz.min(0.0)),
                bx[2].max(x + BUILT_CELL + ox.max(0.0)),
                bx[3].max(z + BUILT_CELL + oz.max(0.0)),
            ];
        }
        // (A cell's worth round: the texels on its edges.)
        Some(if bx[0] <= bx[2] {
            [
                bx[0] - BUILT_CELL,
                bx[1] - BUILT_CELL,
                bx[2] + BUILT_CELL,
                bx[3] + BUILT_CELL,
            ]
        } else {
            bx
        })
    }
}

impl<'w> LandscapeLayout<'w> {
    /// A big world's distance from what is built (`distance_to_town`'s), to tell another town on the same land by
    /// (`built_changed`).
    pub fn built(&self) -> Option<&BuiltField> {
        self.built.as_ref()
    }

    /// The box (m) round the cells whose distance from what is built differs from `was`'s where either is under
    /// `reach` m (as far as `distance_to_town` matters), past the world's edge by `reach` where such a cell is on it
    /// (the edge cells' distances carry out). An empty box (`[∞, ∞, -∞, -∞]`) when none differ; None when they can't
    /// be told apart cell by cell (one has no field, or another size).
    pub fn built_changed(&self, was: Option<&BuiltField>, reach: f64) -> Option<[f64; 4]> {
        match (was, &self.built) {
            (None, None) => Some([
                f64::INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::NEG_INFINITY,
            ]),
            (Some(a), Some(b)) => b.changed_from(a, reach),
            _ => None,
        }
    }

    /// Distance from the town rectangle (0 inside); a big world: from what is built.
    pub fn distance_to_town(&self, x: f64, z: f64) -> f64 {
        let dx = (-x).max(0.0).max(x - self.w);
        let dz = (-z).max(0.0).max(z - self.d);
        let Some(b) = &self.built else {
            return libm::hypot(dx, dz);
        };
        let cx = 0f64.max(((b.gw - 1) as f64).min((self.w.min(x.max(0.0)) / BUILT_CELL).floor()))
            as usize;
        let cz = 0f64.max(((b.gd - 1) as f64).min((self.d.min(z.max(0.0)) / BUILT_CELL).floor()))
            as usize;
        libm::hypot(dx, dz) + f64::from(b.dist[cz * b.gw + cx])
    }

    pub(super) fn built_field(world: &WorldStructure, w: f64, d: f64) -> BuiltField {
        let gw = (w / BUILT_CELL).ceil() as usize;
        let gd = (d / BUILT_CELL).ceil() as usize;
        let mut dist = vec![1e9f32; gw * gd];
        let mut mark = |x0: f64, z0: f64, x1: f64, z1: f64| {
            let mut cz = 0f64.max((z0 / BUILT_CELL).floor());
            while cz <= ((gd - 1) as f64).min((z1 / BUILT_CELL).floor()) {
                let mut cx = 0f64.max((x0 / BUILT_CELL).floor());
                while cx <= ((gw - 1) as f64).min((x1 / BUILT_CELL).floor()) {
                    dist[cz as usize * gw + cx as usize] = 0.0;
                    cx += 1.0;
                }
                cz += 1.0;
            }
        };
        for p in &world.plots {
            mark(p.x, p.z, p.x + p.w, p.z + p.d);
        }
        for r in world
            .meta
            .as_ref()
            .and_then(|m| m.roads.as_ref())
            .into_iter()
            .flatten()
        {
            let half = r.width / 2.0 + 2.0;
            for i in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[i], r.points[i + 1]);
                let n = 1f64.max((libm::hypot(bx - ax, bz - az) / BUILT_CELL).ceil());
                let mut k = 0.0;
                while k <= n {
                    let (x, z) = (ax + ((bx - ax) * k) / n, az + ((bz - az) * k) / n);
                    mark(x - half, z - half, x + half, z + half);
                    k += 1.0;
                }
            }
        }
        let c = BUILT_CELL;
        let diag = c * std::f64::consts::SQRT_2;
        let relax = |dist: &mut [f32], i: usize, j: usize, cost: f64| {
            let v = f64::from(dist[j]) + cost;
            if v < f64::from(dist[i]) {
                dist[i] = v as f32;
            }
        };
        for z in 0..gd {
            for x in 0..gw {
                let i = z * gw + x;
                if x > 0 {
                    relax(&mut dist, i, i - 1, c);
                }
                if z > 0 {
                    relax(&mut dist, i, i - gw, c);
                    if x > 0 {
                        relax(&mut dist, i, i - gw - 1, diag);
                    }
                    if x < gw - 1 {
                        relax(&mut dist, i, i - gw + 1, diag);
                    }
                }
            }
        }
        for z in (0..gd).rev() {
            for x in (0..gw).rev() {
                let i = z * gw + x;
                if x < gw - 1 {
                    relax(&mut dist, i, i + 1, c);
                }
                if z < gd - 1 {
                    relax(&mut dist, i, i + gw, c);
                    if x < gw - 1 {
                        relax(&mut dist, i, i + gw + 1, diag);
                    }
                    if x > 0 {
                        relax(&mut dist, i, i + gw - 1, diag);
                    }
                }
            }
        }
        BuiltField { gw, gd, dist }
    }
}

#[cfg(test)]
mod built_tests {
    use super::{BUILT_CELL, BuiltField};

    #[test]
    fn a_built_field_says_the_box_where_its_distances_changed_within_reach_and_past_the_edge_there()
    {
        let field = |dist: Vec<f32>| BuiltField { gw: 4, gd: 3, dist };
        let was = field(vec![50.0; 12]);
        // Nothing changed; a change only past the reach: an empty box.
        assert!(
            field(vec![50.0; 12])
                .changed_from(&was, 40.0)
                .is_some_and(|b| b[0] > b[2])
        );
        // Inside: cell (1, 1), a cell round it.
        let mut d = vec![50.0; 12];
        d[4 + 1] = 10.0;
        assert_eq!(
            field(d).changed_from(&was, 60.0),
            Some([0.0, 0.0, 3.0 * BUILT_CELL, 3.0 * BUILT_CELL])
        );
        // On the edge (cell (3, 0)): out past it by the reach.
        let mut d = vec![50.0; 12];
        d[3] = 10.0;
        let b = field(d).changed_from(&was, 60.0).expect("a box");
        assert_eq!(
            b,
            [
                2.0 * BUILT_CELL,
                -60.0 - BUILT_CELL,
                4.0 * BUILT_CELL + 60.0 + BUILT_CELL,
                2.0 * BUILT_CELL
            ]
        );
        // Another size: can't be told.
        assert_eq!(
            BuiltField {
                gw: 3,
                gd: 4,
                dist: vec![0.0; 12]
            }
            .changed_from(&was, 60.0),
            None
        );
    }
}
