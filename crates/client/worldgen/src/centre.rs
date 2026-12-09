//! A main town's centre: a port of web/src/game/centre.ts (G-02), and the land a town's lots take (`Ground`, from
//! web/src/game/town.ts:546-610, which `chooseCentre` and `parking` need before `town` is ported: G-06 re-exports it).
//!
//! `choose_centre` picks the high street and a square off it, kept clear of lots; `outline` is its outline
//! (`WorldMeta.centre`), `narrow_centre`/`densest_centre` narrow it to where it is the densest, `centre_density` measures it.

use client_base::protocol_town::{RoadKind, RoadPlan};

use crate::footprints::{add, ccw, fill_poly, r2, rect_from, rect_poly, tiles_of};
pub use crate::open_draft::{Centre, CentreAt};
use crate::roads::{Pt, dist, inside, left_of, lengths, nearest, point_at, road_mask};
use crate::town_types::Rect;

/// How far in from the land's edge a lot must keep (m, `town.ts` `MARGIN`).
pub const MARGIN: f64 = 8.0;

/// The land of a town's tiles a lot may still take: not a road, not a green, not taken yet (`town.ts` `Ground`).
/// (The TS shares the roads' and greens' mask between grounds of the same roads in a `WeakMap`: left out; `edit::ground` keeps the base ground per thread.)
#[derive(Clone, Debug, PartialEq)]
pub struct Ground {
    pub w: usize,
    pub d: usize,
    taken: Vec<u8>,
    /// The tiles the roads alone take.
    roads: Vec<u8>,
}

impl Ground {
    pub fn new(w: usize, d: usize, roads: &[RoadPlan], greens: &[Vec<Pt>]) -> Self {
        let base = road_mask(roads, w, d, 0.5);
        let mut mask = base.clone();
        for g in greens {
            let lo = |i: usize| g.iter().fold(f64::INFINITY, |a, p| a.min(p[i]));
            let hi = |i: usize| g.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[i]));
            let (x0, x1) = (
                f64::max(0.0, lo(0).floor()),
                f64::min(w as f64, hi(0).ceil()),
            );
            let (z0, z1) = (
                f64::max(0.0, lo(1).floor()),
                f64::min(d as f64, hi(1).ceil()),
            );
            let mut z = z0;
            while z < z1 {
                let mut x = x0;
                while x < x1 {
                    if inside(g, x + 0.5, z + 0.5) {
                        mask[z as usize * w + x as usize] = 1;
                    }
                    x += 1.0;
                }
                z += 1.0;
            }
        }
        Ground {
            w,
            d,
            taken: mask,
            roads: base,
        }
    }

    /// Whether `r` is clear, `margin` m inside the edge of the land (`greens`: it may lie on a green, off the roads).
    pub fn free(&self, r: &Rect, margin: f64, greens: bool) -> bool {
        let (w, d) = (self.w as f64, self.d as f64);
        if r.x < margin || r.z < margin || r.x + r.w > w - margin || r.z + r.d > d - margin {
            return false;
        }
        let mask = if greens { &self.roads } else { &self.taken };
        let mut z = r.z;
        while z < r.z + r.d {
            let mut x = r.x;
            while x < r.x + r.w {
                if mask[z as usize * self.w + x as usize] != 0 {
                    return false;
                }
                x += 1.0;
            }
            z += 1.0;
        }
        true
    }

    /// Takes `r` (and `grow` m round it).
    pub fn take(&mut self, r: &Rect, grow: f64) {
        let (w, d) = (self.w as f64, self.d as f64);
        let mut z = f64::max(0.0, r.z - grow);
        while z < f64::min(d, r.z + r.d + grow) {
            let mut x = f64::max(0.0, r.x - grow);
            while x < f64::min(w, r.x + r.w + grow) {
                self.taken[z as usize * self.w + x as usize] = 1;
                x += 1.0;
            }
            z += 1.0;
        }
    }

    /// Takes the tile at (`x`, `z`) (`take` of a 1 × 1 rectangle).
    pub fn take_tile(&mut self, x: f64, z: f64) {
        self.take(
            &Rect {
                x,
                z,
                w: 1.0,
                d: 1.0,
                look: None,
            },
            0.0,
        );
    }

    /// Takes the tiles set in `mask` (one per tile, row-major): water, say.
    pub fn block(&mut self, mask: &[u8]) {
        for (t, m) in self.taken.iter_mut().zip(mask) {
            if *m != 0 {
                *t = 1;
            }
        }
    }

    /// The tiles the roads take (one per tile, row-major: `road_mask`).
    pub fn road_tiles(&self) -> &[u8] {
        &self.roads
    }

    /// A copy of what is taken (one per tile, row-major).
    pub fn mask(&self) -> Vec<u8> {
        self.taken.clone()
    }

    /// Whether the tile under a point is taken.
    pub fn taken_at(&self, x: f64, z: f64) -> bool {
        let (tx, tz) = (x.floor(), z.floor());
        tx < 0.0
            || tz < 0.0
            || tx >= self.w as f64
            || tz >= self.d as f64
            || self.taken[tz as usize * self.w + tx as usize] == 1
    }
}

/// How long a main town's high street is (m, at most), and how far its centre reaches either side of its middle line.
const HIGH_STREET: f64 = 180.0;
const BAND: f64 = 32.0;
/// The bands a centre's outline is tried at, widest first.
pub const BANDS: [f64; 4] = [BAND, 24.0, 18.0, 12.0];
/// What a city's avenue counts against being its high street (m, as nearer the middle).
const AVENUE_HIGH_STREET: f64 = 400.0;
/// A centre's side narrowed to its kerb (`narrow_centre`): the road's half-width and its pavement, about (m).
const KERB_BAND: f64 = 6.0;
/// A main town's square (m along its street, m deep), the larger first.
const SQUARES: [[f64; 2]; 3] = [[26.0, 18.0], [20.0, 15.0], [16.0, 12.0]];
/// A main town's centre is built over at least this many times as densely as the rest of its box.
pub const DENSEST: f64 = 1.15;
/// Off the land's edge (m), as the lots keep.
pub const EDGE: f64 = 8.0;

/// Whether a polyline crosses itself (two segments not next to each other meeting).
pub fn self_crossing(poly: &[Pt]) -> bool {
    let n = poly.len();
    let cross = |o: Pt, a: Pt, b: Pt| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    for i in 0..n {
        for j in i + 2..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            let (a, b, c, d) = (poly[i], poly[(i + 1) % n], poly[j], poly[(j + 1) % n]);
            if cross(a, b, c) * cross(a, b, d) < 0.0 && cross(c, d, a) * cross(c, d, b) < 0.0 {
                return true;
            }
        }
    }
    false
}

/// A main town's centre (area `area`): its high street, the stretch of its streets nearest `middle` with the most free
/// land round it, and the largest square off it that fits (its tiles taken on `ground`). None: no street long enough.
pub fn choose_centre(
    roads: &[RoadPlan],
    area_roads: &[usize],
    middle: Pt,
    ground: &mut Ground,
    area: f64,
    steep: &dyn Fn(f64, f64) -> bool,
) -> Option<Centre> {
    struct Best {
        road: usize,
        s0: f64,
        s1: f64,
        side: f64,
        score: f64,
    }
    let mut best: Option<Best> = None;
    for &r in area_roads {
        let road = &roads[r];
        if matches!(road.kind, Some(RoadKind::Country | RoadKind::Trail)) {
            continue;
        }
        let ls = lengths(&road.points);
        let l = ls[ls.len() - 1];
        let half = f64::min(HIGH_STREET / 2.0, l / 2.0 - 6.0);
        if half < 20.0 {
            continue;
        }
        let near = nearest(&road.points, middle[0], middle[1], Some(&ls));
        for shift in [0.0, -50.0, 50.0, -100.0, 100.0] {
            let mid = f64::max(6.0 + half, f64::min(l - 6.0 - half, near.s + shift));
            let p = point_at(&road.points, mid, &ls).p;
            let probe = Centre {
                area,
                poly: vec![],
                square: None,
                road: r as f64,
                s0: mid - half,
                s1: mid + half,
                band: BAND,
                at: None,
            };
            // (The widest band whose outline doesn't cross itself.)
            let Some(band) = BANDS
                .into_iter()
                .find(|&b| !self_crossing(&outline(roads, &probe, b, b)))
            else {
                continue;
            };
            let poly = outline(roads, &probe, band, band);
            let (mut free, mut all) = (0.0, 0.0);
            fill_poly(&poly, ground.w, ground.d, &mut |i| {
                all += 1.0;
                let (x, z) = ((i % ground.w) as f64 + 0.5, (i / ground.w) as f64 + 0.5);
                if !ground.taken_at(x, z) && !steep(x, z) {
                    free += 1.0;
                }
            });
            let kind = match road.kind {
                Some(RoadKind::Lane) => 40.0,
                Some(RoadKind::Avenue) => AVENUE_HIGH_STREET,
                _ => 0.0,
            };
            let score = dist(p, middle) + kind + (1.0 - free / f64::max(1.0, all)) * 200.0;
            if best.as_ref().is_none_or(|b| score < b.score) {
                best = Some(Best {
                    road: r,
                    s0: mid - half,
                    s1: mid + half,
                    side: near.side as f64,
                    score,
                });
            }
        }
    }
    let best = best?;
    let road = &roads[best.road];
    let pts = &road.points;
    let ls = lengths(pts);
    let (s0, s1) = (best.s0, best.s1);
    let mid = (s0 + s1) / 2.0;
    let front = road.width / 2.0 + 1.5;
    // The square: the largest that fits, nearest the middle, on the middle's side first.
    struct Square {
        poly: Vec<Pt>,
        side: f64,
        s: f64,
        w: f64,
        d: f64,
    }
    let mut square: Option<Square> = None;
    'sizes: for [w, d] in SQUARES {
        for side in [best.side, -best.side] {
            for k in 0..=12 {
                if square.is_some() {
                    break;
                }
                let s = mid + (if k % 2 == 1 { 1.0 } else { -1.0 }) * (k as f64 / 2.0).ceil() * 6.0;
                if s - w / 2.0 < s0 || s + w / 2.0 > s1 {
                    continue;
                }
                let q = point_at(pts, s, &ls);
                let l = left_of(q.t);
                let n: Pt = [l[0] * side, l[1] * side];
                let poly = rect_from(add(q.p, n, front), q.t, n, w, d);
                let mut clear = true;
                let g = &*ground;
                tiles_of(&poly, 0.0, &mut |x, z| {
                    if !inside(&poly, x + 0.5, z + 0.5) {
                        return false;
                    }
                    let (gw, gd) = (g.w as f64, g.d as f64);
                    clear = !g.taken_at(x + 0.5, z + 0.5)
                        && x >= EDGE
                        && z >= EDGE
                        && x < gw - EDGE
                        && z < gd - EDGE;
                    !clear
                });
                if clear {
                    square = Some(Square {
                        poly,
                        side,
                        s,
                        w,
                        d,
                    });
                }
            }
            if square.is_some() {
                break 'sizes;
            }
        }
    }
    if let Some(sq) = &square {
        let mut tiles = Vec::new();
        tiles_of(&sq.poly, 0.0, &mut |x, z| {
            if inside(&sq.poly, x + 0.5, z + 0.5) {
                tiles.push((x, z));
            }
            false
        });
        for (x, z) in tiles {
            ground.take_tile(x, z);
        }
    }
    let mut centre = Centre {
        area,
        poly: vec![],
        square: square
            .as_ref()
            .map(|s| s.poly.iter().map(|&[x, z]| [r2(x), r2(z)]).collect()),
        road: best.road as f64,
        s0,
        s1,
        band: BAND,
        at: square.as_ref().map(|s| CentreAt {
            s: s.s,
            w: s.w,
            d: s.d,
            side: s.side as i8,
            front,
        }),
    };
    for band in BANDS {
        centre.poly = outline(roads, &centre, band, band);
        centre.band = band;
        if !self_crossing(&centre.poly) {
            break;
        }
    }
    Some(centre)
}

/// Centre `c` made the densest: its outline narrowed to its high street, either side on its own, until its open land is
/// built over `DENSEST` times as densely as the rest of its area's box (`taken`, `polys`); else the nearest it comes.
pub fn narrow_centre(
    roads: &[RoadPlan],
    c: &mut Centre,
    w: usize,
    d: usize,
    taken: &[u8],
    box_: &Rect,
    polys: &[Vec<Pt>],
) {
    let mut ratio = density_ratio(w, d, taken, box_, polys);
    let mut best_poly = c.poly.clone();
    let mut best_r = ratio(&c.poly);
    let mut best_width = 2.0 * c.band;
    if best_r >= DENSEST {
        return;
    }
    let mut bands: Vec<f64> = BANDS.into_iter().filter(|&b| b <= c.band).collect();
    bands.push(KERB_BAND);
    for &left in &bands {
        for &right in &bands {
            if left == c.band && right == c.band {
                continue;
            }
            let poly = outline(roads, c, left, right);
            if self_crossing(&poly) {
                continue;
            }
            let r = ratio(&poly);
            let better = if r >= DENSEST {
                best_r < DENSEST || left + right > best_width
            } else {
                r > best_r
            };
            if better {
                (best_poly, best_r, best_width) = (poly, r, left + right);
            }
        }
    }
    c.poly = best_poly;
}

/// `centre_density`'s centre against the rest of the box, for one outline after another over the same land.
fn density_ratio<'a>(
    w: usize,
    d: usize,
    taken: &'a [u8],
    box_: &'a Rect,
    polys: &[Vec<Pt>],
) -> impl FnMut(&[Pt]) -> f64 + 'a {
    let in_box = move |x: usize, z: usize| {
        let (x, z) = (x as f64, z as f64);
        x >= box_.x && z >= box_.z && x < box_.x + box_.w && z < box_.z + box_.d
    };
    let mut open = 0.0;
    for (x, z) in box_tiles(box_, w, d) {
        if taken[z * w + x] == 0 {
            open += 1.0;
        }
    }
    let mut built: Vec<usize> = Vec::new();
    let mut seen = vec![0u8; w * d];
    for poly in polys {
        fill_poly(poly, w, d, &mut |i| {
            if seen[i] != 0 || taken[i] != 0 || !in_box(i % w, i / w) {
                return;
            }
            seen[i] = 1;
            built.push(i);
        });
    }
    let mut mark = vec![0i32; w * d];
    let mut stamp = 0;
    move |centre: &[Pt]| {
        stamp += 1;
        let mut open_in = 0.0;
        fill_poly(centre, w, d, &mut |i| {
            mark[i] = stamp;
            if taken[i] == 0 && in_box(i % w, i / w) {
                open_in += 1.0;
            }
        });
        let built_in = built.iter().filter(|&&i| mark[i] == stamp).count() as f64;
        let inside = built_in / f64::max(1.0, open_in);
        let rest = (built.len() as f64 - built_in) / f64::max(1.0, open - open_in);
        inside / f64::max(1e-6, rest)
    }
}

/// The tiles of `box_` on a `w` × `d` grid.
fn box_tiles(box_: &Rect, w: usize, d: usize) -> impl Iterator<Item = (usize, usize)> {
    let (x0, x1) = (
        f64::max(0.0, box_.x) as usize,
        f64::max(0.0, f64::min(w as f64, box_.x + box_.w)) as usize,
    );
    let (z0, z1) = (
        f64::max(0.0, box_.z) as usize,
        f64::max(0.0, f64::min(d as f64, box_.z + box_.d)) as usize,
    );
    (z0..z1).flat_map(move |z| (x0..x1).map(move |x| (x, z)))
}

/// Centre `c` of a town of `w` × `d` made the densest (`narrow_centre`) over its land as laid: roads (but trails),
/// water, greens, its square and lots (each rectangle, and whether it is a building's) against the rest of its area's box.
#[allow(clippy::too_many_arguments)]
pub fn densest_centre(
    c: &mut Centre,
    roads: &[RoadPlan],
    w: usize,
    d: usize,
    water: Option<&[u8]>,
    greens: &[Vec<Pt>],
    lots: &[(Rect, bool)],
    box_: &Rect,
) {
    let kept: Vec<RoadPlan> = roads
        .iter()
        .filter(|r| r.kind != Some(RoadKind::Trail))
        .cloned()
        .collect();
    let mut taken = road_mask(&kept, w, d, 0.0);
    if let Some(water) = water {
        for (t, m) in taken.iter_mut().zip(water) {
            if *m != 0 {
                *t = 1;
            }
        }
    }
    for g in greens {
        fill_poly(g, w, d, &mut |i| taken[i] = 1);
    }
    // (Its square kept open, as a green is: never built on.)
    if let Some(square) = &c.square {
        fill_poly(square, w, d, &mut |i| taken[i] = 1);
    }
    let mut built: Vec<Vec<Pt>> = Vec::new();
    for (r, building) in lots {
        if *building {
            built.push(rect_poly(r));
        } else {
            for (x, z) in box_tiles(r, w, d) {
                taken[z * w + x] = 1;
            }
        }
    }
    narrow_centre(roads, c, w, d, &taken, box_, &built);
}

/// A centre's outline `band` m either side of its high street (`right` m on its right), out round its square: counter-clockwise.
pub fn outline(roads: &[RoadPlan], c: &Centre, band: f64, right: f64) -> Vec<Pt> {
    let pts = &roads[c.road as usize].points;
    let ls = lengths(pts);
    let (s0, s1) = (c.s0, c.s1);
    let mut lefts: Vec<Pt> = Vec::new();
    let mut rights: Vec<Pt> = Vec::new();
    let steps = ((s1 - s0) / 4.0).ceil();
    let mut k = 0.0;
    while k <= steps {
        let s = s0 + ((s1 - s0) * k) / steps;
        let q = point_at(pts, s, &ls);
        let n = left_of(q.t);
        // (Out round the square, on its side.)
        let near =
            c.at.as_ref()
                .is_some_and(|a| (s - a.s).abs() <= a.w / 2.0 + 2.0);
        let round = c.at.as_ref().map_or(0.0, |a| a.front + a.d + 4.0);
        let side = c.at.as_ref().map(|a| a.side);
        lefts.push(add(
            q.p,
            n,
            if near && side == Some(1) {
                f64::max(band, round)
            } else {
                band
            },
        ));
        rights.push(add(
            q.p,
            n,
            -(if near && side == Some(-1) {
                f64::max(right, round)
            } else {
                right
            }),
        ));
        k += 1.0;
    }
    rights.reverse();
    let mut poly: Vec<Pt> = lefts
        .into_iter()
        .chain(rights)
        .map(|[x, z]| [r2(x), r2(z)])
        .collect();
    ccw(&mut poly);
    poly
}

/// How built over a main town's centre is against the rest of its box (`centre_density`).
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct Density {
    pub centre: f64,
    pub rest: f64,
    pub open: [f64; 2],
    pub built: [f64; 2],
    pub per: Vec<f64>,
}

/// How built over a main town's centre is against the rest of its box: of each one's open land (`taken`: road, lot,
/// green or water tiles), the share under a building (`polys`); `per`: each building's tiles towards the rest of the box.
pub fn centre_density(
    w: usize,
    d: usize,
    taken: &[u8],
    box_: &Rect,
    centre: &[Pt],
    polys: &[Vec<Pt>],
) -> Density {
    let mut in_c = vec![0u8; w * d];
    fill_poly(centre, w, d, &mut |i| in_c[i] = 1);
    let mut open = [0.0, 0.0];
    for (x, z) in box_tiles(box_, w, d) {
        if taken[z * w + x] == 0 {
            open[if in_c[z * w + x] != 0 { 0 } else { 1 }] += 1.0;
        }
    }
    let mut built = [0.0, 0.0];
    let mut seen = vec![0u8; w * d];
    let per = polys
        .iter()
        .map(|poly| {
            let mut rest = 0.0;
            fill_poly(poly, w, d, &mut |i| {
                let (x, z) = ((i % w) as f64, (i / w) as f64);
                if seen[i] != 0
                    || taken[i] != 0
                    || x < box_.x
                    || z < box_.z
                    || x >= box_.x + box_.w
                    || z >= box_.z + box_.d
                {
                    return;
                }
                seen[i] = 1;
                built[if in_c[i] != 0 { 0 } else { 1 }] += 1.0;
                if in_c[i] == 0 {
                    rest += 1.0;
                }
            });
            rest
        })
        .collect();
    Density {
        centre: built[0] / f64::max(1.0, open[0]),
        rest: built[1] / f64::max(1.0, open[1]),
        open,
        built,
        per,
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::world::tests::same;
    use serde_json::Value;

    pub(crate) fn goldens() -> Value {
        serde_json::from_str(include_str!("../goldens/centre.json")).unwrap()
    }
    pub(crate) fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }
    /// The goldens' hash of a mask: `mask.reduce((n, v, i) => (n * 31 + v * (i + 1)) % 1000000007, 7)`.
    pub(crate) fn mask_hash(mask: &[u8]) -> f64 {
        mask.iter().enumerate().fold(7.0, |n, (i, &v)| {
            (n * 31.0 + v as f64 * (i as f64 + 1.0)) % 1000000007.0
        })
    }

    /// No TS test covers `centre.ts`: three towns' centres (`choose_centre`, the ground it takes, `densest_centre`,
    /// `centre_density`, `outline`) against `goldens/centre.json` (`goldens/g02.ts`).
    #[test]
    fn centres_match_the_goldens() {
        for c in goldens().as_array().unwrap() {
            let (w, d) = (
                c["box"]["w"].as_u64().unwrap() as usize,
                c["box"]["d"].as_u64().unwrap() as usize,
            );
            let roads: Vec<RoadPlan> = from(&c["roads"]);
            let greens: Vec<Vec<Pt>> = from(&c["greens"]);
            let mut ground = Ground::new(w, d, &roads, &greens);
            let steep = |x: f64, z: f64| (x * 7.0 + z * 3.0) % 50.0 < 4.0;
            let all: Vec<usize> = (0..roads.len()).collect();
            let got = choose_centre(&roads, &all, from(&c["middle"]), &mut ground, 0.0, &steep);
            same(&format!("centre {}", c["seed"]), &got, &c["centre"]);
            assert_eq!(mask_hash(&ground.mask()), c["maskTaken"].as_f64().unwrap());
            let centre = got.unwrap();
            let lots: Vec<(Rect, bool)> = c["lots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|l| (from(&l["rect"]), l["built"].as_bool().unwrap()))
                .collect();
            let area = Rect {
                x: 0.0,
                z: 0.0,
                w: w as f64,
                d: d as f64,
                look: None,
            };
            let mut dense = centre.clone();
            densest_centre(&mut dense, &roads, w, d, None, &greens, &lots, &area);
            same("densest", &dense.poly, &c["densest"]);
            let taken = road_mask(&roads, w, d, 0.0);
            let built: Vec<Vec<Pt>> = lots
                .iter()
                .filter(|l| l.1)
                .map(|l| rect_poly(&l.0))
                .collect();
            same(
                "density",
                &centre_density(w, d, &taken, &area, &centre.poly, &built),
                &c["density"],
            );
            same(
                "outline",
                &outline(&roads, &centre, 18.0, 6.0),
                &c["outline"],
            );
            same(
                "crossing",
                &[
                    self_crossing(&[[0.0, 0.0], [10.0, 10.0], [10.0, 0.0], [0.0, 10.0]]),
                    self_crossing(&[[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]]),
                ],
                &c["crossing"],
            );
        }
    }
}
