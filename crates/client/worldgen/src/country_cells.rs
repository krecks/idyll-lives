//! The country router's cell grid: a port of web/src/game/countryRouter.ts:60-185 (W0-038).

use crate::roads_basics::Pt;
use crate::town_types::Rect;
use client_base::pmath;

/// The land's cells (m).
pub const CELL: f64 = 8.0;

/// The land as the generator reads it: per 8 m cell, its height (m), whether it is water, whether it is wooded.
#[derive(Clone, Debug, PartialEq)]
pub struct Cells {
    pub w: f64,
    pub d: f64,
    pub gw: usize,
    pub gd: usize,
    pub height: Vec<f32>,
    pub water: Vec<u8>,
    pub woods: Vec<u8>,
}

/// `Math.max(0, Math.min(hi, v))` as a whole number.
fn clamp_index(hi: usize, v: f64) -> usize {
    (hi as f64 - 1.0).min(v).max(0.0) as usize
}

impl Cells {
    pub fn new(w: f64, d: f64) -> Cells {
        let gw = (w / CELL).ceil() as usize;
        let gd = (d / CELL).ceil() as usize;
        Cells {
            w,
            d,
            gw,
            gd,
            height: vec![0.0; gw * gd],
            water: vec![0; gw * gd],
            woods: vec![0; gw * gd],
        }
    }

    pub fn cell(&self, x: f64, z: f64) -> usize {
        let cx = clamp_index(self.gw, (x / CELL).floor());
        let cz = clamp_index(self.gd, (z / CELL).floor());
        cz * self.gw + cx
    }

    pub fn centre(&self, i: usize) -> Pt {
        [
            ((i % self.gw) as f64 + 0.5) * CELL,
            ((i / self.gw) as f64 + 0.5) * CELL,
        ]
    }

    pub fn at(&self, x: f64, z: f64) -> f64 {
        self.height[self.cell(x, z)] as f64
    }

    /// The land's height at (x, z) (m), between its cells' middles.
    pub fn height_at(&self, x: f64, z: f64) -> f64 {
        let (gw, gd) = (self.gw, self.gd);
        let fx = (gw as f64 - 1.0).min(x / CELL - 0.5).max(0.0);
        let fz = (gd as f64 - 1.0).min(z / CELL - 0.5).max(0.0);
        let (x0, z0) = (fx.floor() as usize, fz.floor() as usize);
        let (x1, z1) = ((gw - 1).min(x0 + 1), (gd - 1).min(z0 + 1));
        let (u, v) = (fx - x0 as f64, fz - z0 as f64);
        let h = |cx: usize, cz: usize| self.height[cz * gw + cx] as f64;
        (h(x0, z0) * (1.0 - u) + h(x1, z0) * u) * (1.0 - v)
            + (h(x0, z1) * (1.0 - u) + h(x1, z1) * u) * v
    }

    /// Each cell whose middle is within `r` m of `p` (and that `keep` keeps, given) set in `out` (1, per cell).
    pub fn mark(&self, out: &mut [u8], p: Pt, r: f64, keep: Option<&dyn Fn(Pt) -> bool>) {
        let (gw, gd) = (self.gw as f64, self.gd as f64);
        let z0 = ((p[1] - r) / CELL).floor().max(0.0);
        let z1 = (gd - 1.0).min(((p[1] + r) / CELL).floor());
        let x0 = ((p[0] - r) / CELL).floor().max(0.0);
        let x1 = (gw - 1.0).min(((p[0] + r) / CELL).floor());
        let mut cz = z0;
        while cz <= z1 {
            let mut cx = x0;
            while cx <= x1 {
                let c: Pt = [(cx + 0.5) * CELL, (cz + 0.5) * CELL];
                if pmath::hypot(c[0] - p[0], c[1] - p[1]) <= r && keep.is_none_or(|k| k(c)) {
                    out[(cz * gw + cx) as usize] = 1;
                }
                cx += 1.0;
            }
            cz += 1.0;
        }
    }

    /// How steep the land is at a cell (rise per metre).
    pub fn slope(&self, i: usize) -> f64 {
        let (x, z) = ((i % self.gw) as i64, (i / self.gw) as i64);
        let (gw, gd) = (self.gw as i64, self.gd as i64);
        let h = |dx: i64, dz: i64| {
            self.height[((z + dz).clamp(0, gd - 1) * gw + (x + dx).clamp(0, gw - 1)) as usize]
                as f64
        };
        pmath::hypot(h(1, 0) - h(-1, 0), h(0, 1) - h(0, -1)) / (2.0 * CELL)
    }

    /// Whether any cell within `r` m of (x, z) is water.
    pub fn wet(&self, x: f64, z: f64, r: f64) -> bool {
        let mut cz = ((z - r) / CELL).floor();
        while cz <= ((z + r) / CELL).floor() {
            let mut cx = ((x - r) / CELL).floor();
            while cx <= ((x + r) / CELL).floor() {
                if cx >= 0.0
                    && cz >= 0.0
                    && cx < self.gw as f64
                    && cz < self.gd as f64
                    && self.water[(cz * self.gw as f64 + cx) as usize] != 0
                {
                    return true;
                }
                cx += 1.0;
            }
            cz += 1.0;
        }
        false
    }

    /// Whether any of the land within `by` m of a box is water (looked at every 4 m).
    pub fn wet_near(&self, r: &Rect, by: f64) -> bool {
        let mut z = r.z - by;
        while z <= r.z + r.d + by {
            let mut x = r.x - by;
            while x <= r.x + r.w + by {
                if self.water[self.cell(x, z)] != 0 {
                    return true;
                }
                x += CELL / 2.0;
            }
            z += CELL / 2.0;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No TS test covers `Cells`: against `goldens/country_cells.json` (from `bun` on game/countryRouter.ts).
    #[test]
    fn bun_goldens() {
        #[derive(serde::Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct G {
            gw: usize,
            gd: usize,
            height: Vec<f32>,
            water: Vec<u8>,
            cell: Vec<usize>,
            centre: Vec<Pt>,
            at: Vec<f64>,
            height_at: Vec<f64>,
            slope: Vec<f64>,
            mark: [Vec<u8>; 2],
            wet: Vec<bool>,
            wet_near: [bool; 3],
        }
        let g: G = serde_json::from_str(include_str!("../goldens/country_cells.json")).unwrap();
        let mut c = Cells::new(83.0, 61.0);
        assert_eq!((c.gw, c.gd), (g.gw, g.gd));
        c.height = g.height;
        c.water = g.water;
        let pts = [
            [0.0, 0.0],
            [-5.0, 70.0],
            [13.7, 22.1],
            [41.3, 30.9],
            [82.9, 60.9],
            [100.0, 12.0],
        ];
        assert_eq!(pts.map(|[x, z]| c.cell(x, z)).to_vec(), g.cell);
        assert_eq!(
            [0, 7, c.gw * c.gd - 1].map(|i| c.centre(i)).to_vec(),
            g.centre
        );
        assert_eq!(pts.map(|[x, z]| c.at(x, z)).to_vec(), g.at);
        assert_eq!(pts.map(|[x, z]| c.height_at(x, z)).to_vec(), g.height_at);
        assert_eq!(
            (0..c.gw * c.gd).map(|i| c.slope(i)).collect::<Vec<_>>(),
            g.slope
        );
        let mut m = vec![0u8; c.gw * c.gd];
        c.mark(&mut m, [30.2, 25.7], 17.0, None);
        assert_eq!(m, g.mark[0]);
        let mut m = vec![0u8; c.gw * c.gd];
        c.mark(&mut m, [3.0, 58.0], 20.0, Some(&|p: Pt| p[0] > 8.0));
        assert_eq!(m, g.mark[1]);
        assert_eq!(pts.map(|[x, z]| c.wet(x, z, 9.0)).to_vec(), g.wet);
        let rect = |x, z, w, d| Rect {
            x,
            z,
            w,
            d,
            look: None,
        };
        assert_eq!(
            [
                c.wet_near(&rect(10.0, 10.0, 12.0, 9.0), 0.0),
                c.wet_near(&rect(10.0, 10.0, 12.0, 9.0), 8.0),
                c.wet_near(&rect(50.0, 30.0, 6.0, 6.0), 3.0),
            ],
            g.wet_near
        );
    }
}
