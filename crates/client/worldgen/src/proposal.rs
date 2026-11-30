//! Step 2's proposed layout: a port of web/src/game/proposal.ts. The generator's town as the `town` job lays and settles
//! it, and the layout step 2 starts from, its streets with the land painted for what the town built there (`uses_of`).
//! Also what step 2 and Build read of a layout's uses: its frontage stretch by stretch (`stretches_of`), the greens that
//! become outdoor spots (`green_spots`), the cells zoned too far from a street (`hatched`), and how much a layout would
//! build (`uses_summary`).
#![allow(clippy::needless_range_loop)]
// (`!(a <= b)` as the TS writes it: true where `a` is NaN.)
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use std::collections::{BTreeSet, HashMap};

use client_base::js;

use client_base::protocol_town::{RoadKind, RoadPlan};

use crate::edit::ground::in_centre;
use crate::edit::spec_for;
use crate::edit::uses::{no_use_cells, road_reach, uses_of_draft};
use crate::macro_::{BEND, BEND_MOST, CORNER, corners_of, meets_of};
use crate::open_draft::{OpenWorldDraft, UseLayer};
use crate::place_lots::{PlaceWhat, place_of_template};
use crate::places::{CIVIC, civic_choices, civic_too_big};
use crate::roads::{Pt, inside, left_of, lengths, point_at, straight_around, tangent};
use crate::town::homes_on;
use crate::town_types::{
    Diagnostics, Frontage, LotSize, NeighbourhoodDraft, Rect, SlotKind, Templates, plot_rect,
};
use crate::uses::{
    NO_USE, USE_CELL, UseKind, layout_hash, pack_uses, unpack_uses, use_code, use_of_code,
};
use client_base::protocol_town::TownSize;

/// How far behind the kerb a road's frontage is read for its use (m).
pub const FRONT_PROBES: [f64; 4] = [6.0, 10.0, 14.0, 18.0];
/// Zoned cells further than this from a road (m) build nothing, but a green that becomes an outdoor spot.
pub const BUILD_REACH: f64 = 36.0;
/// A green with no frontage this near an area's box (m) becomes an outdoor spot.
pub const SPOT_REACH: f64 = 150.0;
/// A green with no cell this near a road (m) has no frontage: it may be an outdoor spot.
pub const SPOT_NEAR: f64 = 24.0;
const SPOT_CELLS: usize = 9;
const STEP: f64 = 2.0;
const SHORTEST: f64 = 8.0;
const CLOSE: usize = 2;

/// Step 2's proposed layout (the `layout` job's; see `townJobs.ts` `Proposal`).
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Proposal {
    pub plan: NeighbourhoodDraft,
    pub built: NeighbourhoodDraft,
    pub hash: String,
    pub built_plan: Option<NeighbourhoodDraft>,
    pub built_marks: Option<Vec<String>>,
}

fn code(k: UseKind) -> u8 {
    use_code(k) as u8
}

// ---- what a town built is painted as -----------------------------------------------------------------

/// Whether a lot built from layout `template` is a civic place's.
pub(crate) fn civic_lot(template: &str) -> bool {
    matches!(place_of_template(template), Some(PlaceWhat::Civic(_)))
}

/// The order uses are painted in, the later over the earlier where two meet.
const PAINT_ORDER: [UseKind; 5] = [
    UseKind::Green,
    UseKind::Homes,
    UseKind::Rows,
    UseKind::Shops,
    UseKind::Public,
];

enum Shape<'a> {
    Rect(Rect),
    Poly(&'a [Pt]),
}

/// The uses a town built shows (`draft`, a big world's): see the TS's `usesOf`.
pub fn uses_of(draft: &NeighbourhoodDraft, t: &Templates) -> UseLayer {
    let layer = uses_of_draft(draft);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let mut codes = vec![0u8; cols * rows];
    let mut shapes: Vec<(UseKind, Shape)> = draft
        .greens
        .iter()
        .map(|g| (UseKind::Green, Shape::Poly(g)))
        .collect();
    for s in &draft.slots {
        let kind = match s.kind {
            SlotKind::House => match s.lot {
                Some(LotSize::Farm) => None,
                Some(LotSize::Terrace) => Some(UseKind::Rows),
                _ => Some(UseKind::Homes),
            },
            SlotKind::Flats => Some(UseKind::Rows),
            _ if civic_lot(&s.template) => Some(UseKind::Public),
            _ if s.kind == SlotKind::Shop || s.template == "market" => Some(UseKind::Shops),
            _ => Some(UseKind::Green),
        };
        if let Some(k) = kind {
            shapes.push((k, Shape::Rect(plot_rect(t, s))));
        }
    }
    for kind in PAINT_ORDER {
        for (k, sh) in &shapes {
            if *k != kind {
                continue;
            }
            match sh {
                Shape::Rect(r) => paint_rect(&mut codes, cols, rows, r, code(kind)),
                Shape::Poly(p) => paint_poly(&mut codes, cols, rows, p, code(kind)),
            }
        }
    }
    close_gaps(&mut codes, cols, rows);
    let none = no_use_cells(draft);
    for k in 0..codes.len() {
        if none[k] != 0 {
            codes[k] = NO_USE as u8;
        }
    }
    // (Too far from a road to build on: none, but a green that is an outdoor spot.)
    let reach = road_reach(draft);
    let mut spots = vec![0u8; codes.len()];
    for spot in spots_of(&codes, &reach, cols, rows, &areas_of(draft)) {
        for k in spot.cells {
            spots[k] = 1;
        }
    }
    for k in 0..codes.len() {
        if codes[k] != 0 && spots[k] == 0 && !(reach[k] as f64 <= BUILD_REACH) {
            codes[k] = NO_USE as u8;
        }
    }
    let f: Vec<f64> = codes.iter().map(|&c| c as f64).collect();
    pack_uses(&f, cols as f64, rows as f64)
}

/// The cells whose middles are in `r` (the one under its middle if none), clipped to the grid.
pub(crate) fn rect_cells(r: &Rect, cols: usize, rows: usize) -> Vec<usize> {
    let mut out = Vec::new();
    let (cf, rf) = (cols as f64, rows as f64);
    let i0 = (r.x / USE_CELL - 0.5).ceil().max(0.0);
    let i1 = ((r.x + r.w) / USE_CELL - 0.5).floor().min(cf - 1.0);
    let j0 = (r.z / USE_CELL - 0.5).ceil().max(0.0);
    let j1 = ((r.z + r.d) / USE_CELL - 0.5).floor().min(rf - 1.0);
    let mut j = j0;
    while j <= j1 {
        let mut i = i0;
        while i <= i1 {
            out.push((j * cf + i) as usize);
            i += 1.0;
        }
        j += 1.0;
    }
    if out.is_empty() {
        let (ci, cj) = (
            ((r.x + r.w / 2.0) / USE_CELL).floor(),
            ((r.z + r.d / 2.0) / USE_CELL).floor(),
        );
        if ci >= 0.0 && cj >= 0.0 && ci < cf && cj < rf {
            out.push((cj * cf + ci) as usize);
        }
    }
    out
}

/// Paints the cells whose middles are in `r`, or the cell under its middle if none is.
fn paint_rect(codes: &mut [u8], cols: usize, rows: usize, r: &Rect, c: u8) {
    for k in rect_cells(r, cols, rows) {
        codes[k] = c;
    }
}

/// The cells whose middles are in `poly` (`centre`: the cell under this if none; the TS's mean of its points or
/// `centroid`).
fn poly_cells_at(poly: &[Pt], cols: usize, rows: usize, centre: Pt) -> Vec<usize> {
    let mut out = Vec::new();
    let (cf, rf) = (cols as f64, rows as f64);
    let lo = |k: usize| poly.iter().fold(f64::INFINITY, |a, p| a.min(p[k]));
    let hi = |k: usize| poly.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[k]));
    let i0 = (lo(0) / USE_CELL).floor().max(0.0);
    let i1 = (hi(0) / USE_CELL).floor().min(cf - 1.0);
    let j0 = (lo(1) / USE_CELL).floor().max(0.0);
    let j1 = (hi(1) / USE_CELL).floor().min(rf - 1.0);
    let mut j = j0;
    while j <= j1 {
        let mut i = i0;
        while i <= i1 {
            if inside(poly, (i + 0.5) * USE_CELL, (j + 0.5) * USE_CELL) {
                out.push((j * cf + i) as usize);
            }
            i += 1.0;
        }
        j += 1.0;
    }
    if out.is_empty() {
        let (ci, cj) = (
            (centre[0] / USE_CELL).floor(),
            (centre[1] / USE_CELL).floor(),
        );
        if ci >= 0.0 && cj >= 0.0 && ci < cf && cj < rf {
            out.push((cj * cf + ci) as usize);
        }
    }
    out
}

/// Paints the cells whose middles are in `poly`, or the cell under its middle (the mean of its points) if none is.
fn paint_poly(codes: &mut [u8], cols: usize, rows: usize, poly: &[Pt], c: u8) {
    let n = poly.len() as f64;
    let sx = poly.iter().fold(0.0, |a, p| a + p[0]);
    let sz = poly.iter().fold(0.0, |a, p| a + p[1]);
    for k in poly_cells_at(poly, cols, rows, [sx / n, sz / n]) {
        codes[k] = c;
    }
}

/// Closes runs of `CLOSE` empty cells or fewer between two cells of one use, across and down.
fn close_gaps(codes: &mut [u8], cols: usize, rows: usize) {
    let line = |codes: &mut [u8], count: usize, at: &dyn Fn(usize) -> usize| {
        let mut last: Option<usize> = None;
        for n in 0..count {
            let c = codes[at(n)];
            if c == 0 {
                continue;
            }
            if let Some(l) = last
                && n - l - 1 > 0
                && n - l - 1 <= CLOSE
                && codes[at(l)] == c
            {
                for m in l + 1..n {
                    codes[at(m)] = c;
                }
            }
            last = Some(n);
        }
    };
    for j in 0..rows {
        line(codes, cols, &|i| j * cols + i);
    }
    for i in 0..cols {
        line(codes, rows, &|j| j * cols + i);
    }
}

// ---- the proposal ------------------------------------------------------------------------------------

/// `draft` with uses `layer`.
fn with_layer(draft: &NeighbourhoodDraft, layer: &UseLayer) -> NeighbourhoodDraft {
    let mut out = draft.clone();
    if let Some(o) = out.open.as_mut() {
        o.uses = Some(layer.clone());
    }
    out
}

/// The proposal of a town the `town` job laid and settled (`draft`, its `plan` and `marks`; see the TS's
/// `proposalOf`).
pub fn proposal_of(
    draft: &NeighbourhoodDraft,
    plan: Option<&NeighbourhoodDraft>,
    marks: Option<&[String]>,
    t: &Templates,
) -> Proposal {
    let layer = uses_of(draft, t);
    let built = with_layer(draft, &layer);
    let from = plan.unwrap_or(draft);
    let diag = from.diagnostics.as_ref();
    let mut p = NeighbourhoodDraft {
        slots: Vec::new(),
        households: Vec::new(),
        diagnostics: Some(Diagnostics {
            dropped: Vec::new(),
            roads: diag.and_then(|d| d.roads.clone()),
            villages: None,
            pieces: diag.and_then(|d| d.pieces.clone()),
            slopes: None,
            motorway: None,
        }),
        ..from.clone()
    };
    if let Some(o) = p.open.as_mut() {
        *o = OpenWorldDraft {
            places: Some(Vec::new()),
            parking: Vec::new(),
            car_parks: Some(Vec::new()),
            pads: Default::default(),
            uses: Some(layer),
            ..o.clone()
        };
    }
    let hash = layout_hash(&p);
    Proposal {
        plan: p,
        built,
        hash,
        built_plan: plan.cloned(),
        built_marks: plan.map(|_| marks.map(|m| m.to_vec()).unwrap_or_default()),
    }
}

// ---- frontage, stretch by stretch --------------------------------------------------------------------

/// A stretch of a road's frontage on one side painted one use.
#[derive(Clone, Debug, PartialEq)]
pub struct Stretch {
    pub road: usize,
    pub side: i8,
    pub s0: f64,
    pub s1: f64,
    pub kind: UseKind,
    pub dirty: bool,
    pub mid: Pt,
}

/// Per road and side lots may front, where its frontage is read (kept as the TS's `Float32Array`s).
struct Reads {
    road: usize,
    side: i8,
    s: Vec<f32>,
    p: Vec<f32>,
    cells: Vec<i32>,
}

/// Whether lots may front road `r` at all: not a footpath, nor a bridge.
pub fn fronted(r: &RoadPlan) -> bool {
    r.kind != Some(RoadKind::Trail) && r.bridge.is_none()
}

fn frontage_reads(roads: &[RoadPlan], cols: usize, rows: usize) -> Vec<Reads> {
    let mut reads = Vec::new();
    let pn = FRONT_PROBES.len();
    for (road, r) in roads.iter().enumerate() {
        if !fronted(r) || r.points.len() < 2 {
            continue;
        }
        let ls = lengths(&r.points);
        let l = ls[ls.len() - 1];
        let n = (l / STEP).floor() as usize;
        if n < 1 {
            continue;
        }
        let sides: Vec<i8> = r.lots.map_or(vec![1, -1], |s| vec![s]);
        for side in sides {
            let mut s = vec![0f32; n];
            let mut p = vec![0f32; n * 2];
            let mut cells = vec![0i32; n * pn];
            let mut i = 0usize;
            for k in 0..n {
                let at = (k as f64 + 0.5) * STEP;
                while i + 2 < ls.len() && ls[i + 1] < at {
                    i += 1;
                }
                let span = ls[i + 1] - ls[i];
                let f = ((at - ls[i])
                    / if span == 0.0 || span.is_nan() {
                        1.0
                    } else {
                        span
                    })
                .clamp(0.0, 1.0);
                let (a, b) = (r.points[i], r.points[i + 1]);
                let (x, z) = (a[0] + (b[0] - a[0]) * f, a[1] + (b[1] - a[1]) * f);
                let [lx, lz] = left_of(tangent(&r.points, if f < 0.5 { i } else { i + 1 }, 1));
                let (nx, nz) = (lx * side as f64, lz * side as f64);
                s[k] = at as f32;
                p[k * 2] = x as f32;
                p[k * 2 + 1] = z as f32;
                for (q, d) in FRONT_PROBES.iter().enumerate() {
                    let back = r.width / 2.0 + d;
                    let (ci, cj) = (
                        ((x + nx * back) / USE_CELL).floor(),
                        ((z + nz * back) / USE_CELL).floor(),
                    );
                    cells[k * pn + q] =
                        if ci >= 0.0 && cj >= 0.0 && ci < cols as f64 && cj < rows as f64 {
                            (cj * cols as f64 + ci) as i32
                        } else {
                            -1
                        };
                }
            }
            reads.push(Reads {
                road,
                side,
                s,
                p,
                cells,
            });
        }
    }
    reads
}

/// `draft`'s frontage, stretch by stretch (see the TS's `stretchesOf`). `dirty`: a cell each, set where the land is to
/// be built again; `fresh`: roads all of whose frontage is dirty.
pub fn stretches_of(
    draft: &NeighbourhoodDraft,
    dirty: Option<&[u8]>,
    fresh: Option<&BTreeSet<usize>>,
) -> Vec<Stretch> {
    let layer = uses_of_draft(draft);
    let (cols, rows) = (layer.cols as usize, layer.rows as usize);
    let codes = unpack_uses(&layer);
    let pn = FRONT_PROBES.len();
    let mut out = Vec::new();
    for rd in frontage_reads(&draft.roads, cols, rows) {
        let n = rd.s.len();
        let mut label = vec![0i32; n];
        let all = fresh.is_some_and(|f| f.contains(&rd.road));
        for k in 0..n {
            let mut votes = [0u8; 256];
            let mut wet = all;
            for q in 0..pn {
                let c = rd.cells[k * pn + q];
                if c < 0 {
                    continue;
                }
                votes[codes[c as usize] as usize] += 1;
                if dirty.is_some_and(|d| d[c as usize] != 0) {
                    wet = true;
                }
            }
            // (The most painted use, two reads at least; of two as many, the nearer the road.)
            let (mut best, mut most) = (0u8, 1u8);
            for q in 0..pn {
                let c = rd.cells[k * pn + q];
                let cd = if c < 0 { 0 } else { codes[c as usize] };
                if cd != 0 && votes[cd as usize] > most {
                    best = cd;
                    most = votes[cd as usize];
                }
            }
            label[k] = best as i32 * 2 + wet as i32;
        }
        // Runs of one label; a short one goes with the one before it (the first, with the one after).
        let mut runs: Vec<(i32, usize, usize)> = Vec::new();
        for k in 0..n {
            match runs.last_mut() {
                Some(last) if last.0 == label[k] => last.2 = k,
                _ => runs.push((label[k], k, k)),
            }
        }
        let mut merged: Vec<(i32, usize, usize)> = Vec::new();
        for i in 0..runs.len() {
            let run = runs[i];
            let short = ((run.2 - run.1 + 1) as f64) * STEP < SHORTEST;
            if short && !merged.is_empty() {
                merged.last_mut().unwrap().2 = run.2;
            } else if short && i + 1 < runs.len() {
                runs[i + 1].1 = run.1;
            } else if merged.last().is_some_and(|p| p.0 == run.0) {
                merged.last_mut().unwrap().2 = run.2;
            } else {
                merged.push(run);
            }
        }
        for (lab, k0, k1) in merged {
            let Some(kind) = use_of_code((lab >> 1) as f64) else {
                continue;
            };
            let m = (k0 + k1) >> 1;
            out.push(Stretch {
                road: rd.road,
                side: rd.side,
                s0: rd.s[k0] as f64 - STEP / 2.0,
                s1: rd.s[k1] as f64 + STEP / 2.0,
                kind,
                dirty: (lab & 1) == 1,
                mid: [rd.p[m * 2] as f64, rd.p[m * 2 + 1] as f64],
            });
        }
    }
    out
}

// ---- greens with no frontage: outdoor spots --------------------------------------------------------

/// A green with no frontage that becomes an outdoor spot: its cells, its middle and the area it is nearest.
#[derive(Clone, Debug, PartialEq)]
pub struct GreenSpot {
    pub cells: Vec<usize>,
    pub centre: Pt,
    pub area: usize,
}

/// `draft`'s areas' boxes.
pub(crate) fn areas_of(draft: &NeighbourhoodDraft) -> Vec<Rect> {
    draft.open.as_ref().map_or(Vec::new(), |o| {
        o.areas
            .iter()
            .map(|a| crate::edit::rect(a.x, a.z, a.w, a.d))
            .collect()
    })
}

fn off_rect(r: &Rect, p: Pt) -> f64 {
    crate::edit::off_rect(r, p)
}

/// The greens of `codes` with no frontage of `SPOT_CELLS` or more, their middles within `SPOT_REACH` of an area's box.
fn spots_of(
    codes: &[u8],
    reach: &[f32],
    cols: usize,
    rows: usize,
    areas: &[Rect],
) -> Vec<GreenSpot> {
    let green = code(UseKind::Green);
    let mut seen = vec![0u8; codes.len()];
    let mut out = Vec::new();
    for k0 in 0..codes.len() {
        if seen[k0] != 0 || codes[k0] != green {
            continue;
        }
        let mut cells = Vec::new();
        let mut near = false;
        let mut stack = vec![k0];
        seen[k0] = 1;
        while let Some(k) = stack.pop() {
            cells.push(k);
            if reach[k] as f64 <= SPOT_NEAR {
                near = true;
            }
            let (i, j) = ((k % cols) as i64, (k / cols) as i64);
            for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (a, b) = (i + di, j + dj);
                if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                    continue;
                }
                let nn = b as usize * cols + a as usize;
                if seen[nn] != 0 || codes[nn] != green {
                    continue;
                }
                seen[nn] = 1;
                stack.push(nn);
            }
        }
        if near || cells.len() < SPOT_CELLS || areas.is_empty() {
            continue;
        }
        let mut centre = [0.0, 0.0];
        for &k in &cells {
            centre = [
                centre[0] + ((k % cols) as f64 + 0.5) * USE_CELL,
                centre[1] + ((k / cols) as f64 + 0.5) * USE_CELL,
            ];
        }
        centre = [
            centre[0] / cells.len() as f64,
            centre[1] / cells.len() as f64,
        ];
        let (mut area, mut far) = (0, f64::INFINITY);
        for (i, a) in areas.iter().enumerate() {
            let d = off_rect(a, centre);
            if d < far {
                area = i;
                far = d;
            }
        }
        if far <= SPOT_REACH {
            out.push(GreenSpot {
                cells,
                centre,
                area,
            });
        }
    }
    out
}

/// The greens of `draft`'s uses with no frontage that become outdoor spots at Build.
pub fn green_spots(draft: &NeighbourhoodDraft) -> Vec<GreenSpot> {
    let layer = uses_of_draft(draft);
    spots_of(
        &unpack_uses(&layer),
        &road_reach(draft),
        layer.cols as usize,
        layer.rows as usize,
        &areas_of(draft),
    )
}

/// The cells of `draft`'s uses zoned too far from a road to be built on (but the greens that become outdoor spots).
pub fn hatched(draft: &NeighbourhoodDraft) -> Vec<u8> {
    let layer = uses_of_draft(draft);
    let codes = unpack_uses(&layer);
    let reach = road_reach(draft);
    let mut out = vec![0u8; codes.len()];
    for k in 0..codes.len() {
        if codes[k] != 0 && !(reach[k] as f64 <= BUILD_REACH) {
            out[k] = 1;
        }
    }
    for spot in spots_of(
        &codes,
        &reach,
        layer.cols as usize,
        layer.rows as usize,
        &areas_of(draft),
    ) {
        for k in spot.cells {
            out[k] = 0;
        }
    }
    out
}

// ---- how much a layout builds ------------------------------------------------------------------------

/// What a layout would build, roughly: homes, shops and workplaces, parks (and outdoor spots), public places.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UsesSummary {
    pub homes: f64,
    pub shops: f64,
    pub parks: f64,
    pub public: f64,
}

const HOME_FRONT: f64 = 15.0;
const ROW_HOME_FRONT: f64 = 13.5;
const SHOP_CELLS: f64 = 19.0;
const SHOP_DEEP: f64 = 20.0;
const FLATS_OVER: f64 = 0.6;
const FIRST_PARK: f64 = 26.0;
const CIVIC_SHORT: f64 = 0.8;
const CIVIC_GAP: f64 = 5.0;
const CIVIC_LOT: f64 = 10.0;
const CIVIC_DEEP: [f64; 2] = [6.0, 12.0];
const ROWS_AWAY: f64 = 0.5;

/// What a town built has, counted as `uses_summary` estimates it.
pub fn town_summary(draft: &NeighbourhoodDraft) -> UsesSummary {
    UsesSummary {
        homes: draft.slots.iter().fold(0.0, |n, s| n + homes_on(s, false)),
        shops: draft
            .slots
            .iter()
            .filter(|s| s.kind == SlotKind::Shop && !civic_lot(&s.template))
            .count() as f64,
        parks: draft
            .slots
            .iter()
            .filter(|s| matches!(s.kind, SlotKind::Park | SlotKind::Outdoor))
            .count() as f64,
        public: draft
            .slots
            .iter()
            .filter(|s| civic_lot(&s.template))
            .count() as f64,
    }
}

/// How much `draft`'s layout would build (see the TS's `usesSummary`): given the proposal it was laid out from, the
/// layout untouched, what its town has; edited, the estimate scaled towards the proposal's town as far as its zones are
/// as they were.
pub fn uses_summary(draft: &NeighbourhoodDraft, proposal: Option<&Proposal>) -> UsesSummary {
    if let Some(p) = proposal
        && layout_hash(draft) == p.hash
    {
        return town_summary(&p.built);
    }
    let est = estimated(draft);
    match proposal {
        Some(p) => anchored(est, draft, p),
        None => est,
    }
}

/// `est` scaled, kind by kind, by how much more or less the proposal's own town has than its layout is estimated to,
/// as far as the proposal's zones are kept in `draft`.
fn anchored(est: UsesSummary, draft: &NeighbourhoodDraft, proposal: &Proposal) -> UsesSummary {
    let built = town_summary(&proposal.built);
    let pest = estimated(&proposal.plan);
    let codes = unpack_uses(&uses_of_draft(&proposal.plan));
    let now = unpack_uses(&uses_of_draft(draft));
    let (mut zoned, mut same) = (0.0, 0.0);
    if now.len() == codes.len() {
        for k in 0..now.len() {
            if codes[k] == 0 {
                continue;
            }
            zoned += 1.0;
            if now[k] == codes[k] {
                same += 1.0;
            }
        }
    }
    let kept = if zoned > 0.0 { same / zoned } else { 0.0 };
    let scaled = |e: f64, b: f64, pe: f64| {
        let ratio = if pe > 0.0 { b / pe } else { 1.0 };
        js::round(e * (1.0 + (ratio - 1.0) * kept))
    };
    UsesSummary {
        homes: scaled(est.homes, built.homes, pest.homes),
        shops: scaled(est.shops, built.shops, pest.shops),
        parks: scaled(est.parks, built.parks, pest.parks),
        public: scaled(est.public, built.public, pest.public),
    }
}

/// `uses_summary`'s estimate of `draft` on its own.
fn estimated(draft: &NeighbourhoodDraft) -> UsesSummary {
    let roads = &draft.roads;
    let fronts: Vec<usize> = (0..roads.len())
        .filter(|&i| fronted(&roads[i]) && roads[i].kind != Some(RoadKind::Country))
        .collect();
    let meets: HashMap<usize, Vec<f64>> = meets_of(roads, fronts.iter().copied());
    let off = corners_of(roads, &fronts, CORNER, &meets);
    let corners = |f: &Frontage| {
        let r = &roads[f.road as usize];
        if r.kind == Some(RoadKind::Country) {
            straight_around(&r.points, f.s, BEND, BEND_MOST, &lengths(&r.points))
        } else {
            off(f)
        }
    };
    let areas = areas_of(draft);
    let nearest = |p: Pt| {
        (0..areas.len()).fold(0, |k, i| {
            if off_rect(&areas[i], p) < off_rect(&areas[k], p) {
                i
            } else {
                k
            }
        })
    };
    let mut homes = 0.0;
    let mut rows = vec![0.0; areas.len()];
    let mut greens: Vec<Stretch> = Vec::new();
    for st in stretches_of(draft, None, None) {
        let r = &roads[st.road];
        if matches!(st.kind, UseKind::Homes | UseKind::Rows) {
            let ls = lengths(&r.points);
            let mut usable = 0.0;
            let mut s = st.s0 + 1.0;
            while s < st.s1 {
                let pa = point_at(&r.points, s, &ls);
                let [lx, lz] = left_of(pa.t);
                let nn = [lx * st.side as f64, lz * st.side as f64];
                let f = Frontage {
                    road: st.road as f64,
                    s,
                    side: st.side,
                    p: pa.p,
                    n: nn,
                    far: 0.0,
                };
                let skip = (st.kind != UseKind::Rows && !corners(&f))
                    || in_centre(
                        draft,
                        [
                            pa.p[0] + nn[0] * (r.width / 2.0 + 10.0),
                            pa.p[1] + nn[1] * (r.width / 2.0 + 10.0),
                        ],
                    );
                if !skip {
                    usable += STEP;
                }
                s += STEP;
            }
            if st.kind == UseKind::Homes {
                homes += usable / HOME_FRONT;
            } else {
                let a = r.area.map_or_else(|| nearest(st.mid), |a| a as usize);
                rows[a] += usable / ROW_HOME_FRONT;
            }
        } else if st.kind == UseKind::Green {
            greens.push(st);
        }
    }
    let spec = spec_for(draft);
    for (a, &cnt) in rows.iter().enumerate() {
        homes += if a == 0 {
            cnt.min(spec.terraces[1])
        } else {
            cnt * ROWS_AWAY
        };
    }
    let layer = uses_of_draft(draft);
    let (cols, rws) = (layer.cols as usize, layer.rows as usize);
    let codes = unpack_uses(&layer);
    let far = hatched(draft);
    let reach = road_reach(draft);
    let mut shop_cells = 0.0;
    for k in 0..codes.len() {
        if codes[k] == code(UseKind::Shops) && far[k] == 0 && reach[k] as f64 <= SHOP_DEEP {
            shop_cells += 1.0;
        }
    }
    let shops = shop_cells / SHOP_CELLS;
    homes += shops * FLATS_OVER;
    let (sizes, of) = green_patches(&codes, &far, cols, rws);
    let mut alongside: BTreeSet<i32> = BTreeSet::new();
    let mut parks = 0.0;
    let cell_at = |p: Pt, nn: [f64; 2], back: f64| {
        let (ci, cj) = (
            ((p[0] + nn[0] * back) / USE_CELL).floor(),
            ((p[1] + nn[1] * back) / USE_CELL).floor(),
        );
        (ci >= 0.0 && cj >= 0.0 && ci < cols as f64 && cj < rws as f64)
            .then_some((cj * cols as f64 + ci) as usize)
    };
    for st in &greens {
        let r = &roads[st.road];
        let ls = lengths(&r.points);
        let mut s = st.s0 + 1.0;
        while s < st.s1 {
            let pa = point_at(&r.points, s, &ls);
            let [lx, lz] = left_of(pa.t);
            let nn = [lx * st.side as f64, lz * st.side as f64];
            for d in FRONT_PROBES {
                if let Some(c) = cell_at(pa.p, nn, r.width / 2.0 + d)
                    && of[c] >= 0
                {
                    alongside.insert(of[c]);
                }
            }
            s += STEP;
        }
        if st.s1 - st.s0 >= FIRST_PARK {
            parks += 1.0;
        }
    }
    parks += sizes
        .iter()
        .enumerate()
        .filter(|(k, n)| **n >= SPOT_CELLS && !alongside.contains(&(*k as i32)))
        .count() as f64;
    // The civic places each town and village lacks, as many as fit along its public land deep enough for one.
    let mut runs: Vec<Vec<f64>> = vec![Vec::new(); areas.len()];
    for r in roads.iter() {
        if !fronted(r) || r.points.len() < 2 {
            continue;
        }
        let ls = lengths(&r.points);
        let l = ls[ls.len() - 1];
        for side in [1.0, -1.0] {
            let mut s0 = -1.0;
            let close = |s0: &mut f64, s1: f64, runs: &mut Vec<Vec<f64>>| {
                if s1 - *s0 >= STEP {
                    let a = r.area.map_or_else(
                        || nearest(point_at(&r.points, (*s0 + s1) / 2.0, &ls).p),
                        |a| a as usize,
                    );
                    runs[a].push(s1 - *s0);
                }
                *s0 = -1.0;
            };
            let mut s = STEP;
            while s <= l - STEP {
                let pa = point_at(&r.points, s, &ls);
                let [lx, lz] = left_of(pa.t);
                let nn = [lx * side, lz * side];
                let on = CIVIC_DEEP.iter().all(|&d| {
                    cell_at(pa.p, nn, r.width / 2.0 + d)
                        .is_some_and(|c| codes[c] == code(UseKind::Public) && far[c] == 0)
                });
                if on && s0 < 0.0 {
                    s0 = s - STEP / 2.0;
                } else if !on && s0 >= 0.0 {
                    close(&mut s0, s - STEP / 2.0, &mut runs);
                }
                s += STEP;
            }
            if s0 >= 0.0 {
                close(&mut s0, l - STEP / 2.0, &mut runs);
            }
        }
    }
    let mut publics = 0.0;
    for (a, left) in runs.iter_mut().enumerate() {
        let mut choices: Vec<_> = civic_choices(draft, a as f64)
            .into_iter()
            .filter(|k| a == 0 || !civic_too_big(&CIVIC[k.index], TownSize::Hamlet))
            .collect();
        choices.sort_by_key(|c| c.index);
        for c in choices {
            let Some(at) = left
                .iter()
                .position(|&len| len >= CIVIC_SHORT * (c.w[0] + CIVIC_LOT))
            else {
                continue;
            };
            left[at] -= left[at].min((c.w[0] + c.w[1]) / 2.0 + CIVIC_LOT) + CIVIC_GAP;
            publics += 1.0;
        }
    }
    UsesSummary {
        homes: js::round(homes),
        shops: js::round(shops),
        parks,
        public: publics,
    }
}

/// The patches of green in `codes` but the cells of `far`: each one's size, and which each cell is in (-1: none).
fn green_patches(codes: &[u8], far: &[u8], cols: usize, rows: usize) -> (Vec<usize>, Vec<i32>) {
    let mut of = vec![-1i32; codes.len()];
    let mut sizes = Vec::new();
    let green = code(UseKind::Green);
    for k0 in 0..codes.len() {
        if far[k0] != 0 || of[k0] >= 0 || codes[k0] != green {
            continue;
        }
        let at = sizes.len();
        sizes.push(0);
        let mut stack = vec![k0];
        of[k0] = at as i32;
        while let Some(k) = stack.pop() {
            sizes[at] += 1;
            let (i, j) = ((k % cols) as i64, (k / cols) as i64);
            for (a, b) in [(i + 1, j), (i - 1, j), (i, j + 1), (i, j - 1)] {
                if a < 0 || b < 0 || a >= cols as i64 || b >= rows as i64 {
                    continue;
                }
                let m = b as usize * cols + a as usize;
                if far[m] != 0 || of[m] >= 0 || codes[m] != green {
                    continue;
                }
                of[m] = at as i32;
                stack.push(m);
            }
        }
    }
    (sizes, of)
}
