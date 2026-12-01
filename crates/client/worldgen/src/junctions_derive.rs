//! The junctions of `roads` as the simulation joins them up, for tests (`web/tests/fixtures/junctions.ts` `deriveJunctions`).

use crate::junctions::*;
use crate::roads_basics::*;
use crate::roads_query::nearest;
use client_base::protocol_town::{RoadEnd, RoadPlan};

use client_base::protocol_town::RoadKind;
use client_base::protocol_world::JunctionArmInfo;
use std::collections::HashMap;

const BOX_LEAST: f64 = 6.0;
const BOX_MOST: f64 = 14.0;
const ARMS_APART: f64 = 4.6;
const ARM_LOOK: f64 = 5.0;
const SAME_JUNCTION: f64 = 1.5;
const LIT_ARMS: usize = 4;
const LIT_MAIN_ARMS: usize = 3;
const ZEBRA_APART: f64 = 40.0;
const ZEBRA_SQUEEZE: f64 = 1.5;
const OPPOSITE: f64 = -0.866;

fn drivable(r: &RoadPlan) -> bool {
    r.kind != Some(RoadKind::Trail) && r.points.len() >= 2
}
fn ring(r: &RoadPlan) -> bool {
    r.ends[0] == RoadEnd::Loop
}
fn passes(a: &RoadPlan, i: usize, b: &RoadPlan, j: usize) -> bool {
    let has = |r: &RoadPlan, k: usize| {
        r.crosses
            .as_ref()
            .is_some_and(|c| c.iter().any(|c| c.road == k as f64))
    };
    has(a, j) || has(b, i)
}
fn bounds_of(pts: &[Pt]) -> [f64; 4] {
    let mut b = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    for &[x, z] in pts {
        if x < b[0] {
            b[0] = x;
        }
        if x > b[2] {
            b[2] = x;
        }
        if z < b[1] {
            b[1] = z;
        }
        if z > b[3] {
            b[3] = z;
        }
    }
    b
}
fn box_near([x0, z0, x1, z1]: [f64; 4], p: Pt, m: f64) -> bool {
    p[0] > x0 - m && p[0] < x1 + m && p[1] > z0 - m && p[1] < z1 + m
}
fn box_reach(i: usize, all: &[Pt]) -> f64 {
    let a = all[i];
    let mut r = BOX_LEAST;
    for (k, b) in all.iter().enumerate() {
        if k == i {
            continue;
        }
        let cos = a[0] * b[0] + a[1] * b[1];
        if cos > 0.0 {
            r = r.max(ARMS_APART / 1e-3_f64.max(0.0_f64.max(1.0 - cos * cos).sqrt()));
        }
    }
    BOX_MOST.min(r)
}
fn cross(a0: Pt, a1: Pt, b0: Pt, b1: Pt) -> Option<[f64; 2]> {
    let (ux, uz, vx, vz) = (a1[0] - a0[0], a1[1] - a0[1], b1[0] - b0[0], b1[1] - b0[1]);
    let d = ux * vz - uz * vx;
    if d.abs() < 1e-9 {
        return None;
    }
    let (wx, wz) = (b0[0] - a0[0], b0[1] - a0[1]);
    let t = (wx * vz - wz * vx) / d;
    let s = (wx * uz - wz * ux) / d;
    ((0.0..1.0).contains(&t) && (0.0..1.0).contains(&s)).then_some([t, s])
}

struct Touch {
    p: Pt,
    on: [(usize, f64); 2],
}

fn crossings(roads: &[RoadPlan], lens: &[Vec<f64>]) -> Vec<Touch> {
    const CELL: f64 = 8.0;
    // (A JS Map: walked in insertion order.)
    let mut keys: Vec<f64> = Vec::new();
    let mut cells: HashMap<i64, Vec<(usize, usize)>> = HashMap::new();
    for (i, r) in roads.iter().enumerate() {
        if !drivable(r) {
            continue;
        }
        for k in 0..r.points.len() - 1 {
            let ([ax, az], [bx, bz]) = (r.points[k], r.points[k + 1]);
            let mut cz = (az.min(bz) / CELL).floor();
            while cz <= (az.max(bz) / CELL).floor() {
                let mut cx = (ax.min(bx) / CELL).floor();
                while cx <= (ax.max(bx) / CELL).floor() {
                    let key = cx * 65536.0 + cz;
                    cells
                        .entry(key as i64)
                        .or_insert_with(|| {
                            keys.push(key);
                            Vec::new()
                        })
                        .push((i, k));
                    cx += 1.0;
                }
                cz += 1.0;
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for key in keys {
        let list = &cells[&(key as i64)];
        for u in 0..list.len() {
            for v in u + 1..list.len() {
                let ((i, k), (j, l)) = (list[u], list[v]);
                if i == j || passes(&roads[i], i, &roads[j], j) {
                    continue;
                }
                let key = if i < j { (i, k, j, l) } else { (j, l, i, k) };
                if !seen.insert(key) {
                    continue;
                }
                let (a0, a1, b0, b1) = (
                    roads[i].points[k],
                    roads[i].points[k + 1],
                    roads[j].points[l],
                    roads[j].points[l + 1],
                );
                let Some(hit) = cross(a0, a1, b0, b1) else {
                    continue;
                };
                let sa = lens[i][k] + (lens[i][k + 1] - lens[i][k]) * hit[0];
                let sb = lens[j][l] + (lens[j][l + 1] - lens[j][l]) * hit[1];
                let snap = roads[i].width.max(roads[j].width) / 2.0 + 1.0;
                let inside = |r: usize, s: f64| {
                    ring(&roads[r]) || (s >= snap && s <= lens[r][lens[r].len() - 1] - snap)
                };
                if !inside(i, sa) || !inside(j, sb) {
                    continue;
                }
                out.push(Touch {
                    p: [
                        a0[0] + (a1[0] - a0[0]) * hit[0],
                        a0[1] + (a1[1] - a0[1]) * hit[0],
                    ],
                    on: [(i, sa), (j, sb)],
                });
            }
        }
    }
    out
}

struct Way {
    road: usize,
    dir: Pt,
    k: f64,
    s: f64,
}
struct Found {
    x: f64,
    z: f64,
    roundabout: bool,
    lit: bool,
    ways: Vec<Way>,
}
#[derive(Clone, Copy, PartialEq)]
enum Near {
    Far,
    Lit,
    Before,
    After,
}

/// An avenue counts as a street: a main road with sidewalks.
fn kind(roads: &[RoadPlan], road: usize) -> RoadKind {
    match roads[road].kind {
        Some(RoadKind::Avenue) | None => RoadKind::Street,
        Some(k) => k,
    }
}

pub fn derive_junctions(roads: &[RoadPlan]) -> Vec<Junction> {
    let lens: Vec<Vec<f64>> = roads.iter().map(|r| lengths(&r.points)).collect();
    let bounds: Vec<[f64; 4]> = roads.iter().map(|r| bounds_of(&r.points)).collect();
    let mut touches: Vec<Touch> = Vec::new();
    for (i, r) in roads.iter().enumerate() {
        if !drivable(r) || ring(r) {
            continue;
        }
        for e in [0, 1] {
            if r.ends[e] == RoadEnd::Merge {
                continue;
            }
            let p = if e == 0 {
                r.points[0]
            } else {
                r.points[r.points.len() - 1]
            };
            let se = if e == 0 {
                0.0
            } else {
                lens[i][lens[i].len() - 1]
            };
            for (q, o) in roads.iter().enumerate() {
                if q == i || !drivable(o) || passes(r, i, o, q) {
                    continue;
                }
                let snap = o.width.max(r.width) / 2.0 + 1.0;
                if !box_near(bounds[q], p, snap) {
                    continue;
                }
                let n = nearest(&o.points, p[0], p[1], Some(&lens[q]));
                if n.dist > snap {
                    continue;
                }
                let len = lens[q][lens[q].len() - 1];
                let s = n.s;
                let sq = if !ring(o) && s < snap {
                    0.0
                } else if !ring(o) && s > len - snap {
                    len
                } else {
                    s
                };
                touches.push(Touch {
                    p: point_at(&o.points, sq, &lens[q]).p,
                    on: [(i, se), (q, sq)],
                });
            }
        }
    }
    touches.extend(crossings(roads, &lens));
    let mut groups: Vec<Vec<Touch>> = Vec::new();
    for t in touches {
        match groups.iter_mut().find(|g| {
            g.iter()
                .any(|u| (u.p[0] - t.p[0]).hypot(u.p[1] - t.p[1]) < SAME_JUNCTION)
        }) {
            Some(g) => g.push(t),
            None => groups.push(vec![t]),
        }
    }
    let mut found: Vec<Found> = Vec::new();
    for g in &groups {
        let x = g.iter().fold(0.0, |n, t| n + t.p[0]) / g.len() as f64;
        let z = g.iter().fold(0.0, |n, t| n + t.p[1]) / g.len() as f64;
        let mut along: Vec<(usize, Vec<f64>)> = Vec::new();
        for t in g {
            for &(road, s) in &t.on {
                match along.iter_mut().find(|a| a.0 == road) {
                    Some(a) => a.1.push(s),
                    None => along.push((road, vec![s])),
                }
            }
        }
        let mut ways: Vec<Way> = Vec::new();
        for (road, ss) in &along {
            let (road, r) = (*road, &roads[*road]);
            let s = ss.iter().fold(0.0, |n, v| n + v) / ss.len() as f64;
            let len = lens[road][lens[road].len() - 1];
            for k in [1.0, -1.0] {
                let mut at = s + k * ARM_LOOK;
                if ring(r) {
                    at = ((at % len) + len) % len;
                } else if at < 0.0 || at > len {
                    if (s - if k > 0.0 { len } else { 0.0 }).abs() < 0.5 {
                        continue;
                    }
                    at = at.clamp(0.0, len);
                }
                let q = point_at(&r.points, at, &lens[road]).p;
                let l = (q[0] - x).hypot(q[1] - z);
                if l < 0.5 {
                    continue;
                }
                let dir: Pt = [(q[0] - x) / l, (q[1] - z) / l];
                if ways
                    .iter()
                    .any(|w| w.dir[0] * dir[0] + w.dir[1] * dir[1] > 0.995)
                {
                    continue;
                }
                ways.push(Way { road, dir, k, s });
            }
        }
        if ways.len() < 3 {
            continue;
        }
        let roundabout = ways.iter().any(|w| {
            roads[w.road]
                .island
                .as_deref()
                .is_some_and(|i| !i.is_empty())
        });
        ways.sort_by(|a, b| {
            (a.dir[1].atan2(a.dir[0]) - b.dir[1].atan2(b.dir[0]))
                .partial_cmp(&0.0)
                .unwrap()
        });
        let streets = ways
            .iter()
            .filter(|w| kind(roads, w.road) == RoadKind::Street)
            .count();
        let country = if streets > 0 {
            ways.iter()
                .filter(|w| kind(roads, w.road) == RoadKind::Country)
                .count()
        } else {
            0
        };
        let all_country = ways
            .iter()
            .all(|w| kind(roads, w.road) == RoadKind::Country);
        let lit = roundabout
            || (ways.len() >= LIT_ARMS && !all_country)
            || streets + country >= LIT_MAIN_ARMS;
        found.push(Found {
            x,
            z,
            roundabout,
            lit,
            ways,
        });
    }
    let next = |j: usize, road: usize, s: f64, k: f64| -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64)> = None;
        for (i, o) in found.iter().enumerate() {
            if i == j {
                continue;
            }
            for w in &o.ways {
                if w.road != road {
                    continue;
                }
                let d = (w.s - s) * k;
                if d > 0.5 && best.is_none_or(|b| d < b.1) {
                    best = Some((i, d));
                }
            }
        }
        best
    };
    let mut out = Vec::new();
    let mut light = 0.0;
    for (j, f) in found.iter().enumerate() {
        let (ways, lit, roundabout) = (&f.ways, f.lit, f.roundabout);
        let dirs: Vec<Pt> = ways.iter().map(|w| w.dir).collect();
        let reach: Vec<f64> = (0..ways.len()).map(|i| box_reach(i, &dirs)).collect();
        let round = |d: Pt| d[0].atan2(d[1]);
        let across = |wi: usize| {
            let w = &ways[wi];
            ways.iter().enumerate().any(|(oi, o)| {
                oi != wi
                    && kind(roads, o.road) == RoadKind::Street
                    && o.dir[0] * w.dir[0] + o.dir[1] * w.dir[1] < OPPOSITE
                    && round(o.dir) < round(w.dir)
            })
        };
        let near: Vec<(Near, f64)> = ways
            .iter()
            .map(|w| {
                if lit || kind(roads, w.road) != RoadKind::Street {
                    return (Near::Far, f64::INFINITY);
                }
                match next(j, w.road, w.s, w.k) {
                    Some((nj, d)) if d <= ZEBRA_APART => (
                        if found[nj].lit {
                            Near::Lit
                        } else if w.k < 0.0 {
                            Near::Before
                        } else {
                            Near::After
                        },
                        d,
                    ),
                    _ => (Near::Far, f64::INFINITY),
                }
            })
            .collect();
        let shared = near.iter().any(|n| n.0 == Near::Lit || n.0 == Near::Before);
        let mut order: Vec<usize> = (0..ways.len()).collect();
        order.sort_by(|&a, &b| {
            (round(ways[a].dir) - round(ways[b].dir))
                .partial_cmp(&0.0)
                .unwrap()
        });
        let fits = |i: usize| reach[i] + CROSSWALK + STOP_PAST <= near[i].1 / 2.0 + ZEBRA_SQUEEZE;
        let mut toward = order
            .iter()
            .copied()
            .find(|&i| near[i].0 == Near::After && fits(i));
        if toward.is_none() && near.iter().any(|n| n.0 == Near::After) {
            toward = order
                .iter()
                .copied()
                .find(|&i| kind(roads, ways[i].road) == RoadKind::Street && near[i].0 == Near::Far);
        }
        let street = |i: usize| !shared && toward.map_or(!across(i), |t| t == i);
        let zebra = |i: usize| {
            !roundabout
                && match kind(roads, ways[i].road) {
                    RoadKind::Street => lit || street(i),
                    RoadKind::Lane => lit,
                    _ => false,
                }
        };
        let arms = ways
            .iter()
            .enumerate()
            .map(|(i, w)| {
                let walk_from = reach[i];
                let l = if lit && !roundabout {
                    light += 1.0;
                    Some(light - 1.0)
                } else {
                    None
                };
                JunctionArmInfo {
                    road: w.road as f64,
                    dir: w.dir,
                    width: carriageway(&roads[w.road]),
                    walk_from,
                    walk_to: walk_from + CROSSWALK,
                    stop: walk_from + CROSSWALK + STOP_PAST,
                    crosswalk: Some(zebra(i)),
                    light: l,
                }
            })
            .collect();
        out.push(Junction {
            x: f.x,
            z: f.z,
            roundabout: roundabout.then_some(true),
            arms,
        });
    }
    out
}

pub fn plans_of(roads: &[RoadPlan]) -> Vec<JunctionPlan> {
    plan_junctions(&derive_junctions(roads), roads)
}
