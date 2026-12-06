//! Dry-land pieces and bridge sites: a port of web/src/game/landPieces.ts (W0-039).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use client_base::js;
use client_base::pmath;

use crate::roads_basics::Pt;
use crate::town_types::Rect;

/// The generator's cells (m), as `countryRouter.ts` `CELL`.
const CELL: f64 = 8.0;

/// Where a box's corner may go: [x0, z0, x1, z1] (m).
pub type Bounds = [f64; 4];

/// A land's pieces of dry land (8 m cells joined side to side; see `dry_pieces`).
pub struct DryPieces {
    gw: usize,
    gd: usize,
    /// Per 8 m cell, the piece it is on; -1 where it is water.
    pub piece: Vec<i32>,
    /// Each piece's size (cells), by id: the ids go in the order the cells are read from the corner.
    pub sizes: Vec<usize>,
    /// The pieces' ids, the largest first (the first read first among those the same size).
    pub by_size: Vec<i32>,
    /// Per piece, its cells off it summed from the corner.
    sats: RefCell<HashMap<i32, Vec<i32>>>,
}

struct Found {
    at: Pt,
    d: f64,
}

/// `Pick<Cells, 'gw' | 'gd' | 'water'>` as its three parts.
///
/// The pieces of dry land on the land's 8 m cells (the generator's: `macro.ts` `fillFrom`), found by
/// flooding from each dry cell not yet on one, read from the corner. Whether a box stands on one
/// is told from a sum of the cells off it (made for a piece when first asked about).
pub fn dry_pieces(gw: usize, gd: usize, water: &[u8]) -> DryPieces {
    let mut piece = vec![-1i32; gw * gd];
    let mut sizes: Vec<usize> = Vec::new();
    for start in 0..gw * gd {
        if water[start] != 0 || piece[start] >= 0 {
            continue;
        }
        let id = sizes.len() as i32;
        let mut stack = vec![start];
        piece[start] = id;
        let mut n = 0;
        while let Some(i) = stack.pop() {
            n += 1;
            let (x, z) = ((i % gw) as i64, (i / gw) as i64);
            for (nx, nz) in [(x - 1, z), (x + 1, z), (x, z - 1), (x, z + 1)] {
                if nx < 0 || nz < 0 || nx >= gw as i64 || nz >= gd as i64 {
                    continue;
                }
                let j = nz as usize * gw + nx as usize;
                if water[j] != 0 || piece[j] >= 0 {
                    continue;
                }
                piece[j] = id;
                stack.push(j);
            }
        }
        sizes.push(n);
    }
    let mut by_size: Vec<i32> = (0..sizes.len() as i32).collect();
    by_size.sort_by(|&a, &b| sizes[b as usize].cmp(&sizes[a as usize]).then(a.cmp(&b)));
    DryPieces {
        gw,
        gd,
        piece,
        sizes,
        by_size,
        sats: RefCell::new(HashMap::new()),
    }
}

impl DryPieces {
    fn sat_of(&self, id: i32) {
        if self.sats.borrow().contains_key(&id) {
            return;
        }
        let (gw, gd) = (self.gw, self.gd);
        let mut sat = vec![0i32; (gw + 1) * (gd + 1)];
        for z in 0..gd {
            let mut row = 0;
            for x in 0..gw {
                row += if self.piece[z * gw + x] == id { 0 } else { 1 };
                sat[(z + 1) * (gw + 1) + x + 1] = sat[z * (gw + 1) + x + 1] + row;
            }
        }
        self.sats.borrow_mut().insert(id, sat);
    }

    /// The piece under point `p` (m); -1 on the water or off the land.
    pub fn of(&self, p: Pt) -> i32 {
        let (cx, cz) = ((p[0] / CELL).floor(), (p[1] / CELL).floor());
        if cx < 0.0 || cz < 0.0 || cx >= self.gw as f64 || cz >= self.gd as f64 {
            -1
        } else {
            self.piece[cz as usize * self.gw + cx as usize]
        }
    }

    /// Whether box `r` and the land `by` m round it stand all on piece `id`.
    pub fn holds(&self, id: i32, r: &Rect, by: f64) -> bool {
        let (x0, z0) = (((r.x - by) / CELL).floor(), ((r.z - by) / CELL).floor());
        let (x1, z1) = (
            ((r.x + r.w + by) / CELL).floor() + 1.0,
            ((r.z + r.d + by) / CELL).floor() + 1.0,
        );
        if id < 0
            || id as usize >= self.sizes.len()
            || x0 < 0.0
            || z0 < 0.0
            || x1 > self.gw as f64
            || z1 > self.gd as f64
        {
            return false;
        }
        self.sat_of(id);
        let sats = self.sats.borrow();
        let sat = &sats[&id];
        let s = self.gw + 1;
        let (x0, z0, x1, z1) = (x0 as usize, z0 as usize, x1 as usize, z1 as usize);
        sat[z1 * s + x1] - sat[z0 * s + x1] - sat[z1 * s + x0] + sat[z0 * s + x0] == 0
    }

    /// The nearest place on piece `id` within `far` m of the box's corner; null if none is nearer.
    fn search(&self, id: i32, r: &Rect, bounds: &Bounds, by: f64, far: f64) -> Option<Found> {
        let [bx0, bz0, bx1, bz1] = *bounds;
        let mut far = far;
        if r.x >= bx0 && r.z >= bz0 && r.x <= bx1 && r.z <= bz1 && self.holds(id, r, by) {
            return Some(Found {
                at: [js::round(r.x), js::round(r.z)],
                d: 0.0,
            });
        }
        let mut best: Option<Found> = None;
        let mut z = bz0;
        while z <= bz1 {
            let mut x = bx0;
            while x <= bx1 {
                let d = pmath::hypot(x - r.x, z - r.z);
                if d < far
                    && self.holds(
                        id,
                        &Rect {
                            x,
                            z,
                            w: r.w,
                            d: r.d,
                            look: None,
                        },
                        by,
                    )
                {
                    best = Some(Found {
                        at: [js::round(x), js::round(z)],
                        d,
                    });
                    far = d;
                }
                x += CELL;
            }
            z += CELL;
        }
        best
    }

    /// The place nearest box `r`'s (its corner, in `CELL` steps from `bounds`' corner) where it stands with `by` m round it (`CELL` if not given) on piece `id` (where it is, if it does there); null if nowhere.
    pub fn nearest(&self, id: i32, r: &Rect, bounds: &Bounds, by: Option<f64>) -> Option<Pt> {
        self.search(id, r, bounds, by.unwrap_or(CELL), f64::INFINITY)
            .map(|f| f.at)
    }

    /// As `nearest`, on whichever of `ids` (all, largest first, if not given) has the nearest such place: that place and the piece; null if none has one.
    pub fn nearest_any(
        &self,
        r: &Rect,
        bounds: &Bounds,
        by: Option<f64>,
        ids: Option<&[i32]>,
    ) -> Option<(Pt, i32)> {
        let by = by.unwrap_or(CELL);
        let ids = ids.unwrap_or(&self.by_size);
        // (A piece with fewer cells than the box has can't hold it.)
        let least = (r.w / CELL).floor() * (r.d / CELL).floor();
        let mut best: Option<(Found, i32)> = None;
        for &id in ids {
            // (An id off the pieces has size undefined in the TS: the comparison is false.)
            if id >= 0
                && (id as usize) < self.sizes.len()
                && (self.sizes[id as usize] as f64) < least
            {
                continue;
            }
            let found = self.search(
                id,
                r,
                bounds,
                by,
                best.as_ref().map_or(f64::INFINITY, |b| b.0.d),
            );
            if let Some(f) = found
                && best.as_ref().is_none_or(|b| f.d < b.0.d)
            {
                best = Some((f, id));
            }
        }
        best.map(|(f, id)| (f.at, id))
    }
}

/// Where a bridge could cross the water: from bank `a` to bank `b` (each the first dry point past the
/// water, m), the way across `u` (unit, `a` to `b`: square to both banks), and how far that is (m).
#[derive(Clone, Debug, PartialEq)]
pub struct BridgeSite {
    pub a: Pt,
    pub b: Pt,
    pub u: Pt,
    pub across: f64,
}

/// The lattice the banks are looked for on (m), how near the water a point on it is a bank's (m), how far round the water is read for a bank's way (m).
const SEED: f64 = 6.0;
const NEAR: i32 = 3;
const AROUND: i32 = 8;
/// Steps along a line across the water (m).
const STEP: f64 = 0.5;
/// Two banks this near parallel (radians) are crossed square to both.
const PARALLEL: f64 = (35.0 * std::f64::consts::PI) / 180.0;

fn round2(v: f64) -> f64 {
    js::round(v * 100.0) / 100.0
}

/// The places a straight bridge could cross the water of `wet` (`W` × `D` tiles of 1 m, 1 wet;
/// `landEdit.ts` `wetTiles`), whatever the water is (a painted river, a lake's neck): from points
/// on a `SEED` m lattice by the water, across it the way its bank faces (from the wet tiles round
/// the point), to the far bank; where that faces back within `PARALLEL`, the line square to both
/// banks through the water's middle, `most` m across at most, with `landing` m of dry land in the
/// world past each bank. One site for each place (their middles 2 m apart, either way across),
/// in the order they are found; no dice.
pub fn bridge_sites(wet: &[u8], w: usize, d: usize, most: f64, landing: f64) -> Vec<BridgeSite> {
    let (wf, df) = (w as f64, d as f64);
    let tile = |x: f64, z: f64| -> i32 {
        if x < 0.0 || z < 0.0 || x >= wf || z >= df {
            -1
        } else {
            wet[z.floor() as usize * w + x.floor() as usize] as i32
        }
    };
    let is_wet = |x: f64, z: f64| tile(x, z) == 1;
    let is_dry = |x: f64, z: f64| tile(x, z) == 0;
    // The way into the water from (x, z): the mean offset of the wet tiles within `AROUND` m; null if none.
    let into = |x: f64, z: f64| -> Option<Pt> {
        let (mut sx, mut sz, mut n) = (0.0, 0.0, 0.0);
        for dz in -AROUND..=AROUND {
            for dx in -AROUND..=AROUND {
                if dx * dx + dz * dz > AROUND * AROUND || !is_wet(x + dx as f64, z + dz as f64) {
                    continue;
                }
                sx += dx as f64;
                sz += dz as f64;
                n += 1.0;
            }
        }
        let l = pmath::hypot(sx, sz);
        if n != 0.0 && l > 1e-6 {
            Some([sx / l, sz / l])
        } else {
            None
        }
    };
    // How far from `p` along `d` the water ends (m: the first dry point), within `max`; -1 if it doesn't (or leaves the world).
    let out = |p: Pt, d: Pt, max: f64| -> f64 {
        let mut s = 0.0;
        while s <= max {
            let t = tile(p[0] + d[0] * s, p[1] + d[1] * s);
            if t == 0 {
                return s;
            }
            if t < 0 {
                return -1.0;
            }
            s += STEP;
        }
        -1.0
    };
    let near_water = |x: f64, z: f64| {
        for dz in -NEAR..=NEAR {
            for dx in -NEAR..=NEAR {
                if is_wet(x + dx as f64, z + dz as f64) {
                    return true;
                }
            }
        }
        false
    };
    let mut sites: Vec<BridgeSite> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    let cos = pmath::cos(PARALLEL);
    let edge = (AROUND * 2) as f64;
    // (Not by the world's edge: the water past it is not read, and its bank's way would lean.)
    let mut z = SEED / 2.0;
    while z < df {
        let mut x = SEED / 2.0;
        while x < wf {
            let cur = (x, z);
            x += SEED;
            let (x, z) = cur;
            if x.min(z).min(wf - x).min(df - z) < edge || !is_dry(x, z) || !near_water(x, z) {
                continue;
            }
            let Some(n) = into(x, z) else { continue };
            // Across the way the bank faces: where the water begins, then where it ends.
            let mut t0 = -1.0;
            let mut s = 0.0;
            while s <= (NEAR * 2) as f64 {
                if is_wet(x + n[0] * s, z + n[1] * s) {
                    t0 = s;
                    break;
                }
                s += STEP;
            }
            if t0 < 0.0 {
                continue;
            }
            let wd = out([x + n[0] * t0, z + n[1] * t0], n, most + 1.0);
            if wd < 0.0 {
                continue;
            }
            let far: Pt = [x + n[0] * (t0 + wd), z + n[1] * (t0 + wd)];
            let m = if far[0].min(far[1]).min(wf - far[0]).min(df - far[1]) < edge {
                None
            } else {
                into(far[0], far[1])
            };
            let Some(m) = m else { continue };
            if -(m[0] * n[0] + m[1] * n[1]) < cos {
                continue;
            }
            // Square to both banks, through the water's middle.
            let mut u: Pt = [n[0] - m[0], n[1] - m[1]];
            let l = pmath::hypot(u[0], u[1]);
            u = [u[0] / l, u[1] / l];
            if u[0] < 0.0 || (u[0] == 0.0 && u[1] < 0.0) {
                u = [-u[0], -u[1]];
            }
            let mid: Pt = [x + n[0] * (t0 + wd / 2.0), z + n[1] * (t0 + wd / 2.0)];
            if !is_wet(mid[0], mid[1]) {
                continue;
            }
            let da = out(mid, [-u[0], -u[1]], most);
            let db = out(mid, u, most);
            if da < 0.0 || db < 0.0 || da + db > most {
                continue;
            }
            // (Its banks a little onto the dry land: rounded, they stay there.)
            let a: Pt = [mid[0] - u[0] * (da + 0.1), mid[1] - u[1] * (da + 0.1)];
            let b: Pt = [mid[0] + u[0] * (db + 0.1), mid[1] + u[1] * (db + 0.1)];
            let mut landed = true;
            let mut s = 0.0;
            while s <= landing && landed {
                landed = is_dry(a[0] - u[0] * s, a[1] - u[1] * s)
                    && is_dry(b[0] + u[0] * s, b[1] + u[1] * s);
                s += 1.0;
            }
            if !landed {
                continue;
            }
            let c: Pt = [(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0];
            let key = format!(
                "{},{}",
                js::number_to_string(js::round(c[0] / 2.0)),
                js::number_to_string(js::round(c[1] / 2.0))
            );
            if !seen.insert(key) {
                continue;
            }
            sites.push(BridgeSite {
                a: [round2(a[0]), round2(a[1])],
                b: [round2(b[0]), round2(b[1])],
                u: [js::round(u[0] * 1e4) / 1e4, js::round(u[1] * 1e4) / 1e4],
                across: round2(da + db),
            });
        }
        z += SEED;
    }
    sites
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A `w` × `w` world's 1 m tiles, wet within `width / 2` of each line through its middle at the angles given (degrees, from the x axis).
    fn rivers(w: usize, width: f64, angles: &[f64]) -> Vec<u8> {
        let at = [w as f64 / 2.0, w as f64 / 2.0];
        let mut wet = vec![0u8; w * w];
        for z in 0..w {
            for x in 0..w {
                for deg in angles {
                    let a = (deg * std::f64::consts::PI) / 180.0;
                    // (How far the tile's middle is off the line.)
                    let off = (-(x as f64 + 0.5 - at[0]) * libm::sin(a)
                        + (z as f64 + 0.5 - at[1]) * libm::cos(a))
                    .abs();
                    if off < width / 2.0 {
                        wet[z * w + x] = 1;
                    }
                }
            }
        }
        wet
    }

    /// The 8 m cells over 1 m tiles, wet if any of their tiles is.
    fn cells(wet: &[u8], w: usize) -> (usize, usize, Vec<u8>) {
        let gw = (w as f64 / CELL).ceil() as usize;
        let mut water = vec![0u8; gw * gw];
        for z in 0..w {
            for x in 0..w {
                if wet[z * w + x] != 0 {
                    water[z / 8 * gw + x / 8] = 1;
                }
            }
        }
        (gw, gw, water)
    }

    /// The angle (degrees, 0..90) between a way and a line at `deg`.
    fn off_square(u: Pt, deg: f64) -> f64 {
        let a = (deg * std::f64::consts::PI) / 180.0;
        libm::asin((u[0] * libm::cos(a) + u[1] * libm::sin(a)).abs().min(1.0)) * 180.0
            / std::f64::consts::PI
    }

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
    fn a_river_cross_cuts_the_land_into_four_pieces_each_told_apart() {
        let w = 480usize;
        let (gw, gd, water) = cells(&rivers(w, 30.0, &[0.0, 90.0]), w);
        let pieces = dry_pieces(gw, gd, &water);
        assert_eq!(pieces.sizes.len(), 4);
        let quarters = [
            [100.0, 100.0],
            [380.0, 100.0],
            [100.0, 380.0],
            [380.0, 380.0],
        ];
        let ids: Vec<i32> = quarters.iter().map(|p| pieces.of(*p)).collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), 4);
        assert!(ids.iter().all(|&id| id >= 0));
        assert_eq!(pieces.of([240.0, 240.0]), -1);
        assert_eq!(pieces.by_size.len(), 4);
        // A box on one quarter stands on its piece, not on another's; one across the river on none.
        let b = rect(60.0, 60.0, 120.0, 100.0);
        assert!(pieces.holds(ids[0], &b, 8.0));
        assert!(!pieces.holds(ids[1], &b, 8.0));
        assert!(!pieces.holds(ids[0], &rect(180.0, 60.0, 120.0, 100.0), 8.0));
        // The nearest place a box fits on a piece, and on whichever piece is nearest.
        let bounds = [0.0, 0.0, w as f64 - b.w, w as f64 - b.d];
        let at = pieces.nearest(ids[3], &b, &bounds, None).expect("a place");
        assert!(pieces.holds(ids[3], &rect(at[0], at[1], b.w, b.d), 8.0));
        let any = pieces.nearest_any(&rect(300.0, 70.0, 120.0, 100.0), &bounds, None, None);
        assert_eq!(any.map(|a| a.1), Some(ids[1]));
    }

    #[test]
    fn a_30_m_river_crossings_square_to_it_about_its_width() {
        for deg in [0.0, 30.0] {
            let w = 400usize;
            let wet = rivers(w, 30.0, &[deg]);
            let sites = bridge_sites(&wet, w, w, 40.0, 24.0);
            assert!(sites.len() > 10);
            for s in &sites {
                assert!(off_square(s.u, deg) < 6.0);
                assert!(s.across > 29.0);
                assert!(s.across < 33.0);
                // Its banks dry, the water between them.
                assert_eq!(
                    wet[s.a[1].floor() as usize * w + s.a[0].floor() as usize],
                    0
                );
                assert_eq!(
                    wet[s.b[1].floor() as usize * w + s.b[0].floor() as usize],
                    0
                );
                let mid = [(s.a[0] + s.b[0]) / 2.0, (s.a[1] + s.b[1]) / 2.0];
                assert_eq!(
                    wet[mid[1].floor() as usize * w + mid[0].floor() as usize],
                    1
                );
            }
        }
    }

    #[test]
    fn none_over_a_river_60_m_across() {
        let w = 400usize;
        assert!(bridge_sites(&rivers(w, 60.0, &[20.0]), w, w, 40.0, 24.0).is_empty());
    }

    #[test]
    fn across_a_cross_between_the_quarters_the_same_every_time() {
        let w = 480usize;
        let wet = rivers(w, 30.0, &[0.0, 90.0]);
        let sites = bridge_sites(&wet, w, w, 40.0, 24.0);
        let (gw, gd, water) = cells(&wet, w);
        let pieces = dry_pieces(gw, gd, &water);
        // (Each end 12 m inland of its bank, where a bridge's end stands.)
        let inland = |s: &BridgeSite| {
            [
                pieces.of([s.a[0] - s.u[0] * 12.0, s.a[1] - s.u[1] * 12.0]),
                pieces.of([s.b[0] + s.u[0] * 12.0, s.b[1] + s.u[1] * 12.0]),
            ]
        };
        assert!(sites.iter().all(|s| inland(s).iter().all(|&id| id >= 0)));
        let pairs: HashSet<String> = sites
            .iter()
            .map(|s| {
                let mut p = inland(s);
                p.sort();
                format!("{}-{}", p[0], p[1])
            })
            .collect();
        // (Each quarter to the two beside it; none over the crossing itself.)
        assert_eq!(pairs.len(), 4);
        assert_eq!(bridge_sites(&wet, w, w, 40.0, 24.0), sites);
    }
}
