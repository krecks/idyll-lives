//! Built land on a land that slopes.
//!
//! The height of every road along it, of every lot, and of the land round them graded to meet them, all worked out
//! from a world's land (`land.rs`), its roads, its plots and its junctions, the same way wherever it is asked (the
//! generator bakes it into the land it makes, `land_follow::with_land`; the renderer works it out again when a world
//! loads). Nothing of it is stored. Every step is pinned to the bit: heights are stored as `f32` (each store rounds as
//! `Math.fround`), the rest is `f64`, and max/min keep JavaScript's NaN and signed-zero rules (`jmax`).
//!
//! The surface owns its land (`BuiltSurface.land`): a stroke changes `surface.land` in place, then `update`.

use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use client_base::chunks::{CHUNK, chunk_at, chunks_in};
use client_base::js;
use client_base::pmath;
use client_base::protocol_town::{PathRect, RoadEnd, RoadKind, RoadPlan};
use client_base::protocol_world::{JunctionInfo, WorldStructure};
use client_base::road_kinds::{is_separated, road_kind};

use crate::junctions::{CROSSWALK, JunctionPlan, KERB_RETURN, carriageway, plan_junctions};
use crate::land::{LAND_CELL, Land, LandRect, NONE, height_at};
use crate::roads_basics::{lengths, point_at};
use crate::roads_index::{Around, RoadIndex, bridge_spans, deck_spans, raised_spans};
use crate::roads_query::nearest;

mod nodes;
mod profile;
mod query;
mod roads;
mod settle;
mod world;
use profile::{
    adjacency, ease_out, envelope, ground_of, lift, profile_y, ramp_up, sample_line, settle_pass,
    within_road,
};
pub use world::{RoadProfile, SurfaceWorld, bank_of, built_surface_of, profile_of, surface_plots};

/// The steepest a kind of way climbs (rise per m: `ROAD_KIND`'s `grade`); a trail's is a measure only (it lies on the land).
pub fn grade(kind: RoadKind) -> f64 {
    road_kind(kind).grade
}
/// The tallest a lot's edge stands over the land beside it (m), the deepest a road or a lot is cut into the land or stands on it (m).
pub const RETAIN_MAX: f64 = 1.5;
pub const CUT_MAX: f64 = 4.0;
/// Round a lot, the land at the samples a cell or less outside it is graded to its pad where it lies within this (m) of it (`solve_land`).
pub const SKIRT_MOST: f64 = RETAIN_MAX - 0.05;
/// Among mountains, a country road may be cut into the rock or stand over the land by this much (m).
pub const CUT_MAX_MOUNTAIN_ROAD: f64 = 10.0;
/// A motorway's carriageway and its ramps may be cut into the land or stand over it by this much (m).
pub const CUT_MAX_MOTORWAY: f64 = 8.0;

/// The most a road of `kind` may be cut into the land or stand over it (m).
pub fn cut_most_of(kind: RoadKind, mountains: bool) -> f64 {
    if is_separated(Some(kind)) {
        return CUT_MAX_MOTORWAY;
    }
    if mountains && kind == RoadKind::Country {
        CUT_MAX_MOUNTAIN_ROAD
    } else {
        CUT_MAX
    }
}

/// A road over another on a deck of its own stands at least this far (m) over the road below, out to `CROSS_MARGIN` past its edges.
pub const CROSS_CLEAR: f64 = 5.0;
const CROSS_MARGIN: f64 = 1.5;
/// A road over another is held clear of it this far (m) along itself either way of the crossing at most.
const CROSS_REACH: f64 = 40.0;
/// A motorway's other carriageway is the one within this (m) of its middle.
const PAIR_REACH: f64 = 16.0;
/// The graded land under a road lies this far below it (m).
pub const ROAD_SINK: f64 = 0.06;
/// A bridge's deck stands at least this far over its water (m).
pub const BRIDGE_CLEAR: f64 = 1.2;
/// Under a deck carried on over dry land past its water, out to its stone's edge, the land lies at least this far (m) under its road.
pub const DECK_UNDER: f64 = 0.8;
const DECK_DRY: f64 = 4.0;
const DECK_APRON: f64 = 2.0;

/// A road's height is solved every this far along it (m).
pub const PROFILE_STEP: f64 = 2.0;
/// The land along a road is averaged over this far either way (m) for its first height.
const PROFILE_REACH: f64 = 12.0;
/// How many times the roads are smoothed, clamped, joined and lifted over their water.
const PASSES: usize = 40;
/// A bridge's deck rises this much in its middle a metre of its span (m), and no more than `HUMP_MOST`.
const HUMP: f64 = 0.01;
const HUMP_MOST: f64 = 0.6;
/// A road's end joins another road within half the wider's width and this (m) of the other's middle.
const JOIN_MARGIN: f64 = 1.0;
/// Joins of roads this close (m) are one junction.
const NODE_MERGE: f64 = 3.0;
/// A junction the sim reports is the one found here within this (m).
const PLAN_MATCH: f64 = 6.0;
/// Where along a road (m from an end) counts as its end.
const END_NEAR: f64 = 0.5;
/// The furthest (m) a town's streets are moved off their land for the country roads between towns (`tiered`).
const TOWN_GIVE: f64 = 2.0;
/// A road is smoothed where its height bends by more than this (m) from one sample to the next.
const BEND: f64 = 0.02;
/// A height changed by more than this (m) is a change (`update`, `version`).
const MOVED: f64 = 0.001;

/// Where a lot's way in meets its road: the road, and how far along it (m).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    pub road: usize,
    pub s: f64,
}

/// A lot as the surface takes it: its rectangle, and where its way in meets its road (None: off any road).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfacePlot {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub entry: Option<Entry>,
    /// Along its entry's road, the stretch its front faces (arc lengths, the lesser first).
    pub front: Option<[f64; 2]>,
}

/// Whether (x, z) is on `p`'s pad: in its box.
pub fn on_pad(p: &SurfacePlot, x: f64, z: f64) -> bool {
    x >= p.x && x <= p.x + p.w && z >= p.z && z <= p.z + p.d
}

/// A pad stands no further than this (m) above or below its road at its entry.
pub const ENTRY_MAX: f64 = 1.0;
/// How many times the pads are set again to meet their neighbours'.
const PAD_PASSES: usize = 8;
/// Pads touching each other are kept this near (m).
pub const PAD_STEP: f64 = 0.25;

/// A road's solved height: its samples (arc length, where they stand, the land there, the height).
#[derive(Clone, Debug)]
struct Profile {
    len: f64,
    s: Vec<f32>,
    x: Vec<f32>,
    z: Vec<f32>,
    ground: Vec<f32>,
    y: Vec<f32>,
    /// The lowest its height may be (a bridge's deck, an overpass clear of the road below), -Infinity elsewhere.
    floor: Vec<f32>,
    /// Held by a junction (1): not smoothed.
    pin: Vec<u8>,
    grade: f64,
}

/// A road at a junction or a join: where along it, and the samples held at the junction's height (-1: none).
#[derive(Clone, Copy, Debug)]
struct Attach {
    road: usize,
    s: f64,
    from: i64,
    to: i64,
    car: bool,
    through: bool,
    merge: bool,
}

/// Where roads meet: a junction (three or more arms for cars: `hold`) or a join.
#[derive(Clone, Debug)]
struct Node {
    x: f64,
    z: f64,
    atts: Vec<Attach>,
    hold: bool,
    y: f64,
}

/// A junction's arm as solved: its road and how far along it it is held (arc lengths).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceArm {
    pub road: usize,
    pub from: f64,
    pub to: f64,
}

/// A junction as solved: where it is, its height, and its roads with how far along each it is held.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceJunction {
    pub x: f64,
    pub z: f64,
    pub y: f64,
    pub arms: Vec<SurfaceArm>,
}

/// A road passing over another on a deck: where, along each, and their heights there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SurfaceCrossing {
    pub over: usize,
    pub s: f64,
    pub under: usize,
    pub s_under: f64,
    pub x: f64,
    pub z: f64,
    pub y_over: f64,
    pub y_under: f64,
}

/// A road held clear over another: its samples over the road below, and where along that each is (m).
#[derive(Clone, Debug)]
struct Over {
    road: usize,
    under: usize,
    s: f64,
    s_under: f64,
    samples: Vec<(usize, f64)>,
}

/// What a re-solve changed: the roads and pads whose heights moved, and the samples of the graded land that did.
#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceChange {
    pub roads: Vec<usize>,
    pub plots: Vec<usize>,
    pub rect: Option<LandRect>,
}

/// A motorway carriageway's other, and where along that each of its samples is beside it (NaN: none beside it).
#[derive(Clone, Debug)]
struct Pair {
    road: usize,
    s: Vec<f32>,
}

/// `Math.max(a, b)`: NaN if either is, +0 over -0.
pub(crate) fn jmax(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a > b || (a == b && b.is_sign_negative()) {
        a
    } else {
        b
    }
}
/// `Math.min(a, b)`: NaN if either is, -0 under +0.
pub(crate) fn jmin(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else if a < b || (a == b && a.is_sign_negative()) {
        a
    } else {
        b
    }
}
fn clamp01(v: f64) -> f64 {
    jmax(0.0, jmin(1.0, v))
}

/// The surface of a world's built land and the land graded round it (see the file's comment). Cloned to share it (the
/// landscape's handed to the street: one surface for the land and what stands on it).
#[derive(Clone)]
pub struct BuiltSurface<'a> {
    pub cols: usize,
    pub rows: usize,
    /// The land it is solved on: a stroke changes it in place, then `update`.
    pub land: Land,
    pub roads: &'a [RoadPlan],
    pub plots: Vec<SurfacePlot>,
    pub junctions: Vec<JunctionPlan>,
    pub bank: f64,
    /// The graded land (m) at every sample: what the terrain is drawn from.
    pub conformed: Vec<f32>,
    /// Under a deck's dry reach, the graded land held down under its stone was this (m; NaN elsewhere).
    held: Vec<f32>,
    profiles: Vec<Profile>,
    pads: Vec<f64>,
    /// Each lot's road's height at its entry (NaN: none).
    entries: Vec<f64>,
    touching: Vec<Vec<usize>>,
    nodes: Vec<Node>,
    built_y: Vec<f32>,
    kind: Vec<u8>,
    index: RoadIndex<'a>,
    lens: Vec<Vec<f64>>,
    lot_grid: HashMap<i64, Vec<usize>>,
    versions: HashMap<i64, u32>,
    widest: f64,
    apart: bool,
    joins: Vec<usize>,
    raised: Vec<Vec<[f64; 2]>>,
    decks: Vec<Vec<[f64; 2]>>,
    overs: Vec<Over>,
    pairs: Vec<Option<Pair>>,
    deep: Option<Vec<u8>>,
    moved: u32,
    sigs: OnceCell<HashMap<i64, u32>>,
}

fn cell_key(cx: f64, cz: f64) -> i64 {
    (cx * 65536.0 + cz) as i64
}

impl<'a> BuiltSurface<'a> {
    /// The surface of `roads` and `plots` on `land` (`bank`: usually 0.5).
    pub fn new(
        land: Land,
        roads: &'a [RoadPlan],
        plots: Vec<SurfacePlot>,
        junctions: Vec<JunctionPlan>,
        bank: f64,
    ) -> Self {
        let cols = land.cols as usize;
        let rows = land.rows as usize;
        let index = RoadIndex::new(roads);
        let widest = roads.iter().fold(0.0, |m, r| jmax(m, r.width));
        let lens: Vec<Vec<f64>> = roads.iter().map(|r| lengths(&r.points)).collect();
        let raised = roads.iter().map(raised_spans).collect();
        let decks = roads.iter().map(deck_spans).collect();
        let profiles = roads
            .iter()
            .enumerate()
            .map(|(i, r)| {
                sample_line(
                    &r.points,
                    &lens[i],
                    grade(r.kind.unwrap_or(RoadKind::Street)),
                )
            })
            .collect();
        let n = cols * rows;
        let mut me = BuiltSurface {
            cols,
            rows,
            land,
            roads,
            plots,
            junctions,
            bank,
            conformed: vec![0.0; n],
            held: vec![f32::NAN; n],
            profiles,
            pads: Vec::new(),
            entries: Vec::new(),
            touching: Vec::new(),
            nodes: Vec::new(),
            built_y: vec![0.0; n],
            kind: vec![0; n],
            index,
            lens,
            lot_grid: HashMap::new(),
            versions: HashMap::new(),
            widest,
            apart: false,
            joins: Vec::new(),
            raised,
            decks,
            overs: Vec::new(),
            pairs: Vec::new(),
            deep: None,
            moved: 0,
            sigs: OnceCell::new(),
        };
        me.overs = me.find_overs();
        me.pairs = me.find_pairs();
        me.nodes = me.find_nodes();
        me.joins = vec![0; roads.len()];
        for node in &me.nodes {
            let mut seen: Vec<usize> = Vec::new();
            for a in &node.atts {
                if !seen.contains(&a.road) {
                    seen.push(a.road);
                    me.joins[a.road] += 1;
                }
            }
        }
        for (i, p) in me.plots.iter().enumerate() {
            let mut cz = (p.z / LOT_CELL).floor();
            while cz <= ((p.z + p.d) / LOT_CELL).floor() {
                let mut cx = (p.x / LOT_CELL).floor();
                while cx <= ((p.x + p.w) / LOT_CELL).floor() {
                    me.lot_grid.entry(cell_key(cx, cz)).or_default().push(i);
                    cx += 1.0;
                }
                cz += 1.0;
            }
        }
        me.pads = vec![0.0; me.plots.len()];
        me.entries = vec![0.0; me.plots.len()];
        me.touching = me
            .plots
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let mut out: Vec<usize> = Vec::new();
                let mut cz = ((p.z - LAND_CELL) / LOT_CELL).floor();
                while cz <= ((p.z + p.d + LAND_CELL) / LOT_CELL).floor() {
                    let mut cx = ((p.x - LAND_CELL) / LOT_CELL).floor();
                    while cx <= ((p.x + p.w + LAND_CELL) / LOT_CELL).floor() {
                        for &j in me
                            .lot_grid
                            .get(&cell_key(cx, cz))
                            .map(|v| v.as_slice())
                            .unwrap_or(&[])
                        {
                            let q = &me.plots[j];
                            if j != i
                                && jmax(jmax(q.x - (p.x + p.w), p.x - (q.x + q.w)), 0.0)
                                    <= LAND_CELL
                                && jmax(jmax(q.z - (p.z + p.d), p.z - (q.z + q.d)), 0.0)
                                    <= LAND_CELL
                                && !out.contains(&j)
                            {
                                out.push(j);
                            }
                        }
                        cx += 1.0;
                    }
                    cz += 1.0;
                }
                out.sort_unstable();
                out
            })
            .collect();
        me.solve();
        me
    }

    // ---- solving ------------------------------------------------------------------------------

    fn solve(&mut self) {
        self.solve_roads();
        self.solve_pads();
        self.solve_land();
    }

    fn solve_pads(&mut self) {
        let land = &self.land;
        let (cols, rows) = (self.cols as i64, self.rows as i64);
        let c = LAND_CELL;
        let n = self.plots.len();
        let mut middle = vec![0.0; n];
        let mut window = vec![0.0; 2 * n];
        for (i, p) in self.plots.iter().enumerate() {
            let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
            let jlo = 0.max((p.z / c).floor() as i64 + 1);
            let jhi = (rows - 1).min(((p.z + p.d) / c).ceil() as i64 - 1);
            for j in jlo..=jhi {
                let k0 = j * cols + 0.max((p.x / c).floor() as i64 + 1);
                let end = j * cols + (cols - 1).min(((p.x + p.w) / c).ceil() as i64 - 1);
                for k in k0..=end {
                    let k = k as usize;
                    if wet(land, k) {
                        continue;
                    }
                    lo = jmin(lo, land.h[k] as f64);
                    hi = jmax(hi, land.h[k] as f64);
                }
            }
            middle[i] = if lo <= hi {
                (lo + hi) / 200.0
            } else {
                height_at(land, p.x + p.w / 2.0, p.z + p.d / 2.0)
            };
            let (mut from, mut to) = (f64::NEG_INFINITY, f64::INFINITY);
            self.entries[i] = f64::NAN;
            if let Some(e) = p.entry {
                let ey = profile_y(&self.profiles[e.road], e.s);
                self.entries[i] = ey;
                (from, to) = (ey - ENTRY_MAX, ey + ENTRY_MAX);
                if let Some([s0, s1]) = p.front {
                    let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
                    let mut s = s0;
                    loop {
                        let y = profile_y(&self.profiles[e.road], s);
                        (low, high) = (jmin(low, y), jmax(high, y));
                        if s >= s1 {
                            break;
                        }
                        s = jmin(s1, s + PROFILE_STEP);
                    }
                    (from, to) = narrowed(from, to, high - RETAIN_MAX, low + RETAIN_MAX);
                }
            }
            window[2 * i] = from;
            window[2 * i + 1] = to;
            self.pads[i] = jmin(to, jmax(from, middle[i]));
        }
        for _ in 0..PAD_PASSES {
            for i in 0..n {
                let (mut from, mut to) = (window[2 * i], window[2 * i + 1]);
                for &j in &self.touching[i] {
                    (from, to) =
                        towards(from, to, self.pads[j] - PAD_STEP, self.pads[j] + PAD_STEP);
                }
                self.pads[i] = jmin(to, jmax(from, middle[i]));
            }
        }
    }
}

/// Whether arc length `s` is within one of `spans`.
fn within(spans: &[[f64; 2]], s: f64) -> bool {
    spans.iter().any(|&[s0, s1]| s >= s0 && s <= s1)
}

/// A sample beside a road, graded to the road's height, not sunk; a sample round a lot, graded to its pad.
const BESIDE: u8 = 3;
const SKIRT: u8 = 4;

/// [`from`, `to`] narrowed to [`lo`, `hi`] where they overlap (else as it was).
fn narrowed(from: f64, to: f64, lo: f64, hi: f64) -> (f64, f64) {
    let (a, b) = (jmax(from, lo), jmin(to, hi));
    if a <= b { (a, b) } else { (from, to) }
}

/// Window [`from`, `to`] narrowed to within [`lo`, `hi`]; where they don't meet, the end of the window nearest it.
fn towards(from: f64, to: f64, lo: f64, hi: f64) -> (f64, f64) {
    (jmin(jmax(from, lo), to), jmax(jmin(to, hi), from))
}

/// The land settled under what is built this many times at most after a stroke (`settle_cuts`), this many samples round what changed.
pub const SETTLE_PASSES: usize = 3;
const SETTLE_MARGIN: f64 = 6.0;
const SETTLE_SHORT: f64 = 0.4;
const NEAR8: [[f64; 2]; 8] = [
    [-1.0, -1.0],
    [0.0, -1.0],
    [1.0, -1.0],
    [-1.0, 0.0],
    [1.0, 0.0],
    [-1.0, 1.0],
    [0.0, 1.0],
    [1.0, 1.0],
];

/// Lots are filed for `at` by cells this wide (m).
const LOT_CELL: f64 = 16.0;

fn cm(m: f64) -> i16 {
    jmax(-32767.0, jmin(32767.0, js::round(m * 100.0))) as i16
}

fn join_rect(a: Option<LandRect>, b: Option<LandRect>) -> Option<LandRect> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => Some(LandRect {
            i0: a.i0.min(b.i0),
            j0: a.j0.min(b.j0),
            i1: a.i1.max(b.i1),
            j1: a.j1.max(b.j1),
        }),
    }
}

/// Whether sample `k` is under water.
fn wet(land: &Land, k: usize) -> bool {
    land.wl[k] != NONE && land.wl[k] > land.h[k]
}

/// The land's surface (m) for a road's first height: its ground, or `BRIDGE_CLEAR` over the water where it is wet.
fn surface_at(land: &Land, x: f64, z: f64) -> f64 {
    let (cols, rows) = (land.cols, land.rows);
    let fx = jmin(cols - 1.0, jmax(0.0, x / LAND_CELL));
    let fz = jmin(rows - 1.0, jmax(0.0, z / LAND_CELL));
    let i = jmin(fx.floor(), jmax(0.0, cols - 2.0));
    let j = jmin(fz.floor(), jmax(0.0, rows - 2.0));
    let (tx, tz) = (fx - i, fz - j);
    let (i1, j1) = (jmin(i + 1.0, cols - 1.0), jmin(j + 1.0, rows - 1.0));
    let v = |j: f64, i: f64| {
        let k = (j * cols + i) as usize;
        if land.wl[k] != NONE && land.wl[k] > land.h[k] {
            land.wl[k] as f64 + BRIDGE_CLEAR * 100.0
        } else {
            land.h[k] as f64
        }
    };
    let top = v(j, i) * (1.0 - tx) + v(j, i1) * tx;
    let bottom = v(j1, i) * (1.0 - tx) + v(j1, i1) * tx;
    (top * (1.0 - tz) + bottom * tz) / 100.0
}

/// The highest water (m) under (`x`, `z`) among the four samples round it; -Infinity if none is wet.
fn water_at(land: &Land, x: f64, z: f64) -> f64 {
    let (i, j) = ((x / LAND_CELL).floor(), (z / LAND_CELL).floor());
    let mut top = f64::NEG_INFINITY;
    for (a, b) in [(i, j), (i + 1.0, j), (i, j + 1.0), (i + 1.0, j + 1.0)] {
        if a < 0.0 || b < 0.0 || a >= land.cols || b >= land.rows {
            continue;
        }
        let k = (b * land.cols + a) as usize;
        if wet(land, k) {
            top = jmax(top, land.wl[k] as f64 / 100.0);
        }
    }
    top
}

/// Where two roads' middles cross: x, z, and each road with how far along it.
type Crossing = (f64, f64, Vec<(usize, f64)>);

#[cfg(test)]
pub(crate) mod tests;
