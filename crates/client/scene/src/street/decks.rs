//! Bridges and overpasses (`render/shared/street.ts` `bridge`, `overpass`): a deck's stone or concrete along its middle
//! line, in pieces at most a pier apart, each written into the painter `into` gives for where it is (the street's chunks).

use super::painter::Painter;
use crate::geometry::{EASE, V3, facing};
use crate::roads::motorway::{OVERPASS, OVERPASS_CONCRETE};
use crate::roads::road_meshes::ROAD_Y;
use client_base::pmath;

/// Where a deck's pieces are written: the painter for a point (the street's chunk there; a test's one painter).
pub trait PainterAt {
    fn painter(&mut self, x: f64, z: f64) -> &mut Painter;
}

impl PainterAt for Painter {
    fn painter(&mut self, _x: f64, _z: f64) -> &mut Painter {
        self
    }
}

/// A stone bridge's measures (m), as the TS's `BRIDGE`.
pub struct Bridge {
    pub apron: f64,
    pub under: f64,
    pub top: f64,
    pub parapet: f64,
    pub wall: f64,
    pub coping: f64,
    pub post: f64,
    pub post_up: f64,
    pub pier: f64,
    pub nose: f64,
    pub nose_wide: f64,
    pub nose_drop: f64,
}
pub const BRIDGE: Bridge = Bridge {
    apron: 2.0,
    under: -0.6,
    top: ROAD_Y - 0.004,
    parapet: 0.9,
    wall: 0.4,
    coping: 0.08,
    post: 0.55,
    post_up: 1.1,
    pier: 8.0,
    nose: 0.9,
    nose_wide: 1.4,
    nose_drop: 0.35,
};
const BRIDGE_STONE: &str = "#A1998C";
const PIER_SINK: f64 = 0.3;
const BRIDGE_COPING: &str = "#BCB4A6";

/// A deck's heights on a land the town follows: the road's `u` m along it, the ground (or bed) at a point, and where the
/// road's surface takes its heights (`level_stops`, m along the deck).
pub struct DeckHeights<'h> {
    pub deck: &'h dyn Fn(f64) -> f64,
    pub ground: &'h dyn Fn(f64, f64) -> f64,
    pub stops: Vec<f64>,
}

/// A bridge's (or a causeway's) stone along `deck` for a road `width` wide (see the TS's `bridge`).
pub fn bridge(
    deck: &[[f64; 2]],
    width: f64,
    into: &mut dyn PainterAt,
    heights: Option<&DeckHeights>,
) {
    let b = &BRIDGE;
    let half = width / 2.0 + b.apron;
    deck_pieces(
        deck,
        b.pier,
        into,
        heights.map(|h| h.deck),
        heights.map(|h| &h.stops[..]),
        &mut |q: &mut DeckPiece| {
            let p = &mut *q.p;
            let ends = format!(
                "{}{}",
                if q.first { "" } else { "nz" },
                if q.last { "" } else { "pz" }
            );
            let l = q.l;
            p.paint(BRIDGE_STONE, 0.9, 0.0).r#box(
                -half,
                b.under,
                -l / 2.0,
                half,
                b.top,
                l / 2.0,
                &format!("ny{ends}"),
            );
            for side in [-1.0, 1.0] {
                let (o0, o1) = if side < 0.0 {
                    (-half, -half + b.wall)
                } else {
                    (half - b.wall, half)
                };
                p.paint(BRIDGE_STONE, 0.9, 0.0).r#box(
                    o0,
                    b.top,
                    -l / 2.0,
                    o1,
                    b.top + b.parapet - b.coping,
                    l / 2.0,
                    &format!("ny{ends}"),
                );
                p.paint(BRIDGE_COPING, 0.8, 0.0).r#box(
                    o0 - 0.05,
                    b.top + b.parapet - b.coping,
                    -l / 2.0,
                    o1 + 0.05,
                    b.top + b.parapet,
                    l / 2.0,
                    &ends,
                );
                for (end, at) in [(q.first, -l / 2.0), (q.last, l / 2.0)] {
                    if !end {
                        continue;
                    }
                    let x = side * (half - b.post / 2.0);
                    p.paint(BRIDGE_COPING, 0.85, 0.0).r#box(
                        x - b.post / 2.0,
                        b.top,
                        at - b.post / 2.0,
                        x + b.post / 2.0,
                        b.top + b.post_up,
                        at + b.post / 2.0,
                        "ny",
                    );
                }
                if q.opens && q.cut > 1e-6 {
                    let at = q.cut - q.u0 - l / 2.0;
                    let mut down = b.under;
                    if let Some(h) = heights {
                        let (nx, nz) = (
                            q.mx + q.dx * at + q.dz * side * (half + b.nose / 2.0),
                            q.mz + q.dz * at - q.dx * side * (half + b.nose / 2.0),
                        );
                        down = f64::min(
                            b.under,
                            (h.ground)(nx, nz)
                                - PIER_SINK
                                - ((q.ya + q.yb) / 2.0
                                    + (at * (q.yb - q.ya)) / if l != 0.0 { l } else { 1.0 }),
                        );
                    }
                    nose(p, side, half, at, down);
                }
            }
        },
        None,
        half,
    );
}

const OVERPASS_PARAPET: &str = "#BCB9B1";

/// Options of an overpass (see the TS's `overpass`): its pair's side, the slab's reach there, a solid ramp, and the
/// stretches over the roads it passes (no pier on them).
#[derive(Default)]
pub struct OverpassOptions {
    pub inner: Option<f64>,
    pub inner_apron: Option<f64>,
    pub solid: bool,
    pub clear: Vec<[f64; 2]>,
}

/// An overpass along `deck` for a road `width` wide: its slab, parapets, piers and abutments (see the TS's `overpass`).
pub fn overpass(
    deck: &[[f64; 2]],
    width: f64,
    into: &mut dyn PainterAt,
    heights: Option<&DeckHeights>,
    options: &OverpassOptions,
) {
    let o = &OVERPASS;
    let solid = options.solid;
    let piers: std::cell::RefCell<Vec<f64>> = std::cell::RefCell::new(Vec::new());
    let reach = |side: f64| {
        width / 2.0
            + if options.inner == Some(side) {
                options.inner_apron.unwrap_or(0.0)
            } else {
                o.apron
            }
    };
    let (left, right) = (reach(1.0), reach(-1.0));
    let ground_at = |x: f64, z: f64| heights.map_or(0.0, |h| (h.ground)(x, z));
    let mut piece = |q: &mut DeckPiece| {
        let l = q.l;
        let ends = format!(
            "{}{}",
            if q.first { "" } else { "nz" },
            if q.last { "" } else { "pz" }
        );
        let (mx, mz, dx, dz, ya, yb) = (q.mx, q.mz, q.dx, q.dz, q.ya, q.yb);
        let under = |at: f64, x: f64| {
            let (wx, wz) = (mx + dx * at + dz * x, mz + dz * at - dx * x);
            ground_at(wx, wz)
                - ((ya + yb) / 2.0 + (at * (yb - ya)) / if l != 0.0 { l } else { 1.0 })
        };
        let p = &mut *q.p;
        if !solid {
            p.paint(OVERPASS_CONCRETE, 0.92, 0.0).r#box(
                -right,
                -o.slab,
                -l / 2.0,
                left,
                ROAD_Y - 0.004,
                l / 2.0,
                &format!("py{ends}"),
            );
            p.poly(
                &[
                    [-right, -o.lid, -l / 2.0],
                    [left, -o.lid, -l / 2.0],
                    [left, -o.lid, l / 2.0],
                    [-right, -o.lid, l / 2.0],
                ],
                [0.0, 1.0, 0.0],
            );
        } else {
            let foot = f64::min(under(-l / 2.0, 0.0), under(l / 2.0, 0.0)) - o.sink;
            for side in [-1.0, 1.0] {
                if options.inner == Some(side) {
                    continue;
                }
                let (w0, w1) = if side > 0.0 {
                    (left - o.foot, left)
                } else {
                    (-right, -right + o.foot)
                };
                p.paint(OVERPASS_CONCRETE, 0.92, 0.0).r#box(
                    w0,
                    foot,
                    -l / 2.0,
                    w1,
                    ROAD_Y - 0.004,
                    l / 2.0,
                    &format!("pyny{ends}"),
                );
            }
        }
        for side in [-1.0, 1.0] {
            if options.inner == Some(side) {
                continue;
            }
            let edge = if side > 0.0 { left } else { right };
            let span = |a: f64, b: f64| {
                if side > 0.0 {
                    (edge - b, edge - a)
                } else {
                    (-edge + a, -edge + b)
                }
            };
            let (f0, f1) = span(0.0, o.foot);
            p.paint(OVERPASS_PARAPET, 0.9, 0.0).r#box(
                f0,
                ROAD_Y - 0.004,
                -l / 2.0,
                f1,
                o.foot_high,
                l / 2.0,
                &format!("ny{ends}"),
            );
            let (t0, t1) = span(0.06, 0.06 + o.top);
            p.r#box(
                t0,
                o.foot_high,
                -l / 2.0,
                t1,
                o.parapet,
                l / 2.0,
                &format!("ny{ends}"),
            );
        }
        if solid {
            return;
        }
        let is_pier = |u: f64| u > 1e-6 && piers.borrow().iter().any(|v| (v - u).abs() < 1e-6);
        if q.opens && is_pier(q.run + q.cut) {
            let at = -l / 2.0;
            let xs: Vec<f64> = if width >= o.wide {
                vec![-width / 4.0, width / 4.0]
            } else {
                vec![0.0]
            };
            if xs.iter().all(|&x| under(at, x) < -o.low) {
                p.paint(OVERPASS_CONCRETE, 0.92, 0.0).r#box(
                    -right + 0.3,
                    -o.slab - o.cap_deep,
                    at - o.cap / 2.0,
                    left - 0.3,
                    -o.slab,
                    at + o.cap / 2.0,
                    "py",
                );
                for &x in &xs {
                    p.r#box(
                        x - o.column / 2.0,
                        under(at, x) - o.sink,
                        at - o.column / 2.0,
                        x + o.column / 2.0,
                        -o.slab - o.cap_deep,
                        at + o.column / 2.0,
                        "py",
                    );
                }
            }
        }
        for (end, at, s) in [(q.first, -l / 2.0, 1.0), (q.last, l / 2.0, -1.0)] {
            if !end || f64::max(under(at, -right), under(at, left)) > -o.low {
                continue;
            }
            let foot =
                f64::min(f64::min(under(at, -right), under(at, 0.0)), under(at, left)) - o.sink;
            let (z0, z1) = if s > 0.0 {
                (at, at + o.abutment)
            } else {
                (at - o.abutment, at)
            };
            p.paint(OVERPASS_CONCRETE, 0.92, 0.0)
                .r#box(-right, foot, z0, left, -o.slab, z1, "py");
        }
    };
    let mut stations = |total: f64, n: f64| {
        let s = pier_stations(total, n, &options.clear);
        *piers.borrow_mut() = s.clone();
        s
    };
    deck_pieces(
        deck,
        o.pier,
        into,
        heights.map(|h| h.deck),
        heights.map(|h| &h.stops[..]),
        &mut piece,
        Some(&mut stations),
        0.0,
    );
}

/// Where an overpass `total` m long stands on piers (m along it): every `total / n` m, none at its ends; one on a road it
/// passes over (`clear`) stands beside that road instead, one each side.
pub fn pier_stations(total: f64, n: f64, clear: &[[f64; 2]]) -> Vec<f64> {
    let free = |u: f64| {
        u >= PIER_END
            && u <= total - PIER_END
            && !clear.iter().any(|[a, b]| u > a + 1e-6 && u < b - 1e-6)
    };
    let mut out: Vec<f64> = Vec::new();
    let mut k = 1.0;
    while k < n {
        let u = (k * total) / n;
        match clear.iter().find(|[a, b]| u > a + 1e-6 && u < b - 1e-6) {
            None => out.push(u),
            Some(over) => {
                for &v in over {
                    if free(v) {
                        out.push(v);
                    }
                }
            }
        }
        k += 1.0;
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut kept = Vec::new();
    for (k, &u) in out.iter().enumerate() {
        if k == 0 || u - out[k - 1] > OVERPASS.cap * 2.0 {
            kept.push(u);
        }
    }
    kept
}
const PIER_END: f64 = 2.0;

/// A piece of a deck as `deck_pieces` walks it (see the TS's `DeckPiece`).
pub struct DeckPiece<'p> {
    pub p: &'p mut Painter,
    pub l: f64,
    pub mx: f64,
    pub mz: f64,
    pub dx: f64,
    pub dz: f64,
    pub ya: f64,
    pub yb: f64,
    pub first: bool,
    pub last: bool,
    pub opens: bool,
    pub cut: f64,
    pub run: f64,
    pub u0: f64,
}

/// A deck along `deck` in pieces (see the TS's `deckPieces`): `piers` given the deck's length and how many lengths of
/// `every` it is shared into; `bend`: how far out from its middle the deck reaches (0: no reaching round bends).
#[allow(clippy::too_many_arguments, clippy::type_complexity)]
fn deck_pieces(
    deck: &[[f64; 2]],
    every: f64,
    into: &mut dyn PainterAt,
    deck_y: Option<&dyn Fn(f64) -> f64>,
    stops: Option<&[f64]>,
    piece: &mut dyn FnMut(&mut DeckPiece),
    piers: Option<&mut dyn FnMut(f64, f64) -> Vec<f64>>,
    bend: f64,
) {
    let runs = straight_runs(deck, 0.03);
    let mut ls = vec![0.0];
    for i in 1..runs.len() {
        ls.push(ls[i - 1] + pmath::hypot(runs[i][0] - runs[i - 1][0], runs[i][1] - runs[i - 1][1]));
    }
    let total = ls[ls.len() - 1];
    if total < 0.01 {
        return;
    }
    let n = f64::max(1.0, (total / every - 1e-6).ceil());
    let pp = total / n;
    let stations = piers.map(|f| f(total, n)).unwrap_or_default();
    let dir_of = |i: usize| -> (f64, f64) {
        let l = ls[i + 1] - ls[i];
        (
            (runs[i + 1][0] - runs[i][0]) / l,
            (runs[i + 1][1] - runs[i][1]) / l,
        )
    };
    let past = |i: usize| -> f64 {
        if bend == 0.0 || i == 0 || i >= runs.len() - 1 {
            return 0.0;
        }
        let (a, b) = (dir_of(i - 1), dir_of(i));
        let turn = pmath::acos(f64::max(-1.0, f64::min(1.0, a.0 * b.0 + a.1 * b.1)));
        {
            // (`Math.tan`: no `pmath::tan`; sin over cos may be an ulp off V8's, under the goldens' millionth.)
            let h = f64::min(turn, 1.0) / 2.0;
            bend * (pmath::sin(h) / pmath::cos(h)) + 0.01
        }
    };
    for i in 0..runs.len() - 1 {
        let len = ls[i + 1] - ls[i];
        let (dx, dz) = dir_of(i);
        let yaw = pmath::atan2(dx, dz);
        let mut inner: Vec<f64> = Vec::new();
        let mut k = (ls[i] / pp + 1e-6).floor() + 1.0;
        while k * pp < ls[i + 1] - 1e-6 {
            inner.push(k * pp - ls[i]);
            k += 1.0;
        }
        for &v in &stations {
            if v > ls[i] + 1e-6 && v < ls[i + 1] - 1e-6 {
                inner.push(v - ls[i]);
            }
        }
        inner.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut cuts = vec![0.0];
        for (k, &u) in inner.iter().enumerate() {
            if k == 0 || u - inner[k - 1] > 0.05 {
                cuts.push(u);
            }
        }
        cuts.push(len);
        for c in 0..cuts.len() - 1 {
            let from = cuts[c] - if c == 0 { past(i) } else { 0.0 };
            let to = cuts[c + 1]
                + if c + 2 == cuts.len() {
                    past(i + 1)
                } else {
                    0.0
                };
            let mut bounds = vec![from];
            for &u in stops.unwrap_or(&[]) {
                let u = u - ls[i];
                if u > from + 0.05 && u < to - 0.05 {
                    bounds.push(u);
                }
            }
            bounds.push(to);
            for k in 0..bounds.len() - 1 {
                let (u0, u1) = (bounds[k], bounds[k + 1]);
                let l = u1 - u0;
                let (mx, mz) = (
                    runs[i][0] + dx * (u0 + l / 2.0),
                    runs[i][1] + dz * (u0 + l / 2.0),
                );
                let (ya, yb) = deck_y.map_or((0.0, 0.0), |f| (f(ls[i] + u0), f(ls[i] + u1)));
                let p = into.painter(mx, mz);
                p.at_rise(
                    mx,
                    mz,
                    yaw,
                    (ya + yb) / 2.0,
                    if l > 0.0 { (yb - ya) / l } else { 0.0 },
                );
                let first = i == 0 && c == 0 && k == 0;
                let last = i + 2 == runs.len() && c + 2 == cuts.len() && k + 2 == bounds.len();
                piece(&mut DeckPiece {
                    p,
                    l,
                    mx,
                    mz,
                    dx,
                    dz,
                    ya,
                    yb,
                    first,
                    last,
                    opens: k == 0,
                    cut: cuts[c],
                    run: ls[i],
                    u0,
                });
            }
        }
    }
}

/// A polyline with the points dropped where it runs on straight (within `most` m of the line from a run's start to its end).
fn straight_runs(pts: &[[f64; 2]], most: f64) -> Vec<[f64; 2]> {
    let mut out = vec![pts[0]];
    let mut from = 0;
    let fits = |from: usize, to: usize| {
        let ([ax, az], [bx, bz]) = (pts[from], pts[to]);
        let l = pmath::hypot(bx - ax, bz - az);
        let l = if l == 0.0 { 1.0 } else { l };
        for k in from + 1..to {
            if ((pts[k][0] - ax) * (bz - az) - (pts[k][1] - az) * (bx - ax)).abs() / l > most {
                return false;
            }
        }
        true
    };
    for i in 1..pts.len() {
        if i + 1 < pts.len() && fits(from, i + 1) {
            continue;
        }
        let [x, z] = pts[i];
        let [px, pz] = out[out.len() - 1];
        if pmath::hypot(x - px, z - pz) > 1e-6 {
            out.push([x, z]);
        }
        from = i;
    }
    out
}

/// A pier's cutwater on `side` of a deck `half` m wide, at `at` along it.
fn nose(p: &mut Painter, side: f64, half: f64, at: f64, down: f64) {
    let b = &BRIDGE;
    let (y0, y1, drop) = (down, b.top + b.parapet - b.coping, b.nose_drop);
    let w = b.nose_wide / 2.0;
    let (x0, x1) = (side * half, side * (half + b.nose));
    p.paint(BRIDGE_STONE, 0.9, 0.0);
    let outline = [[x0, at - w], [x1, at], [x0, at + w]];
    let top = |x: f64, _z: f64| y1 - (drop * (x - x0)) / (x1 - x0);
    eased_prism(
        p,
        &outline,
        y0,
        &top,
        &[true, true, false],
        &[false, true, false],
    );
}

const PRISM_CUT: f64 = 0.03;

/// An upright prism over the convex `outline` from `y0` up to `top(x, z)` (see the TS's `easedPrism`).
fn eased_prism(
    p: &mut Painter,
    outline: &[[f64; 2]],
    y0: f64,
    top: &dyn Fn(f64, f64) -> f64,
    eased: &[bool],
    cut: &[bool],
) {
    let c = EASE;
    let mut pts: Vec<[f64; 2]> = Vec::new();
    let mut eased_side: Vec<bool> = Vec::new();
    let n = outline.len();
    for i in 0..n {
        let (prev, at, next) = (outline[(i + n - 1) % n], outline[i], outline[(i + 1) % n]);
        if !cut[i] {
            pts.push(at);
            eased_side.push(eased[i]);
            continue;
        }
        let toward = |q: [f64; 2]| {
            let (dx, dz) = (q[0] - at[0], q[1] - at[1]);
            let l = (dx * dx + dz * dz).sqrt();
            let l = if l == 0.0 { 1.0 } else { l };
            [at[0] + (dx / l) * PRISM_CUT, at[1] + (dz / l) * PRISM_CUT]
        };
        pts.push(toward(prev));
        pts.push(toward(next));
        eased_side.push(eased[(i + n - 1) % n] || eased[i]);
        eased_side.push(eased[i]);
    }
    let m = pts.len();
    let mut area = 0.0;
    for i in 0..m {
        area += pts[i][0] * pts[(i + 1) % m][1] - pts[(i + 1) % m][0] * pts[i][1];
    }
    let turn = if area > 0.0 { -1.0 } else { 1.0 };
    let out_of = |i: usize| {
        let (a, b) = (pts[i], pts[(i + 1) % m]);
        let (dx, dz) = (b[0] - a[0], b[1] - a[1]);
        let l = (dx * dx + dz * dz).sqrt();
        let l = if l == 0.0 { 1.0 } else { l };
        [(turn * dz) / l, (-turn * dx) / l]
    };
    let inner: Vec<[f64; 2]> = (0..m)
        .map(|i| {
            let at = pts[i];
            let j = (i + m - 1) % m;
            let (na, nb) = (out_of(j), out_of(i));
            let (da, db) = (
                if eased_side[j] { c } else { 0.0 },
                if eased_side[i] { c } else { 0.0 },
            );
            let det = na[0] * nb[1] - na[1] * nb[0];
            if det.abs() < 1e-9 {
                let mx = f64::max(da, db);
                return [at[0] - na[0] * mx, at[1] - na[1] * mx];
            }
            let (ra, rb) = (-da, -db);
            [
                at[0] + (ra * nb[1] - rb * na[1]) / det,
                at[1] + (rb * na[0] - ra * nb[0]) / det,
            ]
        })
        .collect();
    let pt = |q: [f64; 2], y: f64| -> V3 { [q[0], y, q[1]] };
    for i in 0..m {
        let k = (i + 1) % m;
        let (a, b) = (pts[i], pts[k]);
        let [o0, o1] = out_of(i);
        let sink = |q: [f64; 2], s: bool| top(q[0], q[1]) - if s { c } else { 0.0 };
        let ea = eased_side[i] || eased_side[(i + m - 1) % m];
        let eb = eased_side[i] || eased_side[k];
        p.poly(
            &[pt(a, y0), pt(b, y0), pt(b, sink(b, eb)), pt(a, sink(a, ea))],
            [o0, 0.0, o1],
        );
        if !eased_side[i] {
            if ea {
                p.poly(
                    &[
                        pt(a, sink(a, true)),
                        pt(a, top(a[0], a[1])),
                        pt(inner[i], top(inner[i][0], inner[i][1])),
                    ],
                    [o0, 0.0, o1],
                );
            }
            if eb {
                p.poly(
                    &[
                        pt(b, sink(b, true)),
                        pt(inner[k], top(inner[k][0], inner[k][1])),
                        pt(b, top(b[0], b[1])),
                    ],
                    [o0, 0.0, o1],
                );
            }
            continue;
        }
        let q = [
            pt(a, sink(a, true)),
            pt(b, sink(b, true)),
            pt(inner[k], top(inner[k][0], inner[k][1])),
            pt(inner[i], top(inner[i][0], inner[i][1])),
        ];
        p.poly(&q, facing(q[0], q[1], q[2], [o0, 1.0, o1]));
    }
    let cap: Vec<V3> = inner.iter().map(|q| pt(*q, top(q[0], q[1]))).collect();
    p.poly(&cap, facing(cap[0], cap[1], cap[2], [0.0, 1.0, 0.0]));
}
