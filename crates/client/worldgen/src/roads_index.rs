//! The road index and bridge spans: a port of web/src/game/roads.ts:905-1049,1177-1254 (W0-028).

use std::cell::OnceCell;
use std::collections::HashMap;

use client_base::pmath;

use crate::roads_basics::{Pt, RoadPlan, lengths, point_at};
use crate::roads_query::nearest as nearest_pt;

/// How far (m) past a road nobody walks along (`walkerBlocked`) the ground is kept from those on foot: its barrier's or its kerb's.
pub const WALK_OFF_EDGE: f64 = 1.0;

/// Grid cells (m) roads' segments are filed under, for `RoadIndex`'s questions.
const CELL: f64 = 8.0;

/// One segment filed in the index: its road, its first point, the arc length there.
#[derive(Clone, Copy)]
struct Seg {
    road: usize,
    k: usize,
    s: f64,
}

/// One road found by `RoadIndex::around`: how far, the arc length there and the way it runs there (a unit direction).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Around {
    pub dist: f64,
    pub s: f64,
    pub t: Pt,
}

/// The road nearest a point (`RoadIndex::nearest`): how far its middle is, the arc length there and which side (+1: its left).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NearestRoad {
    pub road: usize,
    pub dist: f64,
    pub s: f64,
    pub side: i8,
}

/// The roads, for questions about points near them: how far a road's middle is, whether a point is
/// on a road, the road nearest it. Each road's segments are filed by grid cell, so a question looks
/// only at those nearby. (One per set of roads: `roadIndex`.)
#[derive(Clone)]
pub struct RoadIndex<'a> {
    cells: HashMap<i64, Vec<usize>>,
    /// Per segment (in `cells`): its road, its first point, the arc length there.
    segs: Vec<Seg>,
    /// Each road's arc lengths, worked out when first asked (`along`).
    lens: Vec<OnceCell<Vec<f64>>>,
    widest: f64,
    pub roads: &'a [RoadPlan],
}

impl<'a> RoadIndex<'a> {
    pub fn new(roads: &'a [RoadPlan]) -> Self {
        let widest = roads
            .iter()
            .fold(0.0_f64, |m, r| if r.width > m { r.width } else { m });
        let mut cells: HashMap<i64, Vec<usize>> = HashMap::new();
        let mut segs: Vec<Seg> = Vec::new();
        for (road, r) in roads.iter().enumerate() {
            let mut s = 0.0;
            for k in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[k], r.points[k + 1]);
                segs.push(Seg { road, k, s });
                let id = segs.len() - 1;
                let (z0, z1) = (
                    (az.min(bz) / CELL).floor() as i64,
                    (az.max(bz) / CELL).floor() as i64,
                );
                let (x0, x1) = (
                    (ax.min(bx) / CELL).floor() as i64,
                    (ax.max(bx) / CELL).floor() as i64,
                );
                for cz in z0..=z1 {
                    for cx in x0..=x1 {
                        cells.entry(cx * 65536 + cz).or_default().push(id);
                    }
                }
                s += pmath::hypot(bx - ax, bz - az);
            }
        }
        RoadIndex {
            cells,
            segs,
            lens: roads.iter().map(|_| OnceCell::new()).collect(),
            widest,
            roads,
        }
    }

    /// Calls `f` with each segment filed within `r` m of (x, z), until it returns true (then true).
    /// A segment in several cells comes more than once: harmless for a nearest or an any.
    fn near(&self, x: f64, z: f64, r: f64, mut f: impl FnMut(usize) -> bool) -> bool {
        let (z0, z1) = (
            ((z - r) / CELL).floor() as i64,
            ((z + r) / CELL).floor() as i64,
        );
        let (x0, x1) = (
            ((x - r) / CELL).floor() as i64,
            ((x + r) / CELL).floor() as i64,
        );
        for cz in z0..=z1 {
            for cx in x0..=x1 {
                if let Some(list) = self.cells.get(&(cx * 65536 + cz)) {
                    for &id in list {
                        if f(id) {
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// The roads with a segment filed within `r` m of (x, z), in their order: every road whose middle passes within `r` m of it, and maybe a few more.
    pub fn roads_near(&self, x: f64, z: f64, r: f64) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        self.near(x, z, r, |id| {
            out.push(self.segs[id].road);
            false
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Distance from (x, z) to segment `id`, the arc length there and the side (+1: the road's left).
    fn measure(&self, id: usize, x: f64, z: f64) -> (f64, f64, i8) {
        let Seg { road, k, s } = self.segs[id];
        let (a, b) = (self.roads[road].points[k], self.roads[road].points[k + 1]);
        let (dist, t, l) = to_segment(a, b, x, z);
        // Left of the way along: (dx, dz) turned a quarter, as `leftOf`.
        (
            dist,
            s + t * l,
            if (x - a[0]) * (b[1] - a[1]) - (z - a[1]) * (b[0] - a[0]) >= 0.0 {
                1
            } else {
                -1
            },
        )
    }

    /// Distance from road `i`'s middle, if it's within `within` m (else Infinity). `within` default: half its width and 2 m.
    pub fn distance(&self, i: usize, x: f64, z: f64, within: Option<f64>) -> f64 {
        let within = within.unwrap_or(self.roads[i].width / 2.0 + 2.0);
        let mut best = f64::INFINITY;
        self.near(x, z, within, |id| {
            if self.segs[id].road == i {
                best = best.min(self.measure(id, x, z).0);
            }
            false
        });
        if best <= within { best } else { f64::INFINITY }
    }

    /// Arc length along road `i` nearest (x, z), however far.
    pub fn along(&self, i: usize, x: f64, z: f64) -> f64 {
        let pts = &self.roads[i].points;
        let ls = self.lens[i].get_or_init(|| lengths(pts));
        nearest_pt(pts, x, z, Some(ls)).s
    }

    /// Whether (x, z) is on a road other than `skip` (within its width and `margin`).
    pub fn on_road(&self, x: f64, z: f64, margin: f64, skip: Option<usize>) -> bool {
        self.near(x, z, self.widest / 2.0 + margin, |id| {
            let road = self.segs[id].road;
            Some(road) != skip && self.measure(id, x, z).0 < self.roads[road].width / 2.0 + margin
        })
    }

    /// Each road whose middle passes within `within` m of (x, z): how far, the arc length there and the way it runs there (a unit direction). In the order the roads were first found (a `Map`'s).
    pub fn around(&self, x: f64, z: f64, within: f64) -> Vec<(usize, Around)> {
        let mut out: Vec<(usize, Around)> = Vec::new();
        self.near(x, z, within, |id| {
            let (dist, s, _) = self.measure(id, x, z);
            let Seg { road, k, .. } = self.segs[id];
            let had = out.iter().position(|(r, _)| *r == road);
            if dist > within || had.is_some_and(|h| out[h].1.dist <= dist) {
                return false;
            }
            let ([ax, az], [bx, bz]) = (self.roads[road].points[k], self.roads[road].points[k + 1]);
            let h = pmath::hypot(bx - ax, bz - az);
            let l = if h == 0.0 { 1.0 } else { h };
            let found = Around {
                dist,
                s,
                t: [(bx - ax) / l, (bz - az) / l],
            };
            match had {
                Some(h) => out[h].1 = found,
                None => out.push((road, found)),
            }
            false
        });
        out
    }

    /// The road nearest (x, z) within `within` m (default 64), how far its middle is, the arc length there and which side (+1: its left).
    pub fn nearest(&self, x: f64, z: f64, within: Option<f64>) -> Option<NearestRoad> {
        let within = within.unwrap_or(64.0);
        let mut best: Option<NearestRoad> = None;
        self.near(x, z, within, |id| {
            let (dist, s, side) = self.measure(id, x, z);
            if dist <= within && best.is_none_or(|b| dist < b.dist) {
                best = Some(NearestRoad {
                    road: self.segs[id].road,
                    dist,
                    s,
                    side,
                });
            }
            false
        });
        best
    }
}

/// How far (x, z) is from the segment `a` to `b`, how far along it (0..1) its nearest point is, and its length (1 if none): as `RoadIndex` measures a road.
fn to_segment([ax, az]: Pt, [bx, bz]: Pt, x: f64, z: f64) -> (f64, f64, f64) {
    let (dx, dz) = (bx - ax, bz - az);
    let h = pmath::hypot(dx, dz);
    let l = if h == 0.0 { 1.0 } else { h };
    let t = (((x - ax) * dx + (z - az) * dz) / (l * l)).clamp(0.0, 1.0);
    (pmath::hypot(x - (ax + dx * t), z - (az + dz * t)), t, l)
}

/// How far (x, z) is from `road`'s middle, as `RoadIndex` measures it (`nearest`), however far.
pub fn road_distance(road: &RoadPlan, x: f64, z: f64) -> f64 {
    let mut best = f64::INFINITY;
    for k in 0..road.points.len().saturating_sub(1) {
        best = best.min(to_segment(road.points[k], road.points[k + 1], x, z).0);
    }
    best
}

/// A set of roads' `RoadIndex`. (The TS builds it once per set in a `WeakMap`; here the caller keeps it.)
pub fn road_index(roads: &[RoadPlan]) -> RoadIndex<'_> {
    RoadIndex::new(roads)
}

/// A road's decks over water (arc lengths, m, from where each begins to where it ends, in order along it, kept within
/// the road, a centimetre long at least): its own bridge's (`RoadPlan.bridge`, a road that is a bridge or a causeway)
/// and the bridges the land's brushes made on it (`RoadPlan.bridges`).
pub fn bridge_spans(road: &RoadPlan) -> Vec<[f64; 2]> {
    let listed = road.bridges.as_deref().unwrap_or(&[]);
    if road.points.len() < 2 || (road.bridge.is_none() && listed.is_empty()) {
        return Vec::new();
    }
    let mut all: Vec<[f64; 2]> = road.bridge.into_iter().collect();
    all.extend_from_slice(listed);
    spans_within(road, &all)
}

/// A road's overpasses (`RoadPlan.raised`: decks over the land, over the roads it `crosses`), as `bridgeSpans` gives its
/// decks over water: arc lengths (m), in order along it, kept within the road, a centimetre long at least.
pub fn raised_spans(road: &RoadPlan) -> Vec<[f64; 2]> {
    match road.raised.as_deref() {
        Some(raised) if road.points.len() >= 2 && !raised.is_empty() => spans_within(road, raised),
        _ => Vec::new(),
    }
}

/// Every deck of a road, over water or over the land (`bridgeSpans` and `raisedSpans`), in order along it.
pub fn deck_spans(road: &RoadPlan) -> Vec<[f64; 2]> {
    if road.raised.as_deref().is_none_or(|r| r.is_empty()) {
        return bridge_spans(road);
    }
    let mut all = bridge_spans(road);
    all.extend(raised_spans(road));
    all.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    all
}

/// Whether arc length `s` lies within one of `spans` (`[s0, s1]`), or within `margin` m of one.
pub fn in_spans(spans: &[[f64; 2]], s: f64, margin: f64) -> bool {
    spans
        .iter()
        .any(|&[s0, s1]| s >= s0 - margin && s <= s1 + margin)
}

/// Spans (`[s0, s1]`) in order along a road, those closer than `gap` m made one.
pub fn merge_spans(spans: &[[f64; 2]], gap: f64) -> Vec<[f64; 2]> {
    let mut sorted = spans.to_vec();
    sorted.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    let mut out: Vec<[f64; 2]> = Vec::new();
    for [a, b] in sorted {
        match out.last_mut() {
            Some(last) if a - last[1] < gap => last[1] = last[1].max(b),
            _ => out.push([a, b]),
        }
    }
    out
}

/// Whether roads `a` and `b` pass over or under each other rather than meeting: either says so in its `crosses`.
pub fn passes_over(roads: &[RoadPlan], a: usize, b: usize) -> bool {
    let has = |r: &RoadPlan, other: usize| {
        r.crosses
            .as_ref()
            .is_some_and(|cs| cs.iter().any(|c| c.road == other as f64))
    };
    has(&roads[a], b) || has(&roads[b], a)
}

fn spans_within(road: &RoadPlan, spans: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let ls = lengths(&road.points);
    let total = ls[ls.len() - 1];
    let mut out: Vec<[f64; 2]> = Vec::new();
    for span in spans {
        let s0 = 0.0_f64.max(total.min(span[0].min(span[1])));
        let s1 = 0.0_f64.max(total.min(span[0].max(span[1])));
        if s1 - s0 >= 0.01 {
            out.push([s0, s1]);
        }
    }
    out.sort_by(|a, b| a[0].partial_cmp(&b[0]).unwrap_or(std::cmp::Ordering::Equal));
    out
}

/// The stretch of `road` between arc lengths `s0` and `s1` (m), as points along its middle.
pub fn stretch_of(road: &RoadPlan, s0: f64, s1: f64) -> Vec<Pt> {
    let pts = &road.points;
    let ls = lengths(pts);
    let mut out: Vec<Pt> = vec![point_at(pts, s0, &ls).p];
    for i in 1..pts.len().saturating_sub(1) {
        if ls[i] > s0 && ls[i] < s1 {
            out.push([pts[i][0], pts[i][1]]);
        }
    }
    out.push(point_at(pts, s1, &ls).p);
    out
}

/// `roads` (kept from a list by their old indices, `from`) with what each says it passes over or under (`crosses`)
/// numbered as they now are, those of roads gone left out.
pub fn with_crosses(roads: Vec<RoadPlan>, from: &[usize]) -> Vec<RoadPlan> {
    if !roads.iter().any(|r| r.crosses.is_some()) {
        return roads;
    }
    let mut now: HashMap<usize, usize> = HashMap::new();
    for (i, &old) in from.iter().enumerate() {
        now.insert(old, i);
    }
    let lookup = |road: f64| -> Option<usize> {
        if road >= 0.0 && road.fract() == 0.0 {
            now.get(&(road as usize)).copied()
        } else {
            None
        }
    };
    roads
        .into_iter()
        .map(|r| {
            let Some(old) = r.crosses.as_ref() else {
                return r;
            };
            let crosses: Vec<_> = old
                .iter()
                .filter_map(|c| {
                    lookup(c.road).map(|n| client_base::protocol_town::RoadCrossing {
                        road: n as f64,
                        ..c.clone()
                    })
                })
                .collect();
            if crosses.len() == old.len() && crosses.iter().zip(old).all(|(c, o)| c.road == o.road)
            {
                return r;
            }
            let mut r = r;
            r.crosses = if crosses.is_empty() {
                None
            } else {
                Some(crosses)
            };
            r
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roads_basics::RoadEnd;
    use client_base::protocol_town::RoadCrossing;

    fn plan(points: Vec<Pt>, width: f64) -> RoadPlan {
        serde_json::from_value(
            serde_json::json!({ "points": points, "width": width, "ends": ["out", "out"] }),
        )
        .unwrap()
    }

    fn line(x0: f64, z0: f64, x1: f64, z1: f64, n: usize) -> Vec<Pt> {
        (0..=n)
            .map(|i| {
                [
                    x0 + (x1 - x0) * i as f64 / n as f64,
                    z0 + (z1 - z0) * i as f64 / n as f64,
                ]
            })
            .collect()
    }

    #[test]
    fn index_questions() {
        // roads.test.ts: a road along x at z = 50 and a lane off it to the south.
        let road = plan(line(0.0, 50.0, 100.0, 50.0, 100), 7.0);
        let mut lane = plan(line(50.0, 53.0, 50.0, 90.0, 40), 6.0);
        lane.ends = [RoadEnd::Join, RoadEnd::Dead];
        let roads = [road, lane];
        let index = road_index(&roads);
        assert!((index.distance(0, 30.0, 52.0, None) - 2.0).abs() < 1e-9);
        assert_eq!(index.distance(0, 30.0, 60.0, None), f64::INFINITY);
        assert!(index.on_road(30.0, 52.0, 0.0, None));
        assert!(!index.on_road(30.0, 52.0, 0.0, Some(0)));
        assert!(!index.on_road(30.0, 70.0, 0.0, Some(1)));
        let n = index.nearest(30.0, 46.0, None).unwrap();
        assert_eq!((n.road, n.side), (0, 1)); // Bun: side 1 (the left of +x is smaller z)
        assert!((n.dist - 4.0).abs() < 1e-9 && (n.s - 30.0).abs() < 1e-9);
        assert_eq!(index.roads_near(50.0, 70.0, 2.0), vec![1]);
        assert!((index.along(0, 20.0, 99.0) - 20.0).abs() < 1e-9);
        let around = index.around(50.0, 55.0, 6.0);
        assert_eq!(
            around.iter().map(|(r, _)| *r).collect::<Vec<_>>(),
            vec![0, 1]
        );
        assert!((road_distance(&roads[0], 30.0, 40.0) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn spans() {
        // builtSurface.test.ts: two bridges, each its own deck; the road's end clips a span.
        let mut r = plan(line(0.0, 0.0, 130.0, 0.0, 130), 7.0);
        r.bridge = Some([66.0, 88.0]);
        r.bridges = Some(vec![[100.0, 110.0], [10.0, 5.0]]);
        assert_eq!(
            bridge_spans(&r),
            vec![[5.0, 10.0], [66.0, 88.0], [100.0, 110.0]]
        );
        r.bridge = None;
        r.bridges = Some(vec![[120.0, 200.0]]);
        assert_eq!(bridge_spans(&r), vec![[120.0, 130.0]]);
        assert_eq!(deck_spans(&r), vec![[120.0, 130.0]]);
        r.raised = Some(vec![[20.0, 30.0]]);
        assert_eq!(deck_spans(&r), vec![[20.0, 30.0], [120.0, 130.0]]);
        assert_eq!(raised_spans(&r), vec![[20.0, 30.0]]);
        assert!(in_spans(&[[20.0, 30.0]], 31.0, 2.0) && !in_spans(&[[20.0, 30.0]], 33.0, 2.0));
        assert_eq!(
            merge_spans(&[[10.0, 20.0], [0.0, 5.0], [6.0, 8.0]], 2.0),
            vec![[0.0, 8.0], [10.0, 20.0]]
        );
        assert_eq!(
            stretch_of(&r, 2.5, 4.5),
            vec![[2.5, 0.0], [3.0, 0.0], [4.0, 0.0], [4.5, 0.0]]
        );
    }

    #[test]
    fn crosses() {
        let mut a = plan(line(0.0, 0.0, 10.0, 0.0, 2), 7.0);
        let b = plan(line(0.0, 5.0, 10.0, 5.0, 2), 7.0);
        a.crosses = Some(vec![
            RoadCrossing { road: 2.0, s: 4.0 },
            RoadCrossing { road: 1.0, s: 6.0 },
        ]);
        let roads = vec![a.clone(), b.clone()];
        assert!(passes_over(&roads, 0, 1) && passes_over(&roads, 1, 0));
        // Old roads 0 and 1 kept as 0 and 1: the crossing of old road 2 is gone.
        let kept = with_crosses(roads.clone(), &[0, 1]);
        assert_eq!(
            kept[0].crosses,
            Some(vec![RoadCrossing { road: 1.0, s: 6.0 }])
        );
        // Renumbered: old 1 is now 0.
        let moved = with_crosses(vec![a, b], &[1, 0]);
        assert_eq!(
            moved[0].crosses,
            Some(vec![RoadCrossing { road: 0.0, s: 6.0 }])
        );
    }

    // not ported: roads.test.ts / junctions.test.ts / overpass.test.ts cases use Kerb, roadMeshes, JunctionCuts or the hierarchy fixture (other units).
}
