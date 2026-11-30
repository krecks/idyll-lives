//! Bridges over the water a world's land has (its wet mask: 1 m tiles, row-major over the world): a port of
//! web/src/game/bridges.ts (G-04). Where a line crosses the water, whether it may be bridged there, and the road split
//! so the crossing is a straight `country` road with one deck span, its deck kept dry for walkers. A street drawn over
//! the water (`cross_water`) is let off more: a longer deck, a straight through the water's middle turned squarer,
//! its deck carried on over a river's dip (`grown_deck`).
//!
//! The generator's bridge limits and `deckOf` are macro.ts's (G-07): until it lands they live here (`BRIDGE_IN`,
//! `BRIDGE_SPAN`, `deck_of`; `DECK_PAST` and `deck_tiles` are `land_edit.rs`'s copies). "Another road" in `bridgeable`
//! is one whose points are not the line itself: the TS asks `r.points === points`, here the same slice in memory.

use client_base::js;
use client_base::pmath;
use client_base::protocol_town::RoadKind;

use crate::built_surface::BRIDGE_CLEAR;
use crate::country_router::ROAD_WIDTH;
use crate::land::{LAND_CELL, Land, NONE, height_at};
pub use crate::land_edit::deck_tiles;
use crate::roads::{RoadEnd, RoadPlan, bends, connector, lengths, nearest, point_at, round2};
use crate::roads_basics::Pt;
use crate::town_types::Rect;

/// The generator's bridge limits (`macro.ts`): how far before the bank a bridge runs straight, how far past the water
/// its deck reaches, its longest deck (m).
pub const BRIDGE_IN: f64 = 12.0;
pub const DECK_PAST: f64 = 2.0;
pub const BRIDGE_SPAN: f64 = 45.0;
/// The longest deck of a street the player draws over the water (m).
pub const DRAWN_SPAN: f64 = 70.0;
const TURN_MOST: f64 = 50.0;
const TURN_STEP: f64 = 10.0;
const DIP: f64 = 3.0;
const APPROACH_KEEP: f64 = BRIDGE_IN - DECK_PAST;
const ONTO: f64 = 6.0;
const SLAB: f64 = 0.6;
const BEND_MOST: f64 = 4.0;
const SAME_WATER: f64 = 2.0;
const SHORTEST_PIECE: f64 = 6.0;
const LEAD: f64 = 16.0;
const STEP: f64 = 0.25;
const GROW_ON: f64 = 8.0;
const GROW_ROUNDS: usize = 4;

fn unit(x: f64, z: f64) -> Pt {
    let l = pmath::hypot(x, z);
    let l = if l == 0.0 { 1.0 } else { l };
    [x / l, z / l]
}

fn near(p: Pt, q: Pt) -> bool {
    pmath::hypot(p[0] - q[0], p[1] - q[1]) < 0.05
}

/// Whether the tile under (x, z) is wet; off the world is dry.
fn wet_at(wet: &[u8], w: f64, d: f64, x: f64, z: f64) -> bool {
    if x < 0.0 || z < 0.0 || x >= w || z >= d {
        return false;
    }
    wet[(z.floor() * w + x.floor()) as usize] == 1
}

/// Where along `points` (arc lengths, m) it runs over the water of `wet` (`w` × `d` tiles).
pub fn wet_spans(points: &[Pt], wet: &[u8], w: f64, d: f64) -> Vec<[f64; 2]> {
    let mut out = Vec::new();
    let (mut from, mut last) = (-1.0, -1.0);
    let mut s0 = 0.0;
    for i in 0..points.len().saturating_sub(1) {
        let (a, b) = (points[i], points[i + 1]);
        let l = pmath::hypot(b[0] - a[0], b[1] - a[1]);
        let n = f64::max(1.0, (l / STEP).ceil()) as usize;
        for k in (if i == 0 { 0 } else { 1 })..=n {
            let f = k as f64 / n as f64;
            let s = s0 + l * f;
            if !wet_at(
                wet,
                w,
                d,
                a[0] + (b[0] - a[0]) * f,
                a[1] + (b[1] - a[1]) * f,
            ) {
                continue;
            }
            if from >= 0.0 && s - last > SAME_WATER {
                out.push([round2(from), round2(last)]);
                from = -1.0;
            }
            if from < 0.0 {
                from = s;
            }
            last = s;
        }
        s0 += l;
    }
    if from >= 0.0 {
        out.push([round2(from), round2(last)]);
    }
    out
}

/// The stretch of a line `l` m long a bridge over `span` would straighten (arc lengths).
pub fn bridge_stretch(l: f64, span: [f64; 2]) -> [f64; 2] {
    let (mut a, mut b) = (
        f64::max(0.0, span[0] - BRIDGE_IN),
        f64::min(l, span[1] + BRIDGE_IN),
    );
    if a < SHORTEST_PIECE {
        a = 0.0;
    }
    if l - b < SHORTEST_PIECE {
        b = l;
    }
    [a, b]
}

/// The points of `pts` between arc lengths `a` and `b`, with the points at `a` and `b` themselves.
fn between(pts: &[Pt], a: f64, b: f64, ls: &[f64]) -> Vec<Pt> {
    let mut out = vec![point_at(pts, a, ls).p];
    out.extend(
        (0..pts.len())
            .filter(|&i| ls[i] > a + 0.01 && ls[i] < b - 0.01)
            .map(|i| pts[i]),
    );
    out.push(point_at(pts, b, ls).p);
    out
}

fn off_rect(r: &Rect, x: f64, z: f64) -> f64 {
    pmath::hypot(
        (r.x - x).max(0.0).max(x - r.x - r.w),
        (r.z - z).max(0.0).max(z - r.z - r.d),
    )
}

/// How far `p` is from the segment `a`–`b`, and how far along it (0..1) the nearest point is.
fn to_segment(p: Pt, a: Pt, b: Pt) -> (f64, f64) {
    let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dz * dz;
    let l2 = if l2 == 0.0 { 1.0 } else { l2 };
    let f = (((p[0] - a[0]) * dx + (p[1] - a[1]) * dz) / l2).clamp(0.0, 1.0);
    (pmath::hypot(p[0] - a[0] - dx * f, p[1] - a[1] - dz * f), f)
}

/// Why the stretch `span` of `points` may not be bridged (too long, a bend, a junction or a lot on it, among `roads`
/// and `plots`); None: it may be. (TS defaults: `most` `BRIDGE_SPAN`, `bend` 4.)
pub fn bridgeable(
    points: &[Pt],
    span: [f64; 2],
    roads: &[RoadPlan],
    plots: &[Rect],
    most: f64,
    bend: f64,
) -> Option<String> {
    let ls = lengths(points);
    let l = ls[ls.len() - 1];
    let across = span[1] - span[0];
    if across + 2.0 * DECK_PAST > most {
        return Some(format!(
            "the water is {} m across here, and a bridge spans {} m of water at most",
            js::number_to_string(js::round(across)),
            js::number_to_string(most - 2.0 * DECK_PAST)
        ));
    }
    let [a, b] = bridge_stretch(l, span);
    let stretch = between(points, a, b, &ls);
    let (pa, pb) = (stretch[0], stretch[stretch.len() - 1]);
    let off = stretch
        .iter()
        .map(|&p| to_segment(p, pa, pb).0)
        .fold(f64::NEG_INFINITY, f64::max);
    if off > bend {
        return Some(format!(
            "it bends where it crosses the water ({} m off straight), and a bridge runs straight",
            js::number_to_string(js::round(off))
        ));
    }
    blocked_on(points, &stretch, a, b, l, roads, plots)
}

/// Why `stretch` (of the line `points`, from `a` to `b` m along it, `l` m long) may not be a bridge's: another road
/// meeting it (not where the line itself begins or ends), or a lot within a metre of a bridge's width of it.
fn blocked_on(
    points: &[Pt],
    stretch: &[Pt],
    a: f64,
    b: f64,
    l: f64,
    roads: &[RoadPlan],
    plots: &[Rect],
) -> Option<String> {
    let half = ROAD_WIDTH / 2.0;
    let fold = |k: usize, most: bool| {
        stretch.iter().map(|p| p[k]).fold(
            if most {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            },
            if most { f64::max } else { f64::min },
        )
    };
    let bx = [fold(0, false), fold(1, false), fold(0, true), fold(1, true)];
    let sl = lengths(stretch);
    for r in roads {
        if std::ptr::eq(r.points.as_ptr(), points.as_ptr()) && r.points.len() == points.len() {
            continue;
        }
        let reach = r.width / 2.0 + half + 1.0;
        for &q in &r.points {
            if q[0] < bx[0] - reach
                || q[0] > bx[2] + reach
                || q[1] < bx[1] - reach
                || q[1] > bx[3] + reach
            {
                continue;
            }
            // The nearest point of the stretch, and how far along the line it is.
            let (mut best, mut s) = (f64::INFINITY, 0.0);
            for i in 0..stretch.len().saturating_sub(1) {
                let (dd, f) = to_segment(q, stretch[i], stretch[i + 1]);
                if dd < best {
                    (best, s) = (dd, a + sl[i] + (sl[i + 1] - sl[i]) * f);
                }
            }
            if best >= reach {
                continue;
            }
            // (Where the line begins or ends on a road: that is its own join, not one on the bridge.)
            if (a == 0.0 && s < reach) || (b == l && s > l - reach) {
                continue;
            }
            return Some(format!(
                "{} meets it where it would be a bridge",
                r.name.as_deref().unwrap_or("a road")
            ));
        }
    }
    for p in plots {
        if p.x > bx[2] + half + 1.0
            || p.x + p.w < bx[0] - half - 1.0
            || p.z > bx[3] + half + 1.0
            || p.z + p.d < bx[1] - half - 1.0
        {
            continue;
        }
        for i in 0..stretch.len().saturating_sub(1) {
            let (u, v) = (stretch[i], stretch[i + 1]);
            let n = f64::max(1.0, pmath::hypot(v[0] - u[0], v[1] - u[1]).ceil());
            let mut k = 0.0;
            while k <= n {
                if off_rect(
                    p,
                    u[0] + ((v[0] - u[0]) * k) / n,
                    u[1] + ((v[1] - u[1]) * k) / n,
                ) < half + 1.0
                {
                    return Some("a lot stands where the bridge would be".into());
                }
                k += 1.0;
            }
        }
    }
    None
}

/// A polyline with points every metre or so from `a` to `b`.
fn straight(a: Pt, b: Pt) -> Vec<Pt> {
    let n = f64::max(1.0, pmath::hypot(b[0] - a[0], b[1] - a[1]).ceil()) as usize;
    (0..=n)
        .map(|k| {
            [
                a[0] + ((b[0] - a[0]) * k as f64) / n as f64,
                a[1] + ((b[1] - a[1]) * k as f64) / n as f64,
            ]
        })
        .collect()
}

fn rounded(pts: &[Pt]) -> Vec<Pt> {
    pts.iter().map(|&[x, z]| [round2(x), round2(z)]).collect()
}

/// Where a bridge over a line's crossing is laid (see the TS's `BridgeFit`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BridgeFit {
    pub a: f64,
    pub b: f64,
    pub pa: Pt,
    pub pb: Pt,
    pub lead: [f64; 2],
    #[serde(default)]
    pub deck: Option<[f64; 2]>,
    #[serde(default)]
    pub chord: bool,
}

/// The fit a bridge over `span` of `points` has made straight where it is (as the generator's are).
pub fn chord_of(points: &[Pt], span: [f64; 2], ls: &[f64]) -> BridgeFit {
    let [a, b] = bridge_stretch(ls[ls.len() - 1], span);
    BridgeFit {
        a,
        b,
        pa: point_at(points, a, ls).p,
        pb: point_at(points, b, ls).p,
        lead: [LEAD, LEAD],
        deck: None,
        chord: true,
    }
}

/// The road `points` made with a bridge as `fit` lays it: before, the bridge's straight, after; and the turns.
struct Pieces {
    before: Option<Vec<Pt>>,
    bridge: Vec<Pt>,
    after: Option<Vec<Pt>>,
    turns: [Vec<Pt>; 2],
}

fn pieces_of(points: &[Pt], fit: &BridgeFit, ls: &[f64]) -> Pieces {
    let l = ls[ls.len() - 1];
    let (a, b, pa, pb) = (fit.a, fit.b, fit.pa, fit.pb);
    let u = unit(pb[0] - pa[0], pb[1] - pa[1]);
    let (mut before, mut after) = (None, None);
    let mut turns: [Vec<Pt>; 2] = [vec![], vec![]];
    if a > 0.0 {
        // Onto the bridge: the road as it was up to its lead before it, then turning to run straight onto it.
        let lead = f64::min(fit.lead[0], a * 0.5);
        let from = point_at(points, a - lead, ls);
        turns[0] = rounded(&connector(from.p, from.t, pa, u));
        let head = between(points, 0.0, a - lead, ls);
        let mut v = rounded(&head[..head.len() - 1]);
        v.extend(turns[0].iter().copied());
        before = Some(v);
    }
    if b < l {
        let lead = f64::min(fit.lead[1], (l - b) * 0.5);
        let to = point_at(points, b + lead, ls);
        turns[1] = rounded(&connector(pb, u, to.p, to.t));
        let mut v = turns[1].clone();
        v.extend(rounded(&between(points, b + lead, l, ls)[1..]));
        after = Some(v);
    }
    Pieces {
        before,
        bridge: rounded(&straight(pa, pb)),
        after,
        turns,
    }
}

/// Whether the 1 m tile under (x, z) is wet, as `deck_of` reads it: clamped into the world.
fn deck_wet(wet: &[u8], w: f64, d: f64, [x, z]: Pt) -> bool {
    wet[((d - 1.0).min(z.floor().max(0.0)) * w + (w - 1.0).min(x.floor().max(0.0))) as usize] == 1
}

/// A bridge's deck along `points` as `deck_of` finds it over `wet`, without drying anything; [0, 0] over no water.
pub fn deck_span_of(points: &[Pt], wet: &[u8], w: f64, d: f64, ls: &[f64]) -> [f64; 2] {
    let l = ls[ls.len() - 1];
    let Some(first) = points.iter().position(|&p| deck_wet(wet, w, d, p)) else {
        return [0.0, 0.0];
    };
    let last = (first..points.len())
        .rev()
        .find(|&i| deck_wet(wet, w, d, points[i]))
        .unwrap_or(first);
    [
        round2(f64::max(0.0, ls[first] - DECK_PAST)),
        round2(f64::min(l, ls[last] + DECK_PAST)),
    ]
}

/// A bridge's or a causeway's deck (`RoadPlan.bridge`), its tiles cleared in `walk` (macro.ts's `deckOf`).
pub fn deck_of(road: &RoadPlan, water: &[u8], walk: &mut [u8], w: f64, d: f64) -> [f64; 2] {
    let span = deck_span_of(&road.points, water, w, d, &lengths(&road.points));
    if road.points.iter().any(|&p| deck_wet(water, w, d, p)) {
        deck_tiles(road, span, w, d, |tile| walk[tile] = 0);
    }
    span
}

/// The land's sample nearest (x, z).
fn sample_at(land: &Land, x: f64, z: f64) -> usize {
    let i = (land.cols - 1.0).min(js::round(x / LAND_CELL).max(0.0));
    let j = (land.rows - 1.0).min(js::round(z / LAND_CELL).max(0.0));
    (j * land.cols + i) as usize
}

fn wet_sample(land: &Land, k: usize) -> bool {
    land.wl[k] != NONE && land.wl[k] > land.h[k]
}

/// The land's height at (x, z) (m), its water's level where it is wet.
fn ground_at(land: &Land, x: f64, z: f64) -> f64 {
    let k = sample_at(land, x, z);
    if wet_sample(land, k) {
        land.wl[k] as f64 / 100.0
    } else {
        height_at(land, x, z)
    }
}

/// `deck` (along the bridge's straight `points`) reaching on over the dip its water lies in, then centred on its
/// water (see the TS's `grownDeck`); per end, whether it would have reached on past that.
pub fn grown_deck(
    points: &[Pt],
    deck: [f64; 2],
    land: &Land,
    most: f64,
    ls: &[f64],
) -> ([f64; 2], [bool; 2]) {
    let l = ls[ls.len() - 1];
    let at = |s: f64| {
        let p = point_at(points, s, ls).p;
        ground_at(land, p[0], p[1])
    };
    let (h0, h1) = (at(0.0), at(l));
    let dip = |s: f64| at(s) < h0 + ((h1 - h0) * s) / l - DIP;
    let (lo, hi) = (APPROACH_KEEP, l - APPROACH_KEEP);
    let [mut s0, mut s1] = deck;
    let mut short = [false, false];
    for e in [0usize, 1] {
        let step = if e == 1 { 1.0 } else { -1.0 };
        let room = |s: f64, s0: f64, s1: f64| {
            s >= lo && s <= hi && (if e == 1 { s - s0 } else { s1 - s }) <= most
        };
        let mut end = if e == 1 { s1 } else { s0 };
        let mut s = end + step;
        while room(s, s0, s1) && dip(s) {
            (end, s) = (s, s + step);
        }
        if end == (if e == 1 { s1 } else { s0 }) {
            short[e] = !room(s, s0, s1) && dip(s);
            continue;
        }
        // (Past the dip, onto the bank: as far as there is room.)
        let mut onto = end;
        let mut k = 1.0;
        while k <= ONTO && room(end + step * k, s0, s1) {
            onto = end + step * k;
            k += 1.0;
        }
        short[e] = !room(s, s0, s1) || onto != end + step * ONTO;
        if e == 1 {
            s1 = onto;
        } else {
            s0 = onto;
        }
    }
    // Centred on its water: the end reaching less far past it carried on over the low ground there.
    let past = [deck[0] - s0, s1 - deck[1]];
    let e = if past[0] < past[1] { 0 } else { 1 };
    let want = (past[1] - past[0]).abs().floor();
    if want >= 1.0 {
        let mut level = f64::NEG_INFINITY;
        let mut s = deck[0];
        while s <= deck[1] {
            let p = point_at(points, s, ls).p;
            let k = sample_at(land, p[0], p[1]);
            if wet_sample(land, k) {
                level = level.max(land.wl[k] as f64 / 100.0);
            }
            s += 1.0;
        }
        let under = level + BRIDGE_CLEAR - SLAB;
        let step = if e == 1 { 1.0 } else { -1.0 };
        let mut end = if e == 1 { s1 } else { s0 };
        let mut k = 0.0;
        while k < want {
            let s = end + step;
            // (NaN under: no further, as the TS's `!(a < b)`.)
            if at(s) >= under || at(s).is_nan() || under.is_nan() {
                break;
            }
            if s < lo || s > hi || (if e == 1 { s - s0 } else { s1 - s }) > most {
                short[e] = true;
                break;
            }
            end = s;
            k += 1.0;
        }
        if e == 1 {
            s1 = end;
        } else {
            s0 = end;
        }
    }
    ([round2(s0), round2(s1)], short)
}

/// What `cross_water` lays a bridge with: the water (the walkers' mask), the roads and lots a bridge keeps off, the
/// land (its dips), and the longest deck (m; TS default `DRAWN_SPAN`).
pub struct WaterWay<'a> {
    pub wet: &'a [u8],
    pub w: f64,
    pub d: f64,
    pub roads: &'a [RoadPlan],
    pub plots: &'a [Rect],
    pub land: Option<&'a Land>,
    pub most: f64,
}

fn turned(v: Pt, deg: f64) -> Pt {
    let (c, s) = (
        pmath::cos((deg * std::f64::consts::PI) / 180.0),
        pmath::sin((deg * std::f64::consts::PI) / 180.0),
    );
    [v[0] * c - v[1] * s, v[0] * s + v[1] * c]
}

/// The fits `cross_water` tries for a bridge over `span` of `points`, in order (see the TS's `bridgeFits`). (TS
/// default: `most` `DRAWN_SPAN`.)
pub fn bridge_fits(
    points: &[Pt],
    span: [f64; 2],
    wet: &[u8],
    w: f64,
    d: f64,
    land: Option<&Land>,
    most: f64,
) -> Vec<BridgeFit> {
    let ls = lengths(points);
    let l = ls[ls.len() - 1];
    let chord = chord_of(points, span, &ls);
    // `fit` with its deck (grown over the land's dip, its straight carried on by `longer` where the deck wants more).
    let with_deck = |fit: &BridgeFit,
                     longer: &dyn Fn(&BridgeFit, [f64; 2]) -> Option<BridgeFit>|
     -> BridgeFit {
        let mut f = fit.clone();
        let mut round = 0;
        loop {
            let pts = rounded(&straight(f.pa, f.pb));
            let bl = lengths(&pts);
            let deck = deck_span_of(&pts, wet, w, d, &bl);
            let Some(land) = land.filter(|_| deck[1] > deck[0]) else {
                return BridgeFit {
                    deck: Some(deck),
                    ..f
                };
            };
            let (grown, short) = grown_deck(&pts, deck, land, most, &bl);
            let more = [
                if short[0] { GROW_ON } else { 0.0 },
                if short[1] { GROW_ON } else { 0.0 },
            ];
            let next = if round < GROW_ROUNDS && (more[0] != 0.0 || more[1] != 0.0) {
                longer(&f, more)
            } else {
                None
            };
            match next {
                Some(nx) if !(near(nx.pa, f.pa) && near(nx.pb, f.pb)) => f = nx,
                _ => {
                    return BridgeFit {
                        deck: Some(grown),
                        ..f
                    };
                }
            }
            round += 1;
        }
    };
    let mut out = vec![with_deck(&chord, &|f, more| {
        // (An end within `SHORTEST_PIECE` m of the line's own goes to it, as `bridge_stretch` has it.)
        let mut a = if f.a > 0.0 {
            f64::max(0.0, f.a - more[0])
        } else {
            0.0
        };
        let mut b = if f.b < l {
            f64::min(l, f.b + more[1])
        } else {
            l
        };
        if a < SHORTEST_PIECE {
            a = 0.0;
        }
        if l - b < SHORTEST_PIECE {
            b = l;
        }
        Some(BridgeFit {
            a,
            b,
            pa: point_at(points, a, &ls).p,
            pb: point_at(points, b, &ls).p,
            ..f.clone()
        })
    })];
    // (Carried on over a dip: the chord as it was next, should the longer one not do.)
    if out[0].a != chord.a || out[0].b != chord.b {
        out.push(with_deck(&chord, &|_, _| None));
    }
    let mid = point_at(points, (span[0] + span[1]) / 2.0, &ls).p;
    if !wet_at(wet, w, d, mid[0], mid[1]) {
        return out;
    }
    let u0 = unit(chord.pb[0] - chord.pa[0], chord.pb[1] - chord.pa[1]);
    let mut turns = vec![0.0];
    let mut dg = TURN_STEP;
    while dg <= TURN_MOST {
        turns.push(dg);
        turns.push(-dg);
        dg += TURN_STEP;
    }
    for turn in turns {
        let u = turned(u0, turn);
        // The water along it either way from the middle, sandbanks no gap.
        let reach = |dir: f64| {
            let (mut t, mut last) = (0.0, 0.0);
            while t - last <= SAME_WATER && t <= most {
                t += STEP;
                if wet_at(wet, w, d, mid[0] + u[0] * t * dir, mid[1] + u[1] * t * dir) {
                    last = t;
                }
            }
            last
        };
        let (w0, w1) = (reach(-1.0), reach(1.0));
        if w0 + w1 + 2.0 * DECK_PAST > most {
            continue;
        }
        let fit_of = |e0: f64, e1: f64| -> Option<BridgeFit> {
            let pa: Pt = [mid[0] - u[0] * e0, mid[1] - u[1] * e0];
            let pb: Pt = [mid[0] + u[0] * e1, mid[1] + u[1] * e1];
            let (na, nb) = (
                nearest(points, pa[0], pa[1], Some(&ls)),
                nearest(points, pb[0], pb[1], Some(&ls)),
            );
            // (Its turns onto and off it longer the further it stands off the line.)
            let lead = [LEAD + 2.0 * na.dist, LEAD + 2.0 * nb.dist];
            if na.s - lead[0] < 1.0 || nb.s + lead[1] > l - 1.0 || nb.s - na.s < 1.0 {
                return None;
            }
            Some(BridgeFit {
                a: na.s,
                b: nb.s,
                pa,
                pb,
                lead,
                deck: None,
                chord: false,
            })
        };
        let Some(first) = fit_of(w0 + BRIDGE_IN, w1 + BRIDGE_IN) else {
            continue;
        };
        let fit = with_deck(&first, &|f, more| {
            let e0 = pmath::hypot(f.pa[0] - mid[0], f.pa[1] - mid[1]) + more[0];
            let e1 = pmath::hypot(f.pb[0] - mid[0], f.pb[1] - mid[1]) + more[1];
            fit_of(e0, e1)
        });
        if !out.iter().any(|o| near(o.pa, fit.pa) && near(o.pb, fit.pb)) {
            out.push(fit);
        }
    }
    out
}

/// What `cross_water` lays: the fit chosen, and the road it makes.
#[derive(Clone, Debug, PartialEq)]
pub struct Crossed {
    pub fit: BridgeFit,
    pub before: Option<Vec<Pt>>,
    pub bridge: Vec<Pt>,
    pub after: Option<Vec<Pt>>,
}

/// The bridge a drawn street (`points`, its `ends`) is laid over the crossing `span` with, or why it may not be (see
/// the TS's `crossWater`).
pub fn cross_water(
    points: &[Pt],
    ends: [RoadEnd; 2],
    span: [f64; 2],
    way: &WaterWay,
) -> Result<Crossed, String> {
    let (wet, w, d, roads, plots, most) = (way.wet, way.w, way.d, way.roads, way.plots, way.most);
    let ls = lengths(points);
    let l = ls[ls.len() - 1];
    let [a0, b0] = bridge_stretch(l, span);
    let fit_why = |fit: &BridgeFit, p: &Pieces| -> Option<String> {
        if fit.chord {
            if let Some(no) = bridgeable(points, span, roads, plots, most, BEND_MOST) {
                return Some(no);
            }
            // (Carried on over a dip: the rest of its stretch too.)
            if fit.a < a0 || fit.b > b0 {
                let more = blocked_on(
                    points,
                    &between(points, fit.a, fit.b, &ls),
                    fit.a,
                    fit.b,
                    l,
                    roads,
                    plots,
                );
                if more.is_some() {
                    return more;
                }
            }
        } else {
            // (The new road from where it leaves the line to where it comes back onto it.)
            let mut stretch = p.turns[0].clone();
            stretch.extend(p.bridge[1..p.bridge.len() - 1].iter().copied());
            stretch.extend(p.turns[1].iter().copied());
            if let Some(no) = blocked_on(
                points,
                &stretch,
                fit.a - fit.lead[0],
                fit.b + fit.lead[1],
                l,
                roads,
                plots,
            ) {
                return Some(no);
            }
        }
        if (fit.a == 0.0 && ends[0] != RoadEnd::Join) || (fit.b == l && ends[1] != RoadEnd::Join) {
            return Some("a bridge needs a road on at each end: carry it on past the water".into());
        }
        let deck = fit.deck.unwrap_or([0.0, 0.0]);
        if deck[1] <= deck[0] || deck[0].is_nan() || deck[1].is_nan() {
            return Some(
                "it only clips the edge of the water: draw it clear of the water, or on across it"
                    .into(),
            );
        }
        if deck[1] - deck[0] > most + 0.01 {
            return Some(format!(
                "its bridge would be {} m long ({} m at most)",
                js::number_to_string(js::round(deck[1] - deck[0])),
                js::number_to_string(most)
            ));
        }
        if p.turns
            .iter()
            .any(|t| t.len() > 1 && !wet_spans(t, wet, w, d).is_empty())
        {
            return Some("it runs over the water where it would not be a bridge".into());
        }
        if [&p.before, &p.after]
            .iter()
            .any(|pc| pc.as_ref().is_some_and(|pc| bends(pc).tight))
        {
            return Some("it would turn onto its bridge tighter than 9 m".into());
        }
        None
    };
    let mut first: Option<String> = None;
    for fit in bridge_fits(points, span, wet, w, d, way.land, most) {
        let p = pieces_of(points, &fit, &ls);
        match fit_why(&fit, &p) {
            None => {
                return Ok(Crossed {
                    fit,
                    before: p.before,
                    bridge: p.bridge,
                    after: p.after,
                });
            }
            Some(why) => {
                first.get_or_insert(why);
            }
        }
    }
    Err(first.unwrap_or_else(|| "it can not be bridged there".into()))
}

/// `roads` with road `road` bridged over `span` (see the TS's `withBridge`): the road before (at `road`), a straight
/// `country` bridge with its deck and the road after (at the end); and the walkers' mask with the deck dry.
#[allow(clippy::too_many_arguments)]
pub fn with_bridge(
    roads: &[RoadPlan],
    road: usize,
    span: [f64; 2],
    wet: &[u8],
    w: f64,
    d: f64,
    names: (Option<&str>, Option<&str>),
    fit: Option<&BridgeFit>,
) -> (Vec<RoadPlan>, Vec<u8>) {
    let r = &roads[road];
    let ls = lengths(&r.points);
    let f = fit
        .cloned()
        .unwrap_or_else(|| chord_of(&r.points, span, &ls));
    let p = pieces_of(&r.points, &f, &ls);
    let plain = RoadPlan {
        bridge: None,
        ..r.clone()
    };
    let before = p.before.map(|points| RoadPlan {
        points,
        ends: [r.ends[0], RoadEnd::Join],
        ..plain.clone()
    });
    let after = p.after.map(|points| RoadPlan {
        points,
        ends: [RoadEnd::Join, r.ends[1]],
        name: match names.1 {
            Some(n) if !n.is_empty() => Some(n.to_string()),
            _ => plain.name.clone(),
        },
        ..plain.clone()
    });
    let first_word = r
        .name
        .as_deref()
        .unwrap_or("The")
        .split(' ')
        .next()
        .unwrap_or("")
        .to_string();
    let mut bridge = RoadPlan {
        points: p.bridge,
        width: f64::max(ROAD_WIDTH, r.width),
        ends: [
            if before.is_some() {
                RoadEnd::Join
            } else {
                r.ends[0]
            },
            if after.is_some() {
                RoadEnd::Join
            } else {
                r.ends[1]
            },
        ],
        name: Some(
            names
                .0
                .map_or_else(|| format!("{first_word} Bridge"), str::to_string),
        ),
        lots: None,
        island: None,
        kind: Some(RoadKind::Country),
        area: None,
        bridge: None,
        bridges: None,
        oneway: None,
        raised: None,
        crosses: None,
    };
    let mut walk = wet.to_vec();
    match f.deck {
        Some(deck) => {
            bridge.bridge = Some(deck);
            if deck[1] > deck[0] {
                deck_tiles(&bridge, deck, w, d, |tile| walk[tile] = 0);
            }
        }
        None => bridge.bridge = Some(deck_of(&bridge, wet, &mut walk, w, d)),
    }
    let mut out: Vec<RoadPlan> = roads.to_vec();
    let has_before = before.is_some();
    out[road] = before.unwrap_or_else(|| bridge.clone());
    if has_before {
        out.push(bridge);
    }
    if let Some(after) = after {
        out.push(after);
    }
    (out, walk)
}

/// `walk` with the tiles under road `road`'s deck wet again where `water` (the water as it lies) is.
pub fn without_deck(
    road: &RoadPlan,
    walk: &[u8],
    water: &dyn Fn(f64, f64) -> bool,
    w: f64,
    d: f64,
) -> Vec<u8> {
    let mut out = walk.to_vec();
    if let Some(span) = road.bridge {
        deck_tiles(road, span, w, d, |tile| {
            if water((tile as f64 % w) + 0.5, (tile as f64 / w).floor() + 0.5) {
                out[tile] = 1;
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    //! web/tests/bridgeSpans.test.ts, the same cases and values.
    use super::*;
    use crate::land::blank_land;

    const W: f64 = 200.0;
    const D: f64 = 300.0;

    /// `toBeCloseTo(b, digits)`.
    fn close(a: f64, b: f64, digits: i32) -> bool {
        (a - b).abs() < 10f64.powi(-digits) / 2.0
    }
    /// A river across the world between z `z0` and `z1`, dry land either side (but the `gaps`).
    fn river(z0: usize, z1: usize, gaps: &[(usize, usize)]) -> Vec<u8> {
        let mut wet = vec![0u8; (W * D) as usize];
        for z in z0..z1 {
            if gaps.iter().any(|&(a, b)| z >= a && z < b) {
                continue;
            }
            for x in 0..W as usize {
                wet[z * W as usize + x] = 1;
            }
        }
        wet
    }
    fn line(x0: f64, z0: f64, x1: f64, z1: f64) -> Vec<Pt> {
        let n = f64::max(1.0, (x1 - x0).hypot(z1 - z0).ceil()) as usize;
        (0..=n)
            .map(|i| {
                [
                    x0 + ((x1 - x0) * i as f64) / n as f64,
                    z0 + ((z1 - z0) * i as f64) / n as f64,
                ]
            })
            .collect()
    }
    fn plan(
        points: Vec<Pt>,
        width: f64,
        ends: [RoadEnd; 2],
        kind: Option<RoadKind>,
        name: Option<&str>,
    ) -> RoadPlan {
        RoadPlan {
            points,
            width,
            ends,
            name: name.map(str::to_string),
            lots: None,
            island: None,
            kind,
            area: None,
            bridge: None,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        }
    }
    fn road(points: Vec<Pt>) -> RoadPlan {
        RoadPlan {
            area: Some(0.0),
            ..plan(
                points,
                7.0,
                [RoadEnd::Join, RoadEnd::Join],
                Some(RoadKind::Street),
                Some("Mill Lane"),
            )
        }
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
    fn way<'a>(wet: &'a [u8], land: Option<&'a Land>) -> WaterWay<'a> {
        WaterWay {
            wet,
            w: W,
            d: D,
            roads: &[],
            plots: &[],
            land,
            most: DRAWN_SPAN,
        }
    }
    fn len(pts: &[Pt]) -> f64 {
        let ls = lengths(pts);
        ls[ls.len() - 1]
    }
    fn bridgeable0(
        points: &[Pt],
        span: [f64; 2],
        roads: &[RoadPlan],
        plots: &[Rect],
    ) -> Option<String> {
        bridgeable(points, span, roads, plots, BRIDGE_SPAN, BEND_MOST)
    }

    #[test]
    fn where_a_line_goes_into_the_water_and_comes_out_along_it() {
        let spans = wet_spans(
            &line(100.0, 120.0, 100.0, 280.0),
            &river(200, 230, &[]),
            W,
            D,
        );
        assert_eq!(spans.len(), 1);
        assert!(close(spans[0][0], 80.0, 0));
        assert!(close(spans[0][1], 109.75, 1));
    }

    #[test]
    fn two_rivers_two_spans_a_sandbank_a_metre_wide_no_gap() {
        let mut wet = river(200, 230, &[]);
        for z in 60..70 {
            for x in 0..W as usize {
                wet[z * W as usize + x] = 1;
            }
        }
        assert_eq!(
            wet_spans(&line(100.0, 20.0, 100.0, 280.0), &wet, W, D).len(),
            2
        );
        assert_eq!(
            wet_spans(
                &line(100.0, 120.0, 100.0, 280.0),
                &river(200, 230, &[(214, 215)]),
                W,
                D
            )
            .len(),
            1
        );
    }

    #[test]
    fn none_off_the_world_or_on_dry_land() {
        assert!(
            wet_spans(
                &line(-50.0, 210.0, -10.0, 210.0),
                &river(200, 230, &[]),
                W,
                D
            )
            .is_empty()
        );
        assert!(wet_spans(&line(10.0, 10.0, 190.0, 10.0), &river(200, 230, &[]), W, D).is_empty());
    }

    fn across() -> Vec<Pt> {
        line(100.0, 120.0, 100.0, 280.0)
    }
    fn span_of(wet: &[u8]) -> [f64; 2] {
        wet_spans(&across(), wet, W, D)[0]
    }

    #[test]
    fn a_30_m_river_straight_across_may() {
        assert_eq!(
            bridgeable0(&across(), span_of(&river(200, 230, &[])), &[], &[]),
            None
        );
    }

    #[test]
    fn a_60_m_one_may_not_a_deck_is_45_m_at_most() {
        assert!(
            bridgeable0(&across(), span_of(&river(200, 260, &[])), &[], &[])
                .unwrap()
                .contains("the water is 60 m across")
        );
        // (41 m of water and its 2 m either side are the most.)
        assert_eq!(
            bridgeable0(
                &across(),
                span_of(&river(
                    200,
                    200 + (BRIDGE_SPAN - 2.0 * DECK_PAST) as usize,
                    &[]
                )),
                &[],
                &[]
            ),
            None
        );
    }

    #[test]
    fn a_road_meeting_it_there_or_a_lot_standing_there_may_not() {
        let span = span_of(&river(200, 230, &[]));
        let lane = plan(
            line(60.0, 195.0, 96.0, 195.0),
            7.0,
            [RoadEnd::Dead, RoadEnd::Join],
            None,
            Some("Kiln Lane"),
        );
        assert_eq!(
            bridgeable0(&across(), span, std::slice::from_ref(&lane), &[]).as_deref(),
            Some("Kiln Lane meets it where it would be a bridge")
        );
        // Further back than the straight approach: it may.
        let back = RoadPlan {
            points: line(60.0, 170.0, 96.0, 170.0),
            ..lane
        };
        assert_eq!(bridgeable0(&across(), span, &[back], &[]), None);
        assert_eq!(
            bridgeable0(&across(), span, &[], &[rect(102.0, 236.0, 14.0, 18.0)]).as_deref(),
            Some("a lot stands where the bridge would be")
        );
        // Its own points are not another road.
        let own = [road(across())];
        assert_eq!(bridgeable0(&own[0].points, span, &own, &[]), None);
    }

    fn bent() -> Vec<Pt> {
        let mut b = line(100.0, 120.0, 100.0, 205.0);
        b.extend(&line(100.0, 205.0, 120.0, 225.0)[1..]);
        b.extend(&line(120.0, 225.0, 120.0, 280.0)[1..]);
        b
    }

    #[test]
    fn a_bend_where_it_crosses_may_not() {
        let b = bent();
        assert!(
            bridgeable0(&b, wet_spans(&b, &river(200, 230, &[]), W, D)[0], &[], &[])
                .unwrap()
                .contains("it bends where it crosses the water")
        );
    }

    #[test]
    fn split_into_the_road_before_a_straight_country_bridge_with_its_deck_and_the_road_after() {
        let wet = river(200, 230, &[]);
        // Slightly aslant, to be made straight.
        let mut pts = line(100.0, 120.0, 101.0, 210.0);
        pts.extend(&line(101.0, 210.0, 100.0, 280.0)[1..]);
        let roads = [
            plan(
                line(0.0, 100.0, W, 100.0),
                7.0,
                [RoadEnd::Out, RoadEnd::Out],
                None,
                None,
            ),
            road(pts.clone()),
        ];
        let span = wet_spans(&pts, &wet, W, D)[0];
        let (out, walk) = with_bridge(
            &roads,
            1,
            span,
            &wet,
            W,
            D,
            (Some("Mill Bridge"), Some("Brook Lane")),
            None,
        );
        assert_eq!(out.len(), 4);
        let (before, bridge, after) = (&out[1], &out[2], &out[3]);
        assert_eq!(before.name.as_deref(), Some("Mill Lane"));
        assert_eq!(before.ends, [RoadEnd::Join, RoadEnd::Join]);
        assert_eq!(
            (bridge.kind, bridge.name.as_deref(), bridge.ends),
            (
                Some(RoadKind::Country),
                Some("Mill Bridge"),
                [RoadEnd::Join, RoadEnd::Join]
            )
        );
        assert_eq!(bridge.area, None);
        assert_eq!(
            (after.name.as_deref(), after.ends, after.kind, after.area),
            (
                Some("Brook Lane"),
                [RoadEnd::Join, RoadEnd::Join],
                Some(RoadKind::Street),
                Some(0.0)
            )
        );
        // Straight, from 12 m before the bank to 12 m after it, joined end to end.
        let (a, b) = (bridge.points[0], bridge.points[bridge.points.len() - 1]);
        for p in &bridge.points {
            assert!(
                ((p[0] - a[0]) * (b[1] - a[1]) - (p[1] - a[1]) * (b[0] - a[0])).abs()
                    / (b[0] - a[0]).hypot(b[1] - a[1])
                    < 0.02
            );
        }
        assert!(close(a[1], 200.0 - BRIDGE_IN, 0));
        assert!(close(b[1], 229.75 + BRIDGE_IN, 0));
        assert_eq!(before.points[before.points.len() - 1], a);
        assert_eq!(after.points[0], b);
        // Its deck: the water and 2 m either side.
        let [s0, s1] = bridge.bridge.unwrap();
        assert!(close(s0, BRIDGE_IN - DECK_PAST, 0));
        assert!(close(s1 - s0, 30.0 + 2.0 * DECK_PAST, 0));
        assert!(s1 <= len(&bridge.points));
        // Walked dry on the deck, wet beside it.
        assert_eq!(walk[215 * W as usize + 100], 0);
        assert_eq!(walk[215 * W as usize + 103], 0);
        assert_eq!(walk[215 * W as usize + 110], 1);
        assert_eq!(wet[215 * W as usize + 100], 1);
        // Taken away again, the water is back.
        let back = without_deck(bridge, &walk, &|_, z| (200.0..230.0).contains(&z), W, D);
        assert_eq!(back, wet);
    }

    #[test]
    fn a_road_beginning_by_the_bank_the_bridge_begins_it() {
        let wet = river(200, 230, &[]);
        let pts = line(100.0, 195.0, 100.0, 280.0);
        let (out, _) = with_bridge(
            &[road(pts.clone())],
            0,
            wet_spans(&pts, &wet, W, D)[0],
            &wet,
            W,
            D,
            (None, None),
            None,
        );
        assert_eq!(out.len(), 2);
        assert!(out[0].bridge.is_some());
        assert_eq!(out[0].points[0], [100.0, 195.0]);
        assert_eq!(out[0].name.as_deref(), Some("Mill Bridge"));
        assert_eq!(out[1].name.as_deref(), Some("Mill Lane"));
    }

    /// A river `w` m wide across the world, its banks at 45°.
    fn diagonal(z0: f64, w: f64) -> Vec<u8> {
        let mut wet = vec![0u8; (W * D) as usize];
        for z in 0..D as usize {
            for x in 0..W as usize {
                let dz = z as f64 - x as f64;
                if dz >= z0 && dz < z0 + w * std::f64::consts::SQRT_2 {
                    wet[z * W as usize + x] = 1;
                }
            }
        }
        wet
    }

    #[test]
    fn bridgeable_takes_a_longer_deck_and_a_looser_bend_when_asked() {
        let span = wet_spans(&across(), &river(200, 260, &[]), W, D)[0];
        assert!(
            bridgeable0(&across(), span, &[], &[])
                .unwrap()
                .contains("the water is 60 m across")
        );
        assert_eq!(
            bridgeable(&across(), span, &[], &[], DRAWN_SPAN, BEND_MOST),
            None
        );
        assert!(
            bridgeable(
                &across(),
                wet_spans(&across(), &river(200, 280, &[]), W, D)[0],
                &[],
                &[],
                DRAWN_SPAN,
                BEND_MOST
            )
            .unwrap()
            .contains(&format!(
                "spans {} m of water at most",
                DRAWN_SPAN - 2.0 * DECK_PAST
            ))
        );
        let b = bent();
        assert_eq!(
            bridgeable(
                &b,
                wet_spans(&b, &river(200, 230, &[]), W, D)[0],
                &[],
                &[],
                BRIDGE_SPAN,
                20.0
            ),
            None
        );
    }

    #[test]
    fn deck_span_of_finds_the_deck_deck_of_does_drying_nothing() {
        let wet = river(200, 230, &[]);
        for pts in [
            line(100.0, 188.0, 100.0, 242.0),
            line(90.0, 188.0, 112.0, 243.0),
            line(100.0, 250.0, 100.0, 300.0),
        ] {
            let r = road(pts.clone());
            let mut walk = wet.clone();
            assert_eq!(
                deck_span_of(&pts, &wet, W, D, &lengths(&pts)),
                deck_of(&r, &wet, &mut walk, W, D)
            );
        }
        let pts = line(100.0, 250.0, 100.0, 300.0);
        assert_eq!(deck_span_of(&pts, &wet, W, D, &lengths(&pts)), [0.0, 0.0]);
    }

    #[test]
    fn the_fits_tried_the_chord_first_then_through_the_middle_then_turned_either_way() {
        let wet = diagonal(100.0, 50.0);
        let pts = line(100.0, 60.0, 100.0, 340.0);
        let span = wet_spans(&pts, &wet, W, D)[0];
        let fits = bridge_fits(&pts, span, &wet, W, D, None, DRAWN_SPAN);
        let chord = chord_of(&pts, span, &lengths(&pts));
        assert_eq!(
            (
                fits[0].a,
                fits[0].b,
                fits[0].pa,
                fits[0].pb,
                fits[0].lead,
                fits[0].chord
            ),
            (
                chord.a,
                chord.b,
                chord.pa,
                chord.pb,
                chord.lead,
                chord.chord
            )
        );
        assert!(fits.len() > 5);
        for f in &fits[1..] {
            let deck = f.deck.unwrap();
            assert!(deck[1] > deck[0]);
            assert!(f.a > 0.0);
            assert!(f.b < len(&pts));
        }
        // (Turned squarer, the deck is shorter.)
        let shortest = fits
            .iter()
            .map(|f| f.deck.unwrap()[1] - f.deck.unwrap()[0])
            .fold(f64::INFINITY, f64::min);
        assert!(shortest < 60.0);
        assert!(fits[0].deck.unwrap()[1] - fits[0].deck.unwrap()[0] > DRAWN_SPAN);
    }

    #[test]
    fn a_crossing_too_long_at_its_slant_is_squared_one_too_wide_refused() {
        let pts = line(100.0, 60.0, 100.0, 340.0);
        let wet = diagonal(100.0, 50.0);
        let jj = [RoadEnd::Join, RoadEnd::Join];
        let crossed =
            cross_water(&pts, jj, wet_spans(&pts, &wet, W, D)[0], &way(&wet, None)).unwrap();
        let deck = crossed.fit.deck.unwrap();
        assert!(deck[1] - deck[0] <= DRAWN_SPAN);
        let (a, b) = (crossed.bridge[0], crossed.bridge[crossed.bridge.len() - 1]);
        assert!((b[0] - a[0]).atan2(b[1] - a[1]).abs() > 0.1);
        // (The road onto it and off it joined end to end, nothing of it over the water.)
        let (before, after) = (crossed.before.unwrap(), crossed.after.unwrap());
        assert_eq!(before[before.len() - 1], a);
        assert_eq!(after[0], b);
        assert!(wet_spans(&before, &wet, W, D).is_empty());
        assert!(wet_spans(&after, &wet, W, D).is_empty());
        let wide = river(100, 180, &[]);
        assert!(
            cross_water(&pts, jj, wet_spans(&pts, &wide, W, D)[0], &way(&wide, None))
                .unwrap_err()
                .contains("the water is 80 m across")
        );
        // (A straight drawn square across is the chord, as the generator's.)
        let r = river(200, 230, &[]);
        let square = cross_water(&pts, jj, wet_spans(&pts, &r, W, D)[0], &way(&r, None)).unwrap();
        let chord = chord_of(&pts, wet_spans(&pts, &r, W, D)[0], &lengths(&pts));
        assert_eq!(
            (
                square.fit.a,
                square.fit.b,
                square.fit.pa,
                square.fit.pb,
                square.fit.lead,
                square.fit.chord
            ),
            (chord.a, chord.b, chord.pa, chord.pb, chord.lead, true)
        );
    }

    /// A land 10 m up, falling to 4 m within 6 m of the water; the water at 3 m (z 200..230).
    fn shaped(h: impl Fn(f64) -> Option<i16>) -> Land {
        let mut land = blank_land(W, D, "drawn");
        for j in 0..land.rows as usize {
            for i in 0..land.cols as usize {
                let z = j as f64 * LAND_CELL;
                let k = j * land.cols as usize + i;
                match h(z) {
                    None => (land.h[k], land.wl[k]) = (100, 300),
                    Some(v) => land.h[k] = v,
                }
            }
        }
        land
    }

    #[test]
    fn over_a_dip_the_deck_reaches_on_to_where_the_land_is_within_3_m() {
        let wet = river(200, 230, &[]);
        let land = shaped(|z| {
            let off = if z < 200.0 {
                200.0 - z
            } else if z >= 230.0 {
                z - 229.0
            } else {
                0.0
            };
            if off == 0.0 {
                None
            } else {
                Some(if off <= 6.0 { 400 } else { 1000 })
            }
        });
        let pts = line(100.0, 120.0, 100.0, 280.0);
        let span = wet_spans(&pts, &wet, W, D)[0];
        let jj = [RoadEnd::Join, RoadEnd::Join];
        let flat = cross_water(&pts, jj, span, &way(&wet, None)).unwrap();
        let dipped = cross_water(&pts, jj, span, &way(&wet, Some(&land))).unwrap();
        let (f, d) = (flat.fit.deck.unwrap(), dipped.fit.deck.unwrap());
        assert!(close(f[1] - f[0], 33.0, 0));
        assert!(d[1] - d[0] > f[1] - f[0] + 6.0);
        // (Its straight still runs on 10 m before it either end.)
        assert!(d[0] >= BRIDGE_IN - DECK_PAST - 0.01);
        assert!(len(&dipped.bridge) - d[1] >= BRIDGE_IN - DECK_PAST - 0.01);
    }

    /// How far (m) the middle of a crossing's deck is from the middle of the water under it, along its bridge.
    fn off_centre(crossed: &Crossed, wet: &[u8]) -> f64 {
        let [w0, w1] = wet_spans(&crossed.bridge, wet, W, D)[0];
        let [d0, d1] = crossed.fit.deck.unwrap();
        ((d0 + d1) / 2.0 - (w0 + w1) / 2.0).abs()
    }

    #[test]
    fn a_river_under_a_hill_the_deck_centred_on_the_water() {
        let wet = river(200, 230, &[]);
        let land = shaped(|z| {
            if (200.0..230.0).contains(&z) {
                None
            } else if z < 200.0 {
                Some(340)
            } else {
                Some(js::round(325.0 + ((z - 236.0) / 4.0).clamp(0.0, 1.0) * 675.0) as i16)
            }
        });
        let pts = line(100.0, 120.0, 100.0, 280.0);
        let span = wet_spans(&pts, &wet, W, D)[0];
        let crossed = cross_water(
            &pts,
            [RoadEnd::Join, RoadEnd::Join],
            span,
            &way(&wet, Some(&land)),
        )
        .unwrap();
        let deck = crossed.fit.deck.unwrap();
        let z0 = crossed.bridge[0][1];
        assert!(z0 + deck[1] > 240.0);
        assert!(off_centre(&crossed, &wet) < 2.0);
        assert!(deck[1] - deck[0] <= DRAWN_SPAN);
    }

    #[test]
    fn on_flat_land_and_under_a_high_bank_the_deck_stays_where_the_water_is() {
        let wet = river(200, 230, &[]);
        let pts = line(100.0, 120.0, 100.0, 280.0);
        let span = wet_spans(&pts, &wet, W, D)[0];
        for north in [340, 700] {
            let land = shaped(|z| {
                if (200.0..230.0).contains(&z) {
                    None
                } else {
                    Some(if z < 200.0 { north } else { 340 })
                }
            });
            let crossed = cross_water(
                &pts,
                [RoadEnd::Join, RoadEnd::Join],
                span,
                &way(&wet, Some(&land)),
            )
            .unwrap();
            assert!(off_centre(&crossed, &wet) < 2.0);
            assert!(
                crossed.fit.deck.unwrap()[1] - crossed.fit.deck.unwrap()[0]
                    < 30.0 + 2.0 * DECK_PAST + 2.0
            );
        }
    }
}
