//! Zone fields: a port of web/src/render/shared/zones.ts (W0-076).

use std::collections::{HashMap, HashSet};

use client_base::noise::smooth;
use client_base::protocol_town::{WorldZone, ZoneKind};

/// The grid's cells (m).
pub const ZONE_CELL: f64 = 4.0;
/// Cells this near (m) a zone's edge have their true distance to it (`exact_near_edges`); further ones the chamfer's.
const EXACT_BAND: f64 = 32.0;
/// How far (cells) the farmland's edge is evened out each way (`evened`): past the generator's 10 m steps.
const EVEN_CELLS: i64 = 2;

/// `ZoneField.share` from what `ZoneField.edge` gave there (metres inside the zones): 0..1, over a soft edge `soft` m each side.
pub fn share_at(edge: f64, soft: f64) -> f64 {
    if edge == f64::NEG_INFINITY {
        return 0.0;
    }
    smooth((edge + soft) / (2.0 * soft))
}

/// `v` past either end of [0, `size`] mirrored back across that end (once: the land past the edge is narrower than the world).
fn mirror(v: f64, size: f64) -> f64 {
    if v < 0.0 {
        -v
    } else if v > size {
        2.0 * size - v
    } else {
        v
    }
}

type Poly = [f64; 2];

#[derive(Clone)]
pub struct ZoneField {
    gw: usize,
    gd: usize,
    w: f64,
    d: f64,
    /// Each kind's signed distance at the cells' middles (m, above 0 inside); missing: no zone of it.
    fields: Vec<(ZoneKind, Vec<f32>)>,
}

impl ZoneField {
    /// `masks`: kinds drawn from a grid of cells instead of `zones`' outlines (the land's cover, `game/land.ts`:
    /// `gw` x `gd` cells of `ZONE_CELL` m, 1 inside), each `set_mask`'s way; the outlines of those kinds are left out.
    pub fn new(zones: &[WorldZone], w: f64, d: f64, masks: Option<&[(ZoneKind, &[u8])]>) -> Self {
        let gw = (w / ZONE_CELL).ceil().max(1.0) as usize;
        let gd = (d / ZONE_CELL).ceil().max(1.0) as usize;
        let mut f = ZoneField {
            gw,
            gd,
            w,
            d,
            fields: Vec::new(),
        };
        let masks = masks.unwrap_or(&[]);
        for (kind, mask) in masks {
            f.set_mask(*kind, mask);
        }
        // Map.groupBy: kinds in order of first appearance.
        let mut groups: Vec<(ZoneKind, Vec<&[Poly]>)> = Vec::new();
        for z in zones {
            match groups.iter_mut().find(|(k, _)| *k == z.kind) {
                Some((_, l)) => l.push(&z.poly),
                None => groups.push((z.kind, vec![&z.poly])),
            }
        }
        for (kind, polys) in groups {
            if masks.iter().any(|(k, _)| *k == kind) {
                continue;
            }
            let inside = f.rasterise(&polys);
            if !inside.iter().any(|&v| v != 0) {
                continue;
            }
            let sd = f.exact_near_edges(f.signed_distance(&inside), &polys);
            // (Farmland's outline is the generator's 10 m cells', a staircase along every slanted edge: evened out.)
            let sd = if kind == ZoneKind::Fields {
                f.evened(&sd, EVEN_CELLS)
            } else {
                sd
            };
            f.put(kind, Some(sd));
        }
        f
    }

    fn put(&mut self, kind: ZoneKind, v: Option<Vec<f32>>) {
        match (self.fields.iter().position(|(k, _)| *k == kind), v) {
            (Some(i), Some(v)) => self.fields[i].1 = v,
            (Some(i), None) => {
                self.fields.remove(i);
            }
            (None, Some(v)) => self.fields.push((kind, v)),
            (None, None) => {}
        }
    }

    fn field(&self, kind: ZoneKind) -> Option<&Vec<f32>> {
        self.fields.iter().find(|(k, _)| *k == kind).map(|(_, f)| f)
    }

    /// The grid's cells across and down (`ZONE_CELL` m each, from the world's corner).
    pub fn size(&self) -> [usize; 2] {
        [self.gw, self.gd]
    }

    /// The zones of `kind` from a grid of cells (`size`, row-major; not 0: inside) rather than outlines: its signed
    /// distance (two chamfer passes each way, from the cells' middles), evened out as the farmland's outline is
    /// (`EVEN_CELLS`): the grid's steps would show along every slanted edge. An empty mask: no zone of it.
    pub fn set_mask(&mut self, kind: ZoneKind, mask: &[u8]) {
        let zero;
        let inside: &[u8] = if mask.len() == self.gw * self.gd {
            mask
        } else {
            zero = vec![0u8; self.gw * self.gd];
            &zero
        };
        if !inside.iter().any(|&v| v != 0) {
            self.put(kind, None);
            return;
        }
        let sd = self.evened(&self.signed_distance(inside), EVEN_CELLS);
        self.put(kind, Some(sd));
    }

    /// The box (m: x0, z0, x1, z1) round the cells inside the zones of `kind`, or None without any.
    pub fn extent(&self, kind: ZoneKind) -> Option<[f64; 4]> {
        let f = self.field(kind)?;
        let (mut i0, mut j0, mut i1, mut j1) = (usize::MAX, usize::MAX, 0usize, 0usize);
        let mut any = false;
        for j in 0..self.gd {
            for i in 0..self.gw {
                if f[j * self.gw + i] <= 0.0 {
                    continue;
                }
                any = true;
                i0 = i0.min(i);
                j0 = j0.min(j);
                i1 = i1.max(i);
                j1 = j1.max(j);
            }
        }
        if !any {
            return None;
        }
        Some([
            i0 as f64 * ZONE_CELL,
            j0 as f64 * ZONE_CELL,
            (i1 + 1) as f64 * ZONE_CELL,
            (j1 + 1) as f64 * ZONE_CELL,
        ])
    }

    /// Whether the world has a zone of `kind`.
    pub fn has(&self, kind: ZoneKind) -> bool {
        self.field(kind).is_some()
    }

    /// Metres inside the zones of `kind` at (x, z) (below 0: outside, that far from the nearest), read
    /// between the cells' middles; -Infinity without any. Outside the world: the water's at the edge,
    /// carried on outward (deeper in water that reaches the edge, further from water that doesn't); the
    /// other kinds' at the point mirrored back across the edge, so a meadow or a wood the edge cuts ends
    /// past it as it began inside, not as a stripe drawn straight out to the horizon.
    pub fn edge(&self, kind: ZoneKind, x: f64, z: f64) -> f64 {
        let Some(f) = self.field(kind) else {
            return f64::NEG_INFINITY;
        };
        let carried = kind == ZoneKind::Water;
        let (mx, mz) = if carried {
            (x, z)
        } else {
            (mirror(x, self.w), mirror(z, self.d))
        };
        let cx = self.w.min(0f64.max(mx));
        let cz = self.d.min(0f64.max(mz));
        let out = if carried {
            libm::hypot(x - cx, z - cz)
        } else {
            0.0
        };
        let gx = ((self.gw - 1) as f64).min(0f64.max(cx / ZONE_CELL - 0.5));
        let gz = ((self.gd - 1) as f64).min(0f64.max(cz / ZONE_CELL - 0.5));
        let x0 = gx.floor();
        let z0 = gz.floor();
        let x1 = ((self.gw - 1) as f64).min(x0 + 1.0) as usize;
        let z1 = ((self.gd - 1) as f64).min(z0 + 1.0) as usize;
        let (x0, z0) = (x0 as usize, z0 as usize);
        let u = gx - x0 as f64;
        let v = gz - z0 as f64;
        let at = |i: usize, j: usize| f[j * self.gw + i] as f64;
        let e = (at(x0, z0) * (1.0 - u) + at(x1, z0) * u) * (1.0 - v)
            + (at(x0, z1) * (1.0 - u) + at(x1, z1) * u) * v;
        if e > 0.0 { e + out } else { e - out }
    }

    /// How much of a point is in the zones of `kind`, 0..1, over a soft edge `soft` m each side of it.
    pub fn share(&self, kind: ZoneKind, x: f64, z: f64, soft: f64) -> f64 {
        share_at(self.edge(kind, x, z), soft)
    }

    /// The cells whose middle is inside an odd number of `polys` (even-odd, as the generator's `rasterize`).
    fn rasterise(&self, polys: &[&[Poly]]) -> Vec<u8> {
        let (gw, gd) = (self.gw, self.gd);
        let mut mask = vec![0u8; gw * gd];
        for poly in polys {
            for j in 0..gd {
                let zc = (j as f64 + 0.5) * ZONE_CELL;
                let mut xs: Vec<f64> = Vec::new();
                let n = poly.len();
                let mut b = n.wrapping_sub(1);
                for a in 0..n {
                    let ([xa, za], [xb, zb]) = (poly[a], poly[b]);
                    if (za > zc) != (zb > zc) {
                        xs.push(((xb - xa) * (zc - za)) / (zb - za) + xa);
                    }
                    b = a;
                }
                xs.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
                let mut k = 0;
                while k + 1 < xs.len() {
                    let i0 = 0f64.max((xs[k] / ZONE_CELL - 0.5).ceil()) as usize;
                    let i1 = (gw as f64).min((xs[k + 1] / ZONE_CELL - 0.5).ceil()) as usize;
                    for i in i0..i1 {
                        mask[j * gw + i] ^= 1;
                    }
                    k += 2;
                }
            }
        }
        mask
    }

    /// The cells within `EXACT_BAND` m of the edge given their true distance to the polygons' edges
    /// (the chamfer's follows the cells: a shore drawn from it would step along the grid), its sign kept.
    fn exact_near_edges(&self, mut sd: Vec<f32>, polys: &[&[Poly]]) -> Vec<f32> {
        let b = 16.0;
        let bw = (self.w / b).ceil() as i64 + 1;
        let bd = (self.d / b).ceil() as i64 + 1;
        let mut buckets: HashMap<i64, Vec<usize>> = HashMap::new();
        let mut segs: Vec<f64> = Vec::new();
        for poly in polys {
            let n = poly.len();
            let mut bi = n.wrapping_sub(1);
            for a in 0..n {
                let ([xa, za], [xb, zb]) = (poly[bi], poly[a]);
                bi = a;
                let k = segs.len() / 4;
                segs.extend([xa, za, xb, zb]);
                let j0 = 0f64.max((za.min(zb) / b).floor()) as i64;
                let j1 = (bd - 1).min((za.max(zb) / b).floor() as i64);
                let i0 = 0f64.max((xa.min(xb) / b).floor()) as i64;
                let i1 = (bw - 1).min((xa.max(xb) / b).floor() as i64);
                for j in j0..=j1 {
                    for i in i0..=i1 {
                        buckets.entry(j * bw + i).or_default().push(k);
                    }
                }
            }
        }
        let reach = (EXACT_BAND / b).ceil() as i64;
        let mut seen: HashSet<usize> = HashSet::new();
        for j in 0..self.gd {
            for i in 0..self.gw {
                let c = j * self.gw + i;
                if (sd[c] as f64).abs() > EXACT_BAND {
                    continue;
                }
                let x = (i as f64 + 0.5) * ZONE_CELL;
                let z = (j as f64 + 0.5) * ZONE_CELL;
                let bi = (x / b).floor() as i64;
                let bj = (z / b).floor() as i64;
                let mut best = f64::INFINITY;
                seen.clear();
                for v in 0.max(bj - reach)..=(bd - 1).min(bj + reach) {
                    for u in 0.max(bi - reach)..=(bw - 1).min(bi + reach) {
                        let Some(list) = buckets.get(&(v * bw + u)) else {
                            continue;
                        };
                        for &k in list {
                            if !seen.insert(k) {
                                continue;
                            }
                            let (xa, za, xb, zb) = (
                                segs[k * 4],
                                segs[k * 4 + 1],
                                segs[k * 4 + 2],
                                segs[k * 4 + 3],
                            );
                            let dx = xb - xa;
                            let dz = zb - za;
                            let q = dx * dx + dz * dz;
                            let t = 0f64.max(1f64.min(
                                ((x - xa) * dx + (z - za) * dz) / if q == 0.0 { 1.0 } else { q },
                            ));
                            let d = libm::hypot(x - xa - dx * t, z - za - dz * t);
                            if d < best {
                                best = d;
                            }
                        }
                    }
                }
                if best < f64::INFINITY {
                    sd[c] = if sd[c] > 0.0 {
                        best as f32
                    } else {
                        (-best) as f32
                    };
                }
            }
        }
        sd
    }

    /// `sd` with each cell the mean of the cells within `r` of it, twice over (a box blur each way, twice: nearly a
    /// round one): the edge (where it is 0) loses corners smaller than that, and along a straight edge it is still the
    /// distance to it.
    fn evened(&self, sd: &[f32], r: i64) -> Vec<f32> {
        let (gw, gd) = (self.gw as i64, self.gd as i64);
        let mut from = sd.to_vec();
        let mut to = vec![0f32; sd.len()];
        for pass in 0..4 {
            // (Along x on even passes, along z on odd ones; the edge's cells stand in for those past it.)
            let (n, m, step, row) = if pass % 2 == 0 {
                (gw, gd, 1, gw)
            } else {
                (gd, gw, gw, 1)
            };
            for j in 0..m {
                let base = j * row;
                let mut sum = 0f64;
                for k in -r..=r {
                    sum += from[(base + (n - 1).min(0.max(k)) * step) as usize] as f64;
                }
                for i in 0..n {
                    to[(base + i * step) as usize] = (sum / (2 * r + 1) as f64) as f32;
                    sum += from[(base + (n - 1).min(i + r + 1) * step) as usize] as f64
                        - from[(base + 0.max(i - r) * step) as usize] as f64;
                }
            }
            std::mem::swap(&mut from, &mut to);
        }
        from
    }

    /// Signed distance (m) from each cell's middle to the edge between inside and outside cells (two chamfer passes each way).
    fn signed_distance(&self, inside: &[u8]) -> Vec<f32> {
        let to_inside = self.chamfer(inside, 1);
        let to_outside = self.chamfer(inside, 0);
        let h = ZONE_CELL / 2.0;
        (0..inside.len())
            .map(|i| {
                if inside[i] != 0 {
                    (to_outside[i] as f64 - h) as f32
                } else {
                    (-(to_inside[i] as f64 - h)) as f32
                }
            })
            .collect()
    }

    /// Distance (m) from each cell to the nearest cell whose `mask` is `value` (0 on those).
    fn chamfer(&self, mask: &[u8], value: u8) -> Vec<f32> {
        let (gw, gd) = (self.gw, self.gd);
        // (No cell of that value at all: as far as the world is wide.)
        let far = ((gw + gd) as f64 * ZONE_CELL) as f32;
        let mut dist: Vec<f32> = mask
            .iter()
            .map(|&m| if m == value { 0.0 } else { far })
            .collect();
        let c = ZONE_CELL;
        let diag = c * std::f64::consts::SQRT_2;
        let relax = |dist: &mut Vec<f32>, i: usize, j: usize, cost: f64| {
            let v = dist[j] as f64 + cost;
            if v < dist[i] as f64 {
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
        dist
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<[f64; 2]> {
        vec![[x0, z0], [x1, z0], [x1, z1], [x0, z1]]
    }
    fn zone(kind: ZoneKind, poly: Vec<[f64; 2]>) -> WorldZone {
        WorldZone { kind, poly }
    }

    #[test]
    fn inside_a_zone_the_distance_to_its_edge_is_above_0_outside_below_within_a_cell() {
        let f = ZoneField::new(
            &[zone(ZoneKind::Water, square(100.0, 100.0, 200.0, 200.0))],
            400.0,
            400.0,
            None,
        );
        assert!(f.has(ZoneKind::Water));
        assert!(!f.has(ZoneKind::Woods));
        assert_eq!(f.edge(ZoneKind::Woods, 150.0, 150.0), f64::NEG_INFINITY);
        assert!((f.edge(ZoneKind::Water, 150.0, 150.0) - 50.0).abs() < ZONE_CELL * 1.5);
        assert!((f.edge(ZoneKind::Water, 150.0, 120.0) - 20.0).abs() < ZONE_CELL * 1.5);
        assert!((f.edge(ZoneKind::Water, 150.0, 60.0) + 40.0).abs() < ZONE_CELL * 1.5);
        assert!(f.edge(ZoneKind::Water, 200.0, 150.0).abs() < ZONE_CELL);
    }

    #[test]
    fn the_share_goes_from_0_to_1_across_the_soft_edge() {
        let f = ZoneField::new(
            &[zone(ZoneKind::Woods, square(100.0, 0.0, 400.0, 400.0))],
            400.0,
            400.0,
            None,
        );
        assert_eq!(f.share(ZoneKind::Woods, 50.0, 200.0, 8.0), 0.0);
        assert_eq!(f.share(ZoneKind::Woods, 200.0, 200.0, 8.0), 1.0);
        let mid = f.share(ZoneKind::Woods, 100.0, 200.0, 8.0);
        assert!(mid > 0.2 && mid < 0.8);
    }

    #[test]
    fn a_ring_with_its_hole_bridged_in_leaves_the_hole_out() {
        let poly = vec![
            [0.0, 0.0],
            [200.0, 0.0],
            [200.0, 200.0],
            [0.0, 200.0],
            [0.0, 0.0],
            [50.0, 50.0],
            [50.0, 150.0],
            [150.0, 150.0],
            [150.0, 50.0],
            [50.0, 50.0],
        ];
        let f = ZoneField::new(&[zone(ZoneKind::Meadow, poly)], 200.0, 200.0, None);
        assert!(f.edge(ZoneKind::Meadow, 100.0, 100.0) < 0.0);
        assert!(f.edge(ZoneKind::Meadow, 20.0, 100.0) > 0.0);
    }

    #[test]
    fn farmlands_edge_is_evened_out() {
        let mut stairs: Vec<[f64; 2]> = Vec::new();
        for k in 0..20 {
            let k = k as f64;
            stairs.push([100.0 + k * 10.0, 100.0 + k * 10.0]);
            stairs.push([110.0 + k * 10.0, 100.0 + k * 10.0]);
        }
        stairs.push([300.0, 300.0]);
        stairs.push([100.0, 300.0]);
        let wobble = |f: &ZoneField, kind: ZoneKind| {
            let at: Vec<f64> = (140..=260)
                .map(|t| f.edge(kind, t as f64 + 5.0, t as f64))
                .collect();
            let mean = at.iter().sum::<f64>() / at.len() as f64;
            at.iter().map(|v| (v - mean).abs()).fold(f64::MIN, f64::max)
        };
        let fields = ZoneField::new(
            &[zone(ZoneKind::Fields, stairs.clone())],
            400.0,
            400.0,
            None,
        );
        let woods = ZoneField::new(&[zone(ZoneKind::Woods, stairs)], 400.0, 400.0, None);
        assert!(wobble(&woods, ZoneKind::Woods) > 1.5);
        assert!(wobble(&fields, ZoneKind::Fields) < 0.75);
        assert!(fields.edge(ZoneKind::Fields, 150.0, 280.0) > 15.0);
        assert!(fields.edge(ZoneKind::Fields, 280.0, 150.0) < -15.0);
    }

    #[test]
    fn a_zone_along_the_worlds_edge_goes_on_past_it() {
        let f = ZoneField::new(
            &[zone(ZoneKind::Water, square(0.0, 0.0, 400.0, 60.0))],
            400.0,
            400.0,
            None,
        );
        assert!(f.edge(ZoneKind::Water, 200.0, -100.0) > 100.0);
        assert!(f.edge(ZoneKind::Water, 200.0, 500.0) < -400.0);
    }

    #[test]
    fn past_the_worlds_edge_a_meadow_or_a_wood_is_the_lands_mirrored() {
        let f = ZoneField::new(
            &[zone(ZoneKind::Meadow, square(150.0, 0.0, 250.0, 40.0))],
            400.0,
            400.0,
            None,
        );
        assert!(f.edge(ZoneKind::Meadow, 200.0, -20.0) > 0.0);
        assert!(f.edge(ZoneKind::Meadow, 200.0, -120.0) < -60.0);
        assert!(
            (f.edge(ZoneKind::Meadow, 200.0, -30.0) - f.edge(ZoneKind::Meadow, 200.0, 30.0)).abs()
                < 0.01
        );
        assert!(f.edge(ZoneKind::Meadow, 50.0, -200.0) < 0.0);
    }
}
