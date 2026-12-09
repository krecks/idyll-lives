//! Built land on a land that slopes: a port of web/src/render/shared/builtSurface.ts (G-03).
//!
//! The height of every road along it, of every lot, and of the land round them graded to meet them, all worked out
//! from a world's land (`land.rs`), its roads, its plots and its junctions, the same way wherever it is asked (the
//! generator bakes it into the land it makes, `land_follow::with_land`; the renderer works it out again when a world
//! loads). Nothing of it is stored. The TS file's comment says how roads, lots and the land round them are solved;
//! every step here is that one, to the bit: the TS's `Float32Array`s are `Vec<f32>` (each store rounds as
//! `Math.fround`), its numbers `f64`, and `Math.max`/`Math.min` keep JavaScript's NaN and signed-zero rules (`jmax`).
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

/// The surface of a world's built land and the land graded round it (see the file's comment). Cloned where the TS
/// shares one object (the landscape's handed to the street: one surface for the land and what stands on it).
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
    /// The surface of `roads` and `plots` on `land` (`bank`: the TS default is 0.5).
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

    // ---- what it answers ----------------------------------------------------------------------

    /// Road `road`'s height (m) `s` m along it (its ends' past them).
    pub fn road_y(&self, road: usize, s: f64) -> f64 {
        match self.profiles.get(road) {
            Some(p) => profile_y(p, s),
            None => 0.0,
        }
    }

    /// Lot `plot`'s pad (m).
    pub fn pad_y(&self, plot: usize) -> f64 {
        self.pads.get(plot).copied().unwrap_or(0.0)
    }

    /// The height (m) of lot `plot`'s road where its way in meets it; a lot off any road: its pad.
    pub fn entry_y(&self, plot: usize) -> f64 {
        let e = self.entries[plot];
        if e.is_finite() { e } else { self.pad_y(plot) }
    }

    /// The surface (m) at (`x`, `z`): a lot's pad, a road's height on a road, else the graded land.
    pub fn at(&self, x: f64, z: f64) -> f64 {
        if let Some(pad) = self.pad_at(x, z) {
            return pad;
        }
        if let Some((road, s)) = self.road_at(x, z) {
            return self.road_y(road, s);
        }
        self.land_at(x, z)
    }

    /// The pad (m) of the lot at (`x`, `z`), the highest where two touch; None: on no lot.
    pub fn pad_at(&self, x: f64, z: f64) -> Option<f64> {
        let mut pad = f64::NEG_INFINITY;
        for &i in self.lots_at(x, z) {
            if on_pad(&self.plots[i], x, z) {
                pad = jmax(pad, self.pads[i]);
            }
        }
        if pad > f64::NEG_INFINITY {
            Some(pad)
        } else {
            None
        }
    }

    fn lots_at(&self, x: f64, z: f64) -> &[usize] {
        self.lot_grid
            .get(&cell_key((x / LOT_CELL).floor(), (z / LOT_CELL).floor()))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
    }

    /// The graded land (m) at (`x`, `z`), between the samples round it.
    pub fn land_at(&self, x: f64, z: f64) -> f64 {
        let (cols, rows) = (self.cols as f64, self.rows as f64);
        let c = &self.conformed;
        let fx = jmin(cols - 1.0, jmax(0.0, x / LAND_CELL));
        let fz = jmin(rows - 1.0, jmax(0.0, z / LAND_CELL));
        let i = jmin(fx.floor(), jmax(0.0, cols - 2.0));
        let j = jmin(fz.floor(), jmax(0.0, rows - 2.0));
        let (tx, tz) = (fx - i, fz - j);
        let (i1, j1) = (jmin(i + 1.0, cols - 1.0), jmin(j + 1.0, rows - 1.0));
        let at = |j: f64, i: f64| c[(j * cols + i) as usize] as f64;
        let top = at(j, i) * (1.0 - tx) + at(j, i1) * tx;
        let bottom = at(j1, i) * (1.0 - tx) + at(j1, i1) * tx;
        top * (1.0 - tz) + bottom * tz
    }

    /// The road (and how far along it) whose surface holds (`x`, `z`): of those that do, the one whose middle is nearest.
    pub fn road_at(&self, x: f64, z: f64) -> Option<(usize, f64)> {
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in self.index.around(x, z, self.widest / 2.0) {
            if m.dist > self.roads[road].width / 2.0 || best.is_some_and(|b| b.2 <= m.dist) {
                continue;
            }
            if !self.raised[road].is_empty() && within(&self.raised[road], m.s) {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        best.map(|b| (b.0, b.1))
    }

    /// Whether road `road` is on a deck `s` m along it: over water or over the land.
    pub fn on_deck(&self, road: usize, s: f64) -> bool {
        self.decks
            .get(road)
            .is_some_and(|d| !d.is_empty() && within(d, s))
    }

    /// Whether road `road` is on an overpass `s` m along it.
    pub fn raised_at(&self, road: usize, s: f64) -> bool {
        self.raised
            .get(road)
            .is_some_and(|d| !d.is_empty() && within(d, s))
    }

    /// The ground (m) at (`x`, `z`) with every deck taken away: a lot's pad, a road's height where it lies on the land, else the graded land.
    pub fn ground_under(&self, x: f64, z: f64) -> f64 {
        if let Some(pad) = self.pad_at(x, z) {
            return pad;
        }
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in self.index.around(x, z, self.widest / 2.0) {
            if m.dist > self.roads[road].width / 2.0
                || best.is_some_and(|b| b.2 <= m.dist)
                || self.on_deck(road, m.s)
            {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        match best {
            Some((road, s, _)) => self.road_y(road, s),
            None => self.land_at(x, z),
        }
    }

    /// Every road passing over another on a deck, and how high each stands there.
    pub fn overpasses(&self) -> Vec<SurfaceCrossing> {
        self.overs
            .iter()
            .map(|o| {
                let p = point_at(&self.roads[o.road].points, o.s, &self.lens[o.road]).p;
                SurfaceCrossing {
                    over: o.road,
                    s: o.s,
                    under: o.under,
                    s_under: o.s_under,
                    x: p[0],
                    z: p[1],
                    y_over: self.road_y(o.road, o.s),
                    y_under: self.road_y(o.under, o.s_under),
                }
            })
            .collect()
    }

    /// The junctions (three or more ways for cars meeting), each at its one height.
    pub fn junction_heights(&self) -> Vec<SurfaceJunction> {
        self.nodes
            .iter()
            .filter(|n| n.hold)
            .map(|n| SurfaceJunction {
                x: n.x,
                z: n.z,
                y: n.y,
                arms: n
                    .atts
                    .iter()
                    .filter(|a| a.from >= 0)
                    .map(|a| SurfaceArm {
                        road: a.road,
                        from: self.profiles[a.road].s[a.from as usize] as f64,
                        to: self.profiles[a.road].s[a.to as usize] as f64,
                    })
                    .collect(),
            })
            .collect()
    }

    /// The heights road `road` was solved at (m), every `PROFILE_STEP` m along it from its start, its end last: (s, y).
    pub fn profile(&self, road: usize) -> (&[f32], &[f32]) {
        let p = &self.profiles[road];
        (&p.s, &p.y)
    }

    /// Whether `other` is this surface as solved (the same land, roads, pads and graded land): the TS's
    /// `standsOn` is one object, a clone here (`Clone`), so a copy solved apart from it is told by what it holds.
    pub fn solved_same(&self, other: &BuiltSurface) -> bool {
        fn bits<T: Copy + Into<f64>>(a: &[T], b: &[T]) -> bool {
            a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|(x, y)| (*x).into().to_bits() == (*y).into().to_bits())
        }
        self.roads == other.roads
            && self.land.h == other.land.h
            && bits(&self.pads, &other.pads)
            && bits(&self.entries, &other.entries)
            && bits(&self.conformed, &other.conformed)
            && self.roads_sig() == other.roads_sig()
    }

    /// How many updates have moved a road or a pad.
    pub fn moves(&self) -> u32 {
        self.moved
    }

    /// How many times the roads or the pads in street chunk `chunk` have moved (`update`).
    pub fn version(&self, chunk: f64) -> u32 {
        self.versions.get(&(chunk as i64)).copied().unwrap_or(0)
    }

    /// A hash of every height street chunk `chunk` stands on, to the millimetre (see the TS).
    pub fn chunk_sig(&self, chunk: f64) -> u32 {
        self.sigs
            .get_or_init(|| self.chunk_sigs())
            .get(&(chunk as i64))
            .copied()
            .unwrap_or(0)
    }

    /// A hash of every road's heights (to the millimetre).
    pub fn roads_sig(&self) -> u32 {
        let mut h = 0x811c_9dc5_u32 as i32;
        for p in &self.profiles {
            h = js::imul(h ^ p.y.len() as i32, 16777619);
            for &y in &p.y {
                h = js::imul(h ^ js::to_int32(js::round(y as f64 * 1000.0)), 16777619);
            }
        }
        h as u32
    }

    fn chunk_sigs(&self) -> HashMap<i64, u32> {
        let mut out: HashMap<i64, i32> = HashMap::new();
        let fnv = 0x811c_9dc5_u32 as i32;
        let add = |out: &mut HashMap<i64, i32>, c: f64, v: f64| {
            let e = out.entry(c as i64).or_insert(fnv);
            *e = js::imul(*e ^ js::to_int32(js::round(v * 1000.0)), 16777619);
        };
        let reach = self.widest / 2.0 + PROFILE_STEP;
        for p in &self.profiles {
            for i in 0..p.y.len() {
                let (x, z) = (p.x[i] as f64, p.z[i] as f64);
                for c in chunks_in(x - reach, z - reach, x + reach, z + reach) {
                    add(&mut out, c, p.y[i] as f64);
                }
            }
        }
        for (i, p) in self.plots.iter().enumerate() {
            for c in chunks_in(
                p.x - LAND_CELL,
                p.z - LAND_CELL,
                p.x + p.w + LAND_CELL,
                p.z + p.d + LAND_CELL,
            ) {
                add(&mut out, c, self.pads[i]);
            }
        }
        let (cols, rows) = (self.cols as i64, self.rows as i64);
        let per = (CHUNK / LAND_CELL) as i64;
        let mut cj = 0;
        while cj * per < rows {
            let mut ci = 0;
            while ci * per < cols {
                let c = chunk_at((ci as f64) * CHUNK, (cj as f64) * CHUNK);
                let mut h = out.get(&(c as i64)).copied().unwrap_or(fnv);
                for j in 0.max(cj * per - 1)..=(rows - 1).min((cj + 1) * per + 1) {
                    for i in 0.max(ci * per - 1)..=(cols - 1).min((ci + 1) * per + 1) {
                        let k = (j * cols + i) as usize;
                        h = js::imul(
                            h ^ js::to_int32(js::round(self.conformed[k] as f64 * 1000.0)),
                            16777619,
                        );
                    }
                }
                out.insert(c as i64, h);
                ci += 1;
            }
            cj += 1;
        }
        out.into_iter().map(|(c, h)| (c, h as u32)).collect()
    }

    /// The land with the built land graded into it (cm, as `Land.h`); water left as it is.
    pub fn graded(&self) -> Vec<i16> {
        let n = self.cols * self.rows;
        let mut out = vec![0_i16; n];
        for (k, o) in out.iter_mut().enumerate() {
            *o = if wet(&self.land, k) {
                self.land.h[k]
            } else {
                cm(if self.kind[k] != 0 {
                    self.built_y[k] as f64
                } else if self.held[k].is_nan() {
                    self.conformed[k] as f64
                } else {
                    self.held[k] as f64
                })
            };
        }
        out
    }

    /// Solves it all again from the land as it is now (after a stroke changed `self.land`): what moved.
    pub fn update(&mut self, _rect: &LandRect) -> SurfaceChange {
        let old_y: Vec<Vec<f32>> = self.profiles.iter().map(|p| p.y.clone()).collect();
        let old_pads = self.pads.clone();
        let old_land = self.conformed.clone();
        self.solve();
        self.sigs = OnceCell::new();
        let mut bumped: Vec<f64> = Vec::new();
        let mut roads: Vec<usize> = Vec::new();
        for (r, p) in self.profiles.iter().enumerate() {
            let mut moved = false;
            for i in 0..p.y.len() {
                if (p.y[i] as f64 - old_y[r][i] as f64).abs() <= MOVED {
                    continue;
                }
                moved = true;
                bumped.push(chunk_at(p.x[i] as f64, p.z[i] as f64));
            }
            if moved {
                roads.push(r);
            }
        }
        let mut plots: Vec<usize> = Vec::new();
        for (i, &y) in self.pads.iter().enumerate() {
            if (y - old_pads[i]).abs() <= MOVED {
                continue;
            }
            plots.push(i);
            let p = &self.plots[i];
            bumped.extend(chunks_in(p.x, p.z, p.x + p.w, p.z + p.d));
        }
        let mut seen: HashSet<i64> = HashSet::new();
        for c in bumped {
            if seen.insert(c as i64) {
                *self.versions.entry(c as i64).or_insert(0) += 1;
            }
        }
        if !roads.is_empty() || !plots.is_empty() {
            self.moved += 1;
        }
        let mut rect: Option<LandRect> = None;
        for k in 0..old_land.len() {
            if (old_land[k] as f64 - self.conformed[k] as f64).abs() <= MOVED {
                continue;
            }
            let (i, j) = ((k % self.cols) as f64, (k / self.cols) as f64);
            rect = Some(match rect {
                Some(r) => LandRect {
                    i0: r.i0.min(i),
                    j0: r.j0.min(j),
                    i1: r.i1.max(i + 1.0),
                    j1: r.j1.max(j + 1.0),
                },
                None => LandRect {
                    i0: i,
                    j0: j,
                    i1: i + 1.0,
                    j1: j + 1.0,
                },
            });
        }
        SurfaceChange { roads, plots, rect }
    }

    /// The land under and round what is built kept within reach of it after the earth brushes changed it in `rect`
    /// (see the TS): changes `self.land` in place; the samples it changed (None: none) and what moved in all.
    /// `passes`: the TS default is `SETTLE_PASSES`.
    pub fn settle_cuts(
        &mut self,
        rect: &LandRect,
        passes: usize,
        before: Option<&[i16]>,
    ) -> (Option<LandRect>, SurfaceChange) {
        let (cols, rows) = (self.cols as f64, self.rows as f64);
        let mut changed: Option<LandRect> = None;
        let mut window = *rect;
        let mut roads: Vec<usize> = Vec::new();
        let mut plots: Vec<usize> = Vec::new();
        let mut moved: Option<LandRect> = None;
        for pass in 0..=passes {
            let change = self.update(&window);
            roads.extend(change.roads);
            plots.extend(change.plots);
            moved = join_rect(moved, change.rect);
            if pass == passes {
                break;
            }
            let w = window;
            let m = SETTLE_MARGIN;
            let (i0, j0, i1, j1) = (
                jmax(0.0, w.i0 - m),
                jmax(0.0, w.j0 - m),
                jmin(cols, w.i1 + m),
                jmin(rows, w.j1 + m),
            );
            let mut clamped: Option<LandRect> = None;
            let mut j = j0;
            while j < j1 {
                let mut i = i0;
                while i < i1 {
                    let (ii, jj) = (i, j);
                    i += 1.0;
                    let k = (jj * cols + ii) as usize;
                    if wet(&self.land, k) {
                        continue;
                    }
                    let mut reach = if self.deep.as_ref().is_some_and(|d| d[k] != 0) {
                        CUT_MAX_MOTORWAY
                    } else {
                        CUT_MAX
                    };
                    if self.kind[k] == 0 {
                        let mut n = 0;
                        while n < 8 && reach > RETAIN_MAX {
                            let (ni, nj) = (ii + NEAR8[n][0], jj + NEAR8[n][1]);
                            if ni >= 0.0
                                && nj >= 0.0
                                && ni < cols
                                && nj < rows
                                && self.kind[(nj * cols + ni) as usize] == 2
                            {
                                reach = RETAIN_MAX;
                            }
                            n += 1;
                        }
                    }
                    let g = if self.held[k].is_nan() {
                        self.conformed[k]
                    } else {
                        self.held[k]
                    } as f64;
                    let h = self.land.h[k] as f64 / 100.0;
                    let had = before.map_or(0.0, |b| (b[k] as f64 / 100.0 - g).abs());
                    if h <= g + jmax(reach, had) + 0.005 && h >= g - jmax(reach, had) - 0.005 {
                        continue;
                    }
                    let to = jmax(reach * SETTLE_SHORT, had);
                    self.land.h[k] = cm(jmin(g + to, jmax(g - to, h)));
                    clamped = join_rect(
                        clamped,
                        Some(LandRect {
                            i0: ii,
                            j0: jj,
                            i1: ii + 1.0,
                            j1: jj + 1.0,
                        }),
                    );
                }
                j += 1.0;
            }
            let Some(c) = clamped else { break };
            changed = join_rect(changed, Some(c));
            window = join_rect(Some(window), Some(c)).unwrap();
        }
        roads.sort_unstable();
        roads.dedup();
        plots.sort_unstable();
        plots.dedup();
        (
            changed,
            SurfaceChange {
                roads,
                plots,
                rect: moved,
            },
        )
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

    /// Where the roads meet (see the TS's `findNodes`).
    fn find_nodes(&self) -> Vec<Node> {
        let (roads, lens) = (self.roads, &self.lens);
        struct Found {
            x: f64,
            z: f64,
            atts: Vec<(usize, f64)>,
        }
        let mut found: Vec<Found> = Vec::new();
        let widest = self.widest;
        for (i, r) in roads.iter().enumerate() {
            if r.points.len() < 2 {
                continue;
            }
            let big_l = *lens[i].last().unwrap();
            if r.ends[0] == RoadEnd::Loop {
                found.push(Found {
                    x: r.points[0][0],
                    z: r.points[0][1],
                    atts: vec![(i, 0.0), (i, big_l)],
                });
                continue;
            }
            for (k, s) in [(0, 0.0), (r.points.len() - 1, big_l)] {
                let [x, z] = r.points[k];
                for (q, m) in self.index.around(x, z, widest / 2.0 + JOIN_MARGIN) {
                    if q == i || m.dist > jmax(roads[q].width, r.width) / 2.0 + JOIN_MARGIN {
                        continue;
                    }
                    let p = point_at(&roads[q].points, m.s, &lens[q]).p;
                    found.push(Found {
                        x: p[0],
                        z: p[1],
                        atts: vec![(i, s), (q, m.s)],
                    });
                }
            }
        }
        for (x, z, atts) in self.crossings() {
            found.push(Found { x, z, atts });
        }
        let mut parent: Vec<usize> = (0..found.len()).collect();
        fn root(parent: &mut [usize], i: usize) -> usize {
            if parent[i] == i {
                return i;
            }
            let r = root(parent, parent[i]);
            parent[i] = r;
            r
        }
        for a in 0..found.len() {
            for b in a + 1..found.len() {
                if pmath::hypot(found[a].x - found[b].x, found[a].z - found[b].z) <= NODE_MERGE {
                    let rb = root(&mut parent, b);
                    let ra = root(&mut parent, a);
                    parent[rb] = ra;
                }
            }
        }
        // (A `Map` by root, in the order the roots are first met.)
        let mut group_of: HashMap<usize, usize> = HashMap::new();
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for i in 0..found.len() {
            let r = root(&mut parent, i);
            match group_of.get(&r) {
                Some(&g) => groups[g].push(i),
                None => {
                    group_of.insert(r, groups.len());
                    groups.push(vec![i]);
                }
            }
        }
        struct Raw {
            x: f64,
            z: f64,
            atts: Vec<(usize, f64)>,
            reach: HashMap<usize, f64>,
        }
        let mut raw: Vec<Raw> = Vec::new();
        for list in &groups {
            let mut atts: Vec<(usize, f64)> = Vec::new();
            for &f in list {
                for &(road, s) in &found[f].atts {
                    let big_l = *lens[road].last().unwrap();
                    let had = atts
                        .iter()
                        .position(|&(r, t)| r == road && (t - s).abs() <= NODE_MERGE);
                    match had {
                        None => atts.push((road, s)),
                        Some(h) if s < END_NEAR || s > big_l - END_NEAR => atts[h] = (road, s),
                        _ => {}
                    }
                }
            }
            let x = list.iter().fold(0.0, |a, &f| a + found[f].x) / list.len() as f64;
            let z = list.iter().fold(0.0, |a, &f| a + found[f].z) / list.len() as f64;
            raw.push(Raw {
                x,
                z,
                atts,
                reach: HashMap::new(),
            });
        }
        for j in &self.junctions {
            let at = match raw
                .iter()
                .position(|n| pmath::hypot(n.x - j.x, n.z - j.z) <= PLAN_MATCH)
            {
                Some(a) => a,
                None => {
                    let mut ids: Vec<usize> = Vec::new();
                    for a in &j.arms {
                        let r = a.road as usize;
                        if !ids.contains(&r) {
                            ids.push(r);
                        }
                    }
                    let atts = ids
                        .into_iter()
                        .filter(|&r| roads.get(r).is_some_and(|q| q.points.len() >= 2))
                        .map(|r| (r, nearest(&roads[r].points, j.x, j.z, Some(&lens[r])).s))
                        .collect();
                    raw.push(Raw {
                        x: j.x,
                        z: j.z,
                        atts,
                        reach: HashMap::new(),
                    });
                    raw.len() - 1
                }
            };
            for a in &j.arms {
                let e = raw[at].reach.entry(a.road as usize).or_insert(0.0);
                *e = jmax(*e, a.reach);
            }
        }
        raw.into_iter()
            .map(|mut n| {
                n.atts.retain(|&(r, _)| !self.draped(r));
                n
            })
            .filter(|n| n.atts.len() >= 2)
            .map(|n| self.node_of(n.x, n.z, &n.atts, &n.reach))
            .collect()
    }

    /// Whether roads `a` and `b` pass over or under each other without meeting.
    fn passes(&self, a: usize, b: usize) -> bool {
        let r = self.roads;
        r[a].crosses
            .as_ref()
            .is_some_and(|c| c.iter().any(|c| c.road as usize == b))
            || r[b]
                .crosses
                .as_ref()
                .is_some_and(|c| c.iter().any(|c| c.road as usize == a))
    }

    fn find_overs(&self) -> Vec<Over> {
        let (roads, lens, profiles) = (self.roads, &self.lens, &self.profiles);
        let mut out: Vec<Over> = Vec::new();
        for (road, r) in roads.iter().enumerate() {
            for c in r.crosses.as_deref().unwrap_or(&[]) {
                let cu = c.road as usize;
                let Some(under) = roads.get(cu) else { continue };
                if cu == road || under.points.len() < 2 || !within(&self.decks[road], c.s) {
                    continue;
                }
                let p = &profiles[road];
                let at = point_at(&r.points, c.s, &lens[road]).p;
                let s_under = nearest(&under.points, at[0], at[1], Some(&lens[cu])).s;
                let mut samples: Vec<(usize, f64)> = Vec::new();
                let (mut closest, mut best) = (None, f64::INFINITY);
                for i in 0..p.y.len() {
                    let off = (p.s[i] as f64 - c.s).abs();
                    if off > CROSS_REACH {
                        continue;
                    }
                    let m = nearest(&under.points, p.x[i] as f64, p.z[i] as f64, Some(&lens[cu]));
                    if m.dist <= under.width / 2.0 + CROSS_MARGIN + PROFILE_STEP {
                        samples.push((i, m.s));
                    } else if off < best {
                        (closest, best) = (Some(i), off);
                    }
                }
                if samples.is_empty()
                    && let Some(i) = closest
                {
                    samples.push((i, s_under));
                }
                out.push(Over {
                    road,
                    under: cu,
                    s: c.s,
                    s_under,
                    samples,
                });
            }
        }
        out
    }

    fn find_pairs(&self) -> Vec<Option<Pair>> {
        let roads = self.roads;
        let motor = |r: &RoadPlan| r.kind == Some(RoadKind::Motorway);
        if roads.iter().filter(|r| motor(r)).count() < 2 {
            return roads.iter().map(|_| None).collect();
        }
        roads
            .iter()
            .enumerate()
            .map(|(a, r)| {
                if !motor(r) {
                    return None;
                }
                let p = &self.profiles[a];
                let mut votes: Vec<(usize, usize)> = Vec::new();
                let near: Vec<Vec<(usize, Around)>> = (0..p.y.len())
                    .map(|i| self.index.around(p.x[i] as f64, p.z[i] as f64, PAIR_REACH))
                    .collect();
                for found in &near {
                    let (mut best, mut dist) = (None, PAIR_REACH);
                    for (b, m) in found {
                        if *b != a && motor(&roads[*b]) && m.dist < dist {
                            (best, dist) = (Some(*b), m.dist);
                        }
                    }
                    if let Some(b) = best {
                        match votes.iter_mut().find(|v| v.0 == b) {
                            Some(v) => v.1 += 1,
                            None => votes.push((b, 1)),
                        }
                    }
                }
                votes.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(&y.0)));
                let b = votes.first()?.0;
                let mut at = vec![f32::NAN; p.y.len()];
                for (i, found) in near.iter().enumerate() {
                    if let Some((_, m)) = found.iter().find(|f| f.0 == b)
                        && m.dist < PAIR_REACH
                    {
                        at[i] = m.s as f32;
                    }
                }
                Some(Pair { road: b, s: at })
            })
            .collect()
    }

    /// Where two roads' middles cross away from their ends (each road's segments filed by 8 m cell).
    fn crossings(&self) -> Vec<Crossing> {
        // (A `Map` by cell, in the order the cells are first filed.)
        let mut cell_of: HashMap<i64, usize> = HashMap::new();
        let mut cells: Vec<Vec<(usize, usize, f64)>> = Vec::new();
        for (road, r) in self.roads.iter().enumerate() {
            let ls = &self.lens[road];
            for k in 0..r.points.len().saturating_sub(1) {
                let ([ax, az], [bx, bz]) = (r.points[k], r.points[k + 1]);
                let mut cz = (jmin(az, bz) / 8.0).floor();
                while cz <= (jmax(az, bz) / 8.0).floor() {
                    let mut cx = (jmin(ax, bx) / 8.0).floor();
                    while cx <= (jmax(ax, bx) / 8.0).floor() {
                        let key = cell_key(cx, cz);
                        let seg = (road, k, ls[k]);
                        match cell_of.get(&key) {
                            Some(&c) => cells[c].push(seg),
                            None => {
                                cell_of.insert(key, cells.len());
                                cells.push(vec![seg]);
                            }
                        }
                        cx += 1.0;
                    }
                    cz += 1.0;
                }
            }
        }
        let mut out = Vec::new();
        let mut seen: HashSet<(usize, usize, usize, usize)> = HashSet::new();
        for list in &cells {
            for a in 0..list.len() {
                for b in a + 1..list.len() {
                    let (ra, ka, sa) = list[a];
                    let (rb, kb, sb) = list[b];
                    if ra == rb || self.passes(ra, rb) {
                        continue;
                    }
                    let key = if ra < rb {
                        (ra, ka, rb, kb)
                    } else {
                        (rb, kb, ra, ka)
                    };
                    if !seen.insert(key) {
                        continue;
                    }
                    let (p0, p1) = (self.roads[ra].points[ka], self.roads[ra].points[ka + 1]);
                    let (q0, q1) = (self.roads[rb].points[kb], self.roads[rb].points[kb + 1]);
                    let (dx, dz, ex, ez) =
                        (p1[0] - p0[0], p1[1] - p0[1], q1[0] - q0[0], q1[1] - q0[1]);
                    let det = dx * ez - dz * ex;
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let t = ((q0[0] - p0[0]) * ez - (q0[1] - p0[1]) * ex) / det;
                    let u = ((q0[0] - p0[0]) * dz - (q0[1] - p0[1]) * dx) / det;
                    if !(0.0..=1.0).contains(&t) || !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let (s1, s2) = (sa + t * pmath::hypot(dx, dz), sb + u * pmath::hypot(ex, ez));
                    let (l1, l2) = (
                        *self.lens[ra].last().unwrap(),
                        *self.lens[rb].last().unwrap(),
                    );
                    if s1 < END_NEAR || s1 > l1 - END_NEAR || s2 < END_NEAR || s2 > l2 - END_NEAR {
                        continue;
                    }
                    out.push((p0[0] + dx * t, p0[1] + dz * t, vec![(ra, s1), (rb, s2)]));
                }
            }
        }
        out
    }

    fn node_of(
        &self,
        x: f64,
        z: f64,
        list: &[(usize, f64)],
        planned: &HashMap<usize, f64>,
    ) -> Node {
        let (roads, profiles) = (self.roads, &self.profiles);
        let mut atts: Vec<Attach> = list
            .iter()
            .map(|&(road, s)| {
                let r = &roads[road];
                let big_l = profiles[road].len;
                let ring = r.ends[0] == RoadEnd::Loop;
                let through = !ring && s >= END_NEAR && s <= big_l - END_NEAR;
                let merge = !through && r.ends[if s < END_NEAR { 0 } else { 1 }] == RoadEnd::Merge;
                Attach {
                    road,
                    s,
                    from: -1,
                    to: -1,
                    car: r.kind != Some(RoadKind::Trail),
                    through,
                    merge,
                }
            })
            .collect();
        let arms: usize = atts
            .iter()
            .map(|a| {
                if a.car && !a.merge {
                    if a.through { 2 } else { 1 }
                } else {
                    0
                }
            })
            .sum();
        let hold = arms >= 3;
        let copy = atts.clone();
        for (ai, a) in atts.iter_mut().enumerate() {
            let p = &profiles[a.road];
            let n = p.y.len() as i64;
            if n == 0 {
                continue;
            }
            let below = 0.max((n - 1).min((a.s / PROFILE_STEP).floor() as i64));
            let above = (n - 1).min(if a.s >= p.len { n - 1 } else { below + 1 });
            let at = if a.s < END_NEAR {
                0
            } else if a.s > p.len - END_NEAR {
                n - 1
            } else {
                -1
            };
            if hold {
                let half = copy
                    .iter()
                    .enumerate()
                    .filter(|(oi, o)| *oi != ai && o.car)
                    .fold(0.0, |m, (_, o)| jmax(m, carriageway(&roads[o.road]) / 2.0));
                let q = if at >= 0 { at } else { below } as usize;
                let off = pmath::hypot(p.x[q] as f64 - x, p.z[q] as f64 - z);
                let reach = jmax(
                    0.0,
                    jmax(
                        half + KERB_RETURN + CROSSWALK,
                        planned.get(&a.road).copied().unwrap_or(0.0),
                    ) - off,
                );
                let fwd = a.through || at == 0;
                let back = a.through || at == n - 1;
                let lo = if back { a.s - reach } else { a.s };
                let hi = if fwd { a.s + reach } else { a.s };
                let (mut from, mut to) = (n, -1);
                for i in 0..n {
                    let si = p.s[i as usize] as f64;
                    if si < lo - 1e-4 || si > hi + 1e-4 {
                        continue;
                    }
                    from = from.min(i);
                    to = to.max(i);
                }
                if at >= 0 {
                    (from, to) = (from.min(at), to.max(at));
                } else {
                    (from, to) = (from.min(below), to.max(above));
                }
                a.from = from;
                a.to = to;
            } else if at >= 0 {
                a.from = at;
                a.to = at;
            } else {
                (a.from, a.to) = (below, above);
            }
        }
        Node {
            x,
            z,
            atts,
            hold,
            y: 0.0,
        }
    }

    fn solve_roads(&mut self) {
        let roads = self.roads;
        for road in 0..self.profiles.len() {
            let draped = self.draped(road);
            let land = &self.land;
            let p = &mut self.profiles[road];
            let n = p.y.len();
            p.pin.fill(0);
            p.floor.fill(f32::NEG_INFINITY);
            if draped {
                for i in 0..n {
                    let v = height_at(land, p.x[i] as f64, p.z[i] as f64) as f32;
                    p.ground[i] = v;
                    p.y[i] = v;
                }
                continue;
            }
            ground_of(p, land);
            for span in bridge_spans(&roads[road]) {
                let mut level = f64::NEG_INFINITY;
                for i in 0..n {
                    let s = p.s[i] as f64;
                    if s >= span[0] && s <= span[1] {
                        level = jmax(level, water_at(land, p.x[i] as f64, p.z[i] as f64));
                    }
                }
                if level > f64::NEG_INFINITY {
                    let hump = jmin(HUMP_MOST, HUMP * (span[1] - span[0]));
                    for i in 0..n {
                        let s = p.s[i] as f64;
                        if s < span[0] || s > span[1] {
                            continue;
                        }
                        p.floor[i] = (level
                            + BRIDGE_CLEAR
                            + hump
                                * pmath::sin(
                                    (std::f64::consts::PI * (s - span[0])) / (span[1] - span[0]),
                                )) as f32;
                    }
                }
            }
        }
        for node in &self.nodes {
            for a in &node.atts {
                if a.from >= 0 {
                    self.profiles[a.road].pin[a.from as usize..=a.to as usize].fill(1);
                }
            }
        }
        let decks: Vec<Vec<f32>> = if self.overs.is_empty() {
            Vec::new()
        } else {
            self.profiles.iter().map(|p| p.floor.clone()).collect()
        };
        let merges: Vec<usize> = (0..self.nodes.len())
            .filter(|&n| self.nodes[n].atts.iter().any(|a| a.merge))
            .collect();
        let solid: Vec<usize> = (0..self.profiles.len())
            .filter(|&r| !self.draped(r))
            .collect();
        let mut scratch = vec![0.0_f32; self.profiles.iter().map(|p| p.y.len()).max().unwrap_or(0)];
        self.clear(&decks);
        self.tiered();
        for _ in 0..PASSES {
            for &r in &solid {
                settle_pass(&mut self.profiles[r], &mut scratch);
            }
            self.clear(&decks);
            self.pair_up();
            for n in 0..self.nodes.len() {
                self.join(n);
            }
            for &r in &solid {
                lift(&mut self.profiles[r]);
            }
        }
        self.tiered();
        for &r in &solid {
            lift(&mut self.profiles[r]);
        }
        self.clear(&decks);
        self.pair_up();
        for &r in &solid {
            lift(&mut self.profiles[r]);
        }
        for r in 0..self.profiles.len() {
            if !self.draped(r)
                && (self.pairs[r].is_some() || self.overs.iter().any(|o| o.road == r))
            {
                ramp_up(&mut self.profiles[r]);
            }
        }
        // (Each ramp's end at its carriageway's height once more, the ramp on from it brought within its grade: the lifts
        // since moved them apart. The carriageway left as it is: held level there, it would step up or down either side.)
        for n in merges {
            let atts = self.nodes[n].atts.clone();
            let ways: Vec<(usize, usize, Vec<f32>)> = atts
                .iter()
                .filter(|a| !a.merge && a.from >= 0)
                .map(|a| {
                    let (from, to) = (a.from as usize, a.to as usize);
                    (a.road, from, self.profiles[a.road].y[from..=to].to_vec())
                })
                .collect();
            self.join(n);
            for (road, from, was) in ways {
                self.profiles[road].y[from..from + was.len()].copy_from_slice(&was);
            }
            for a in atts.iter().filter(|a| a.merge && a.from >= 0) {
                ease_out(&mut self.profiles[a.road], a.from as usize, a.to as usize);
            }
        }
    }

    fn clear(&mut self, decks: &[Vec<f32>]) {
        if !self.overs.is_empty() {
            self.clear_over(decks);
        }
    }

    fn clear_over(&mut self, decks: &[Vec<f32>]) {
        for r in 0..self.profiles.len() {
            if self.pairs[r].is_some() || self.overs.iter().any(|o| o.road == r) {
                self.profiles[r].floor.copy_from_slice(&decks[r]);
            }
        }
        for o in 0..self.overs.len() {
            for k in 0..self.overs[o].samples.len() {
                let (i, s) = self.overs[o].samples[k];
                let v = self.road_y(self.overs[o].under, s) + CROSS_CLEAR;
                let f = &mut self.profiles[self.overs[o].road].floor;
                f[i] = jmax(f[i] as f64, v) as f32;
            }
        }
        let floor_at = |profiles: &[Profile], road: usize, s: f64| {
            let n = profiles[road].s.len() as i64;
            let i = 0.max((n - 1).min((s / PROFILE_STEP).floor() as i64));
            let was = &profiles[road].floor;
            jmax(
                was[i as usize] as f64,
                was[(n - 1).min(i + 1) as usize] as f64,
            )
        };
        let shared: Vec<Option<Vec<f32>>> = self
            .pairs
            .iter()
            .enumerate()
            .map(|(a, pair)| {
                let pair = pair.as_ref()?;
                let mut f = self.profiles[a].floor.clone();
                for i in 0..f.len() {
                    if !pair.s[i].is_nan() {
                        f[i] = jmax(
                            f[i] as f64,
                            floor_at(&self.profiles, pair.road, pair.s[i] as f64),
                        ) as f32;
                    }
                }
                Some(f)
            })
            .collect();
        for (a, f) in shared.into_iter().enumerate() {
            if let Some(f) = f {
                self.profiles[a].floor = f;
            }
        }
    }

    fn pair_up(&mut self) {
        if !self.pairs.iter().any(|p| p.is_some()) {
            return;
        }
        let next: Vec<Option<Vec<f32>>> = self
            .pairs
            .iter()
            .enumerate()
            .map(|(a, pair)| {
                let pair = pair.as_ref()?;
                let mut y = self.profiles[a].y.clone();
                for i in 0..y.len() {
                    if !pair.s[i].is_nan() {
                        y[i] =
                            ((y[i] as f64 + self.road_y(pair.road, pair.s[i] as f64)) / 2.0) as f32;
                    }
                }
                Some(y)
            })
            .collect();
        for (a, y) in next.into_iter().enumerate() {
            if let Some(y) = y {
                self.profiles[a].y = y;
            }
        }
    }

    fn draped(&self, road: usize) -> bool {
        self.roads[road].kind == Some(RoadKind::Trail)
    }

    fn tier(&self, road: usize) -> u8 {
        let r = &self.roads[road];
        if r.kind == Some(RoadKind::Trail) {
            return 0;
        }
        if r.kind == Some(RoadKind::Country) && (self.apart || self.joins[road] < 2) {
            2
        } else {
            1
        }
    }

    fn tiered(&mut self) {
        let was: Vec<Vec<f32>> = self.profiles.iter().map(|p| p.y.clone()).collect();
        self.apart = false;
        self.within_grades(|me, r| me.tier(r) == 1);
        let town = |me: &Self, r: usize| {
            !matches!(
                me.roads[r].kind.unwrap_or(RoadKind::Street),
                RoadKind::Country | RoadKind::Motorway | RoadKind::Ramp
            ) && !me.draped(r)
        };
        let moved = (0..self.profiles.len()).any(|r| {
            town(self, r)
                && self.profiles[r]
                    .y
                    .iter()
                    .zip(&was[r])
                    .any(|(y, w)| (*y as f64 - *w as f64).abs() > TOWN_GIVE)
        });
        if moved {
            self.apart = true;
            for r in 0..self.profiles.len() {
                if !town(self, r) {
                    self.profiles[r].y.copy_from_slice(&was[r]);
                } else {
                    let p = &mut self.profiles[r];
                    for i in 0..p.y.len() {
                        let w = was[r][i] as f64;
                        p.y[i] = (w + jmax(-TOWN_GIVE, jmin(TOWN_GIVE, p.y[i] as f64 - w))) as f32;
                    }
                }
            }
            self.within_grades(|me, r| me.tier(r) == 1);
        }
        let mut fixed: Vec<Vec<u8>> = (0..self.profiles.len())
            .map(|r| vec![u8::from(self.tier(r) == 1); self.profiles[r].y.len()])
            .collect();
        let mut settled = vec![0_u8; self.nodes.len()];
        let mut touching: Vec<Vec<usize>> = vec![Vec::new(); self.profiles.len()];
        for (n, node) in self.nodes.iter().enumerate() {
            for a in &node.atts {
                touching[a.road].push(n);
            }
        }
        // `road` None: its streets' and lanes'.
        let settle = |me: &mut Self,
                      fixed: &mut [Vec<u8>],
                      settled: &mut [u8],
                      n: usize,
                      road: Option<usize>| {
            let picks = |me: &Self, a: &Attach| match road {
                Some(r) => a.road == r,
                None => me.tier(a.road) == 1,
            };
            let node = &me.nodes[n];
            let merging = node.atts.iter().any(|a| a.merge)
                && node.atts.iter().any(|a| !a.merge && picks(me, a));
            let (mut sum, mut count) = (0.0, 0);
            for a in &node.atts {
                if a.from < 0 || !picks(me, a) || (merging && a.merge) {
                    continue;
                }
                for i in a.from..=a.to {
                    sum += me.profiles[a.road].y[i as usize] as f64;
                }
                count += a.to - a.from + 1;
            }
            if count == 0 {
                return;
            }
            settled[n] = 1;
            let y = sum / count as f64;
            me.nodes[n].y = y;
            for k in 0..me.nodes[n].atts.len() {
                let a = me.nodes[n].atts[k];
                if a.from < 0 {
                    continue;
                }
                me.profiles[a.road].y[a.from as usize..=a.to as usize].fill(y as f32);
                fixed[a.road][a.from as usize..=a.to as usize].fill(1);
            }
        };
        for n in 0..self.nodes.len() {
            settle(self, &mut fixed, &mut settled, n, None);
        }
        for r in 0..self.profiles.len() {
            if self.tier(r) != 2 {
                continue;
            }
            within_road(&mut self.profiles[r], &fixed[r]);
            fixed[r].fill(1);
            for &n in &touching[r] {
                if settled[n] == 0 {
                    settle(self, &mut fixed, &mut settled, n, Some(r));
                }
            }
        }
    }

    fn within_grades(&mut self, only: impl Fn(&Self, usize) -> bool) {
        let mut base: Vec<usize> = Vec::new();
        let mut total = 0;
        for p in &self.profiles {
            base.push(total);
            total += p.y.len();
        }
        let size = total + self.nodes.len();
        let mut pairs: Vec<(usize, usize, f64)> = Vec::new();
        let only_r: Vec<bool> = (0..self.profiles.len()).map(|r| only(self, r)).collect();
        for (r, p) in self.profiles.iter().enumerate() {
            if only_r[r] {
                for i in 0..p.y.len().saturating_sub(1) {
                    pairs.push((
                        base[r] + i,
                        base[r] + i + 1,
                        p.grade * (p.s[i + 1] as f64 - p.s[i] as f64),
                    ));
                }
            }
        }
        for (n, node) in self.nodes.iter().enumerate() {
            for a in &node.atts {
                if only_r[a.road] && a.from >= 0 {
                    for i in a.from..=a.to {
                        pairs.push((total + n, base[a.road] + i as usize, 0.0));
                    }
                }
            }
        }
        let edges = adjacency(size, &pairs);
        let mut start = vec![0.0; size];
        for (r, p) in self.profiles.iter().enumerate() {
            for i in 0..p.y.len() {
                start[base[r] + i] = jmax(p.y[i] as f64, p.floor[i] as f64);
            }
        }
        let hub_of = |start: &mut Vec<f64>, sign: f64| {
            for (n, node) in self.nodes.iter().enumerate() {
                let mut v = sign * f64::INFINITY;
                for a in &node.atts {
                    if a.from < 0 || !only_r[a.road] {
                        continue;
                    }
                    for i in a.from..=a.to {
                        let s = start[base[a.road] + i as usize];
                        v = if sign > 0.0 { jmin(v, s) } else { jmax(v, s) };
                    }
                }
                start[total + n] = if v.is_finite() { v } else { 0.0 };
            }
        };
        hub_of(&mut start, 1.0);
        let upper = envelope(&start, &edges, 1.0);
        hub_of(&mut start, -1.0);
        let lower = envelope(&start, &edges, -1.0);
        let floors = if self.overs.is_empty() {
            None
        } else {
            let mut least = vec![f64::NEG_INFINITY; size];
            for (r, p) in self.profiles.iter().enumerate() {
                for i in 0..p.y.len() {
                    least[base[r] + i] = p.floor[i] as f64;
                }
            }
            Some(envelope(&least, &edges, -1.0))
        };
        for (r, p) in self.profiles.iter_mut().enumerate() {
            if !only_r[r] {
                continue;
            }
            for i in 0..p.y.len() {
                let mid = (upper[base[r] + i] + lower[base[r] + i]) / 2.0;
                p.y[i] = match &floors {
                    Some(f) => jmax(mid, f[base[r] + i]),
                    None => mid,
                } as f32;
            }
        }
    }

    fn join(&mut self, n: usize) {
        let node = &self.nodes[n];
        let first = node
            .atts
            .iter()
            .map(|a| self.tier(a.road))
            .min()
            .unwrap_or(0);
        let merging = node.atts.iter().any(|a| a.merge)
            && node
                .atts
                .iter()
                .any(|a| !a.merge && self.tier(a.road) == first);
        let (mut sum, mut count) = (0.0, 0);
        for a in node
            .atts
            .iter()
            .filter(|o| self.tier(o.road) == first && !(merging && o.merge))
        {
            if a.from < 0 {
                continue;
            }
            let y = &self.profiles[a.road].y;
            for i in a.from..=a.to {
                sum += y[i as usize] as f64;
            }
            count += a.to - a.from + 1;
        }
        let y = if count != 0 { sum / count as f64 } else { 0.0 };
        self.nodes[n].y = y;
        for k in 0..self.nodes[n].atts.len() {
            let a = self.nodes[n].atts[k];
            if a.from >= 0 {
                self.profiles[a.road].y[a.from as usize..=a.to as usize].fill(y as f32);
            }
        }
    }

    fn solve_land(&mut self) {
        let (cols, rows) = (self.cols, self.rows);
        let (colsf, rowsf) = (cols as f64, rows as f64);
        let n = cols * rows;
        self.built_y.fill(f32::NAN);
        self.kind.fill(0);
        let mut near = vec![f32::INFINITY; n];
        let mut ceiling = vec![f32::INFINITY; n];
        let c = LAND_CELL;
        let mut deep = if self.roads.iter().any(|r| is_separated(r.kind)) {
            Some(vec![0_u8; n])
        } else {
            None
        };
        for (road, r) in self.roads.iter().enumerate() {
            if self.draped(road) {
                continue;
            }
            let ls = &self.lens[road];
            let half = r.width / 2.0;
            let reach = half + c * std::f64::consts::SQRT_2;
            let spans = bridge_spans(r);
            let raised = &self.raised[road];
            let motor = u8::from(is_separated(r.kind));
            let waters: Vec<[f64; 2]> = spans
                .iter()
                .map(|span| {
                    let (mut from, mut to) = (f64::INFINITY, f64::NEG_INFINITY);
                    let mut s = span[0];
                    while s <= span[1] {
                        let p = point_at(&r.points, s, ls).p;
                        let k = jmin(rowsf - 1.0, jmax(0.0, js::round(p[1] / c))) * colsf
                            + jmin(colsf - 1.0, jmax(0.0, js::round(p[0] / c)));
                        if wet(&self.land, k as usize) {
                            (from, to) = (jmin(from, s), jmax(to, s));
                        }
                        s += 1.0;
                    }
                    if from <= to {
                        [from - DECK_DRY, to + DECK_DRY]
                    } else {
                        [f64::NEG_INFINITY, f64::INFINITY]
                    }
                })
                .collect();
            for k in 0..r.points.len().saturating_sub(1) {
                let (a, b) = (r.points[k], r.points[k + 1]);
                let (ax, az) = (a[0], a[1]);
                let (dx, dz) = (b[0] - ax, b[1] - az);
                let l2 = dx * dx + dz * dz;
                let l = l2.sqrt();
                let i0 = jmax(0.0, ((jmin(ax, b[0]) - reach) / c).ceil());
                let i1 = jmin(colsf - 1.0, ((jmax(ax, b[0]) + reach) / c).floor());
                let j0 = jmax(0.0, ((jmin(az, b[1]) - reach) / c).ceil());
                let j1 = jmin(rowsf - 1.0, ((jmax(az, b[1]) + reach) / c).floor());
                let mut j = j0;
                while j <= j1 {
                    let mut i = i0;
                    while i <= i1 {
                        let (ii, jj) = (i, j);
                        i += 1.0;
                        let px = ii * c - ax;
                        let pz = jj * c - az;
                        let t = if l2 > 0.0 {
                            clamp01((px * dx + pz * dz) / l2)
                        } else {
                            0.0
                        };
                        let ox = px - dx * t;
                        let oz = pz - dz * t;
                        let d = (ox * ox + oz * oz).sqrt();
                        let at = (jj * colsf + ii) as usize;
                        if !raised.is_empty() {
                            let s = ls[k]
                                + (if l2 > 0.0 {
                                    (px * dx + pz * dz) / l2
                                } else {
                                    0.0
                                }) * l;
                            if within(raised, s) {
                                if d <= half + DECK_APRON {
                                    ceiling[at] =
                                        jmin(ceiling[at] as f64, self.road_y(road, s) - DECK_UNDER)
                                            as f32;
                                }
                                continue;
                            }
                        }
                        let under = d <= half;
                        if under {
                            if d >= near[at] as f64 && self.kind[at] != BESIDE {
                                continue;
                            }
                        } else if d > reach
                            || (near[at] < f32::INFINITY && self.kind[at] != BESIDE)
                            || d >= near[at] as f64
                        {
                            continue;
                        }
                        let s = ls[k] + t * l;
                        if spans.iter().any(|sp| s >= sp[0] && s <= sp[1]) {
                            if d <= half + DECK_APRON
                                && spans.iter().zip(&waters).any(|(sp, w)| {
                                    s >= sp[0] && s <= sp[1] && (s < w[0] || s > w[1])
                                })
                            {
                                ceiling[at] =
                                    jmin(ceiling[at] as f64, self.road_y(road, s) - DECK_UNDER)
                                        as f32;
                            }
                            if !under {
                                continue;
                            }
                            near[at] = d as f32;
                            self.built_y[at] = f32::NAN;
                            self.kind[at] = 0;
                            continue;
                        }
                        near[at] = d as f32;
                        self.built_y[at] = self.road_y(road, s) as f32;
                        self.kind[at] = if under { 1 } else { BESIDE };
                        if let Some(deep) = deep.as_mut() {
                            deep[at] = motor;
                        }
                    }
                    j += 1.0;
                }
            }
        }
        let mut boxed = vec![0_u8; n];
        for (pi, p) in self.plots.iter().enumerate() {
            let pad = self.pads[pi];
            let mut j = jmax(0.0, (p.z / c).ceil());
            while j <= jmin(rowsf - 1.0, ((p.z + p.d) / c).floor()) {
                let mut i = jmax(0.0, (p.x / c).ceil());
                while i <= jmin(colsf - 1.0, ((p.x + p.w) / c).floor()) {
                    let at = (j * colsf + i) as usize;
                    self.built_y[at] = if self.kind[at] == 2 {
                        jmax(self.built_y[at] as f64, pad)
                    } else {
                        pad
                    } as f32;
                    self.kind[at] = 2;
                    boxed[at] = 1;
                    i += 1.0;
                }
                j += 1.0;
            }
        }
        let mut skirt = vec![f32::INFINITY; n];
        let mut skirt_y = vec![0.0_f32; n];
        for (pi, p) in self.plots.iter().enumerate() {
            let pad = self.pads[pi];
            let (i0, i1) = (
                jmax(0.0, ((p.x - c) / c).floor() + 1.0),
                jmin(colsf - 1.0, ((p.x + p.w + c) / c).ceil() - 1.0),
            );
            let (j0, j1) = (
                jmax(0.0, ((p.z - c) / c).floor() + 1.0),
                jmin(rowsf - 1.0, ((p.z + p.d + c) / c).ceil() - 1.0),
            );
            let mut j = j0;
            while j <= j1 {
                let mut i = i0;
                while i <= i1 {
                    let at = (j * colsf + i) as usize;
                    let (ii, jj) = (i, j);
                    i += 1.0;
                    if boxed[at] != 0 || self.kind[at] != 0 || wet(&self.land, at) {
                        continue;
                    }
                    let d = pmath::hypot(
                        jmax(jmax(p.x - ii * c, 0.0), ii * c - p.x - p.w),
                        jmax(jmax(p.z - jj * c, 0.0), jj * c - p.z - p.d),
                    );
                    let sk = skirt[at] as f64;
                    if d < sk - 1e-6 || (d <= sk + 1e-6 && pad > skirt_y[at] as f64) {
                        skirt[at] = d as f32;
                        skirt_y[at] = pad as f32;
                    }
                }
                j += 1.0;
            }
        }
        for k in 0..n {
            if skirt[k] == f32::INFINITY
                || (self.land.h[k] as f64 / 100.0 - skirt_y[k] as f64).abs() > SKIRT_MOST
            {
                continue;
            }
            self.built_y[k] = skirt_y[k];
            self.kind[k] = SKIRT;
        }
        let mut hi = vec![0.0_f32; n];
        let mut lo = vec![0.0_f32; n];
        for k in 0..n {
            let b = self.kind[k] != 0 && !wet(&self.land, k);
            hi[k] = if b { self.built_y[k] } else { f32::INFINITY };
            lo[k] = if b {
                self.built_y[k]
            } else {
                f32::NEG_INFINITY
            };
        }
        cones(
            &mut hi,
            &mut lo,
            cols,
            rows,
            self.bank * c,
            self.bank * c * std::f64::consts::SQRT_2,
        );
        for j in 0..rows {
            for i in 0..cols {
                let k = j * cols + i;
                if self.kind[k] != 2 {
                    continue;
                }
                for dj in -1_i64..=1 {
                    for di in -1_i64..=1 {
                        let (ni, nj) = (i as i64 + di, j as i64 + dj);
                        if ni < 0 || nj < 0 || ni >= cols as i64 || nj >= rows as i64 {
                            continue;
                        }
                        let m = nj as usize * cols + ni as usize;
                        if self.kind[m] != 0 {
                            continue;
                        }
                        hi[m] = jmin(hi[m] as f64, self.built_y[k] as f64 + RETAIN_MAX) as f32;
                        lo[m] = jmax(lo[m] as f64, self.built_y[k] as f64 - RETAIN_MAX) as f32;
                    }
                }
            }
        }
        let land = &self.land;
        for k in 0..n {
            let h = land.h[k] as f64 / 100.0;
            let kind = self.kind[k];
            let out = if land.wl[k] != NONE && land.wl[k] > land.h[k] {
                h
            } else if kind == 1 {
                self.built_y[k] as f64 - ROAD_SINK
            } else if kind != 0 {
                self.built_y[k] as f64
            } else if lo[k] > hi[k] {
                (lo[k] as f64 + hi[k] as f64) / 2.0
            } else {
                jmin(hi[k] as f64, jmax(lo[k] as f64, h))
            };
            self.conformed[k] = out as f32;
            self.held[k] = f32::NAN;
            if (kind == 0 || kind == BESIDE) && self.conformed[k] > ceiling[k] && !wet(land, k) {
                self.held[k] = self.conformed[k];
                self.conformed[k] = ceiling[k];
            }
        }
        self.deep = deep;
    }
}

/// A profile's height `s` m along it (its ends' past them).
fn profile_y(p: &Profile, s: f64) -> f64 {
    let n = p.y.len();
    if n == 0 {
        return 0.0;
    }
    if n == 1 || s <= 0.0 {
        return p.y[0] as f64;
    }
    if s >= p.len {
        return p.y[n - 1] as f64;
    }
    let i = ((n - 2) as f64).min((s / PROFILE_STEP).floor()) as usize;
    let gap = p.s[i + 1] as f64 - p.s[i] as f64;
    let t = (s - p.s[i] as f64) / if gap == 0.0 || gap.is_nan() { 1.0 } else { gap };
    p.y[i] as f64 + (p.y[i + 1] as f64 - p.y[i] as f64) * t
}

/// Two chamfer passes each way: `hi` the least of every sample's plus `side` a step across or along (`diag` aslant), `lo` the greatest less as much.
fn cones(hi: &mut [f32], lo: &mut [f32], cols: usize, rows: usize, side: f64, diag: f64) {
    let mut relax = |k: usize, n: usize, cost: f64| {
        let up = hi[n] as f64 + cost;
        if up < hi[k] as f64 {
            hi[k] = up as f32;
        }
        let down = lo[n] as f64 - cost;
        if down > lo[k] as f64 {
            lo[k] = down as f32;
        }
    };
    for j in 0..rows {
        let row = j * cols;
        for i in 0..cols {
            let k = row + i;
            if i > 0 {
                relax(k, k - 1, side);
            }
            if j > 0 {
                relax(k, k - cols, side);
                if i > 0 {
                    relax(k, k - cols - 1, diag);
                }
                if i < cols - 1 {
                    relax(k, k - cols + 1, diag);
                }
            }
        }
    }
    for j in (0..rows).rev() {
        let row = j * cols;
        for i in (0..cols).rev() {
            let k = row + i;
            if i < cols - 1 {
                relax(k, k + 1, side);
            }
            if j < rows - 1 {
                relax(k, k + cols, side);
                if i < cols - 1 {
                    relax(k, k + cols + 1, diag);
                }
                if i > 0 {
                    relax(k, k + cols - 1, diag);
                }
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

/// A network's links by node (CSR).
struct Adjacency {
    first: Vec<usize>,
    to: Vec<usize>,
    cost: Vec<f64>,
}

fn adjacency(size: usize, pairs: &[(usize, usize, f64)]) -> Adjacency {
    let mut first = vec![0_usize; size + 1];
    for &(a, b, _) in pairs {
        first[a + 1] += 1;
        first[b + 1] += 1;
    }
    for v in 0..size {
        first[v + 1] += first[v];
    }
    let mut fill = first[..size].to_vec();
    let mut to = vec![0_usize; first[size]];
    let mut cost = vec![0.0; first[size]];
    for &(a, b, w) in pairs {
        to[fill[a]] = b;
        cost[fill[a]] = w;
        fill[a] += 1;
        to[fill[b]] = a;
        cost[fill[b]] = w;
        fill[b] += 1;
    }
    Adjacency { first, to, cost }
}

/// One road brought within its grade, moved as little as it can be, held to the samples `fixed`.
fn within_road(p: &mut Profile, fixed: &[u8]) {
    let n = p.y.len();
    if n == 0 {
        return;
    }
    let (y, s, floor) = (&mut p.y, &p.s, &p.floor);
    let mut grade = p.grade;
    let mut last: Option<usize> = None;
    for i in 0..n {
        if fixed[i] == 0 {
            continue;
        }
        if let Some(l) = last
            && s[i] > s[l]
        {
            grade = jmax(
                grade,
                (y[i] as f64 - y[l] as f64).abs() / (s[i] as f64 - s[l] as f64),
            );
        }
        last = Some(i);
    }
    let mut up = vec![0.0; n];
    let mut down = vec![0.0; n];
    let mut hi = vec![0.0; n];
    let mut lo = vec![0.0; n];
    for i in 0..n {
        up[i] = jmax(y[i] as f64, floor[i] as f64);
        down[i] = up[i];
        hi[i] = if fixed[i] != 0 {
            y[i] as f64
        } else {
            f64::INFINITY
        };
        lo[i] = if fixed[i] != 0 {
            y[i] as f64
        } else {
            f64::NEG_INFINITY
        };
    }
    let mut sweep = |i: usize, j: usize| {
        let g = grade * (s[i] as f64 - s[j] as f64).abs();
        up[i] = jmin(up[i], up[j] + g);
        down[i] = jmax(down[i], down[j] - g);
        hi[i] = jmin(hi[i], hi[j] + g);
        lo[i] = jmax(lo[i], lo[j] - g);
    };
    for i in 1..n {
        sweep(i, i - 1);
    }
    for i in (0..n - 1).rev() {
        sweep(i, i + 1);
    }
    for i in 0..n {
        if fixed[i] != 0 {
            continue;
        }
        let mid = (up[i] + down[i]) / 2.0;
        y[i] = (if lo[i] <= hi[i] {
            jmin(hi[i], jmax(lo[i], mid))
        } else {
            (lo[i] + hi[i]) / 2.0
        }) as f32;
    }
}

/// The grade-limited envelope of `start` over a network (`sign` 1: each node's least `start[u] + cost`; -1: the greatest less). Dijkstra from every node at once.
fn envelope(start: &[f64], edges: &Adjacency, sign: f64) -> Vec<f64> {
    let n = start.len();
    let mut out: Vec<f64> = start.iter().map(|v| sign * v).collect();
    let mut done = vec![false; n];
    let mut heap = MinHeap::default();
    for (v, &key) in out.iter().enumerate() {
        heap.push(v, key);
    }
    while !heap.items.is_empty() {
        let v = heap.pop();
        if done[v] {
            continue;
        }
        done[v] = true;
        for k in edges.first[v]..edges.first[v + 1] {
            let u = edges.to[k];
            let via = out[v] + edges.cost[k];
            if done[u] || via >= out[u] {
                continue;
            }
            out[u] = via;
            heap.push(u, via);
        }
    }
    for v in out.iter_mut() {
        *v *= sign;
    }
    out
}

/// A binary heap of indices by key, as the TS's `MinHeap` (its tie order kept).
#[derive(Default)]
struct MinHeap {
    items: Vec<usize>,
    keys: Vec<f64>,
}

impl MinHeap {
    fn push(&mut self, item: usize, key: f64) {
        self.items.push(item);
        self.keys.push(key);
        let mut i = self.items.len() - 1;
        while i > 0 {
            let p = (i - 1) >> 1;
            if self.keys[p] <= key {
                break;
            }
            self.items.swap(i, p);
            self.keys.swap(i, p);
            i = p;
        }
    }

    fn pop(&mut self) -> usize {
        let top = self.items[0];
        let last_item = self.items.pop().unwrap();
        let last_key = self.keys.pop().unwrap();
        if !self.items.is_empty() {
            self.items[0] = last_item;
            self.keys[0] = last_key;
            let len = self.items.len();
            let mut i = 0;
            loop {
                let (l, r) = (i * 2 + 1, i * 2 + 2);
                let mut m = i;
                if l < len && self.keys[l] < self.keys[m] {
                    m = l;
                }
                if r < len && self.keys[r] < self.keys[m] {
                    m = r;
                }
                if m == i {
                    break;
                }
                self.items.swap(i, m);
                self.keys.swap(i, m);
                i = m;
            }
        }
        top
    }
}

/// `values` along a road (at arc lengths `s`), each averaged with those within `PROFILE_REACH` m of it.
fn averaged(s: &[f32], values: &[f32]) -> Vec<f32> {
    let n = values.len();
    let mut out = vec![0.0_f32; n];
    let (mut a, mut b, mut sum) = (0, 0, 0.0);
    for i in 0..n {
        while b < n && s[b] as f64 <= s[i] as f64 + PROFILE_REACH {
            sum += values[b] as f64;
            b += 1;
        }
        while (s[a] as f64) < s[i] as f64 - PROFILE_REACH {
            sum -= values[a] as f64;
            a += 1;
        }
        out[i] = (sum / (b - a) as f64) as f32;
    }
    out
}

/// A polyline's samples every `PROFILE_STEP` m from its start, its end last, as a profile of `grade`.
fn sample_line(points: &[[f64; 2]], ls: &[f64], grade: f64) -> Profile {
    let len = ls.last().copied().unwrap_or(0.0);
    let n = if points.len() < 2 {
        points.len().min(1)
    } else {
        (len / PROFILE_STEP - 1e-6).ceil() as usize + 1
    };
    let (mut s, mut x, mut z) = (vec![0.0_f32; n], vec![0.0_f32; n], vec![0.0_f32; n]);
    let mut k = 0;
    for i in 0..n {
        let at = if i == n - 1 {
            len
        } else {
            i as f64 * PROFILE_STEP
        };
        while k + 2 < ls.len() && ls[k + 1] < at {
            k += 1;
        }
        let a = points[k];
        let b = points.get(k + 1).copied().unwrap_or(a);
        let gap = ls.get(k + 1).map_or(f64::NAN, |l| l - ls[k]);
        let f = clamp01((at - ls[k]) / if gap == 0.0 || gap.is_nan() { 1.0 } else { gap });
        s[i] = at as f32;
        x[i] = (a[0] + (b[0] - a[0]) * f) as f32;
        z[i] = (a[1] + (b[1] - a[1]) * f) as f32;
    }
    Profile {
        len,
        s,
        x,
        z,
        ground: vec![0.0; n],
        y: vec![0.0; n],
        floor: vec![f32::NEG_INFINITY; n],
        pin: vec![0; n],
        grade,
    }
}

/// A road's first height (into `ground` and `y`): the land along its middle line averaged twice over `PROFILE_REACH`.
fn ground_of(p: &mut Profile, land: &Land) {
    let n = p.y.len();
    let raw: Vec<f32> = (0..n)
        .map(|i| surface_at(land, p.x[i] as f64, p.z[i] as f64) as f32)
        .collect();
    let mean = averaged(&p.s, &raw);
    // (`Float32Array.map`: each difference rounded to a float.)
    let rest_in: Vec<f32> = raw
        .iter()
        .zip(&mean)
        .map(|(v, m)| (*v as f64 - *m as f64) as f32)
        .collect();
    let rest = averaged(&p.s, &rest_in);
    for i in 0..n {
        p.ground[i] = (mean[i] as f64 + rest[i] as f64) as f32;
    }
    p.y.copy_from_slice(&p.ground);
}

fn settle_pass(p: &mut Profile, scratch: &mut [f32]) {
    smooth(p, scratch);
    lift(p);
    clamp_grade(p, true);
    clamp_grade(p, false);
}

/// Three-tap smoothing of a road's heights where it bends by more than `BEND` (not where held, nor at its ends).
fn smooth(p: &mut Profile, scratch: &mut [f32]) {
    let n = p.y.len();
    if n < 3 {
        return;
    }
    scratch[..n].copy_from_slice(&p.y);
    for i in 1..n - 1 {
        let (a, b, c) = (
            scratch[i - 1] as f64,
            scratch[i] as f64,
            scratch[i + 1] as f64,
        );
        if p.pin[i] != 0 || (a - 2.0 * b + c).abs() <= BEND {
            continue;
        }
        p.y[i] = ((a + 2.0 * b + c) / 4.0) as f32;
    }
}

/// A road's samples out either way from its held ones `from`..`to` brought within its grade of them (each of the one
/// before it, outwards, till one already is, or one another junction holds): not below its floor.
fn ease_out(p: &mut Profile, from: usize, to: usize) {
    for dir in [1_i64, -1] {
        let mut i = if dir > 0 {
            to as i64 + 1
        } else {
            from as i64 - 1
        };
        while i >= 0 && (i as usize) < p.y.len() && p.pin[i as usize] == 0 {
            let (k, b) = (i as usize, (i - dir) as usize);
            let most = p.grade * (p.s[k] as f64 - p.s[b] as f64).abs();
            let before = p.y[b] as f64;
            let want = jmax(
                p.floor[k] as f64,
                jmin(before + most, jmax(before - most, p.y[k] as f64)),
            );
            if want == p.y[k] as f64 {
                break;
            }
            p.y[k] = want as f32;
            i += dir;
        }
    }
}

/// A road raised where it is lower than its grade allows below its neighbours (never lowered).
fn ramp_up(p: &mut Profile) {
    let n = p.y.len();
    for i in 1..n {
        p.y[i] = jmax(
            p.y[i] as f64,
            p.y[i - 1] as f64 - p.grade * (p.s[i] as f64 - p.s[i - 1] as f64),
        ) as f32;
    }
    for i in (0..n.saturating_sub(1)).rev() {
        p.y[i] = jmax(
            p.y[i] as f64,
            p.y[i + 1] as f64 - p.grade * (p.s[i + 1] as f64 - p.s[i] as f64),
        ) as f32;
    }
}

/// A bridge's deck up to its floor.
fn lift(p: &mut Profile) {
    for i in 0..p.y.len() {
        if p.y[i] < p.floor[i] {
            p.y[i] = p.floor[i];
        }
    }
}

/// A road's grade clamped to its kind's, sweeping along it (`forward`: from its start).
fn clamp_grade(p: &mut Profile, forward: bool) {
    let n = p.y.len();
    for k in 0..n.saturating_sub(1) {
        let (a, b) = if forward {
            (k, k + 1)
        } else {
            (n - 1 - k, n - 2 - k)
        };
        let most = p.grade * (p.s[b] as f64 - p.s[a] as f64).abs();
        let d = p.y[b] as f64 - p.y[a] as f64;
        if d.abs() <= most {
            continue;
        }
        let excess = d.abs() - most;
        let (up, down) = if d > 0.0 { (a, b) } else { (b, a) };
        let lower = jmin(
            jmax(0.0, p.y[down] as f64 - p.floor[down] as f64),
            excess / 2.0,
        );
        let raise = excess - lower;
        p.y[down] = (p.y[down] as f64 - lower) as f32;
        p.y[up] = (p.y[up] as f64 + raise) as f32;
    }
}

// ---- what a world gives it ----------------------------------------------------------------

/// What `surface_plots` and `built_surface_of` read of a world (a `WorldStructure`, a town file, a menu's preview).
#[derive(Clone, Debug, Default)]
pub struct SurfaceWorld<'a> {
    /// The plots' rectangles: x, z, w, d.
    pub plots: Vec<[f64; 4]>,
    pub roads: &'a [RoadPlan],
    pub paths: &'a [PathRect],
    pub facing: Option<&'a [f64]>,
    /// `meta.world.landscape.slope`.
    pub slope: Option<f64>,
    pub junctions: &'a [JunctionInfo],
}

impl<'a> SurfaceWorld<'a> {
    /// What a world structure gives the surface.
    pub fn of(world: &'a WorldStructure) -> Self {
        let meta = world.meta.as_ref();
        SurfaceWorld {
            plots: world.plots.iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
            roads: meta.and_then(|m| m.roads.as_deref()).unwrap_or(&[]),
            paths: meta.and_then(|m| m.paths.as_deref()).unwrap_or(&[]),
            facing: meta.and_then(|m| m.facing.as_deref()),
            slope: meta
                .and_then(|m| m.world.as_ref())
                .and_then(|w| w.landscape.slope),
            junctions: world.junctions.as_deref().unwrap_or(&[]),
        }
    }
}

/// How far out from a lot's front (m) its way in is looked for, without a path to show it.
const ENTRY_REACH: f64 = 16.0;
/// How steeply the land may rise from what is built, in a world that doesn't say.
const DEFAULT_BANK: f64 = 0.5;

/// Out from a lot's front, by `Facing`.
const OUT: [[f64; 2]; 4] = [[0.0, -1.0], [-1.0, 0.0], [0.0, 1.0], [1.0, 0.0]];

/// A world's lots as the surface takes them, in its plots' order (see the TS's `surfacePlots`).
pub fn surface_plots(world: &SurfaceWorld) -> Vec<SurfacePlot> {
    let roads = world.roads;
    let index = RoadIndex::new(roads);
    let paths = world.paths;
    let mut cells: HashMap<i64, Vec<usize>> = HashMap::new();
    for (n, r) in paths.iter().enumerate() {
        let mut cz = (r.z / LOT_CELL).floor();
        while cz <= ((r.z + r.d) / LOT_CELL).floor() {
            let mut cx = (r.x / LOT_CELL).floor();
            while cx <= ((r.x + r.w) / LOT_CELL).floor() {
                cells.entry(cell_key(cx, cz)).or_default().push(n);
                cx += 1.0;
            }
            cz += 1.0;
        }
    }
    let widest = roads.iter().fold(0.0, |m, r| jmax(m, r.width));
    let on_road = |x: f64, z: f64, within: f64| -> Option<Entry> {
        let mut best: Option<(usize, f64, f64)> = None;
        for (road, m) in index.around(x, z, widest / 2.0 + within) {
            if m.dist > roads[road].width / 2.0 + within || best.is_some_and(|b| b.2 <= m.dist) {
                continue;
            }
            best = Some((road, m.s, m.dist));
        }
        best.map(|b| Entry { road: b.0, s: b.1 })
    };
    world
        .plots
        .iter()
        .enumerate()
        .map(|(i, &[px, pz, pw, pd])| {
            let facing = match world.facing.and_then(|f| f.get(i)) {
                Some(&f) => f,
                None => front_of([px, pz, pw, pd], &on_road),
            };
            let [nx, nz] = OUT[(js::to_int32(facing) & 3) as usize];
            let edge = if nz < 0.0 {
                pz
            } else if nz > 0.0 {
                pz + pd
            } else if nx < 0.0 {
                px
            } else {
                px + pw
            };
            let across = nz != 0.0;
            let lo = if across { px } else { pz };
            let hi = if across { px + pw } else { pz + pd };
            let mut way: Option<(&PathRect, f64)> = None;
            let mut near: Vec<usize> = Vec::new();
            let (ex0, ez0, ex1, ez1) = if across {
                (lo, edge, hi, edge)
            } else {
                (edge, lo, edge, hi)
            };
            let mut cz = ((ez0 - 0.1) / LOT_CELL).floor();
            while cz <= ((ez1 + 0.1) / LOT_CELL).floor() {
                let mut cx = ((ex0 - 0.1) / LOT_CELL).floor();
                while cx <= ((ex1 + 0.1) / LOT_CELL).floor() {
                    near.extend(
                        cells
                            .get(&cell_key(cx, cz))
                            .map(|v| v.as_slice())
                            .unwrap_or(&[]),
                    );
                    cx += 1.0;
                }
                cz += 1.0;
            }
            near.sort_unstable();
            near.dedup();
            for r in near.into_iter().map(|n| &paths[n]) {
                let side = if nz < 0.0 {
                    r.z + r.d
                } else if nz > 0.0 {
                    r.z
                } else if nx < 0.0 {
                    r.x + r.w
                } else {
                    r.x
                };
                if (side - edge).abs() > 0.01 {
                    continue;
                }
                let (a, b) = if across {
                    (r.x, r.x + r.w)
                } else {
                    (r.z, r.z + r.d)
                };
                if a < lo - 0.01 || b > hi + 0.01 {
                    continue;
                }
                let wide = b - a;
                if way.is_none_or(|w| wide > w.1) {
                    way = Some((r, wide));
                }
            }
            let mut entry = None;
            if let Some((r, _)) = way {
                let far = if nz < 0.0 {
                    r.z
                } else if nz > 0.0 {
                    r.z + r.d
                } else if nx < 0.0 {
                    r.x
                } else {
                    r.x + r.w
                };
                let mid = if across {
                    r.x + r.w / 2.0
                } else {
                    r.z + r.d / 2.0
                };
                let (x, z) = if across { (mid, far) } else { (far, mid) };
                entry = on_road(x + nx * 0.5, z + nz * 0.5, 0.5);
            }
            if entry.is_none() {
                let mid = (lo + hi) / 2.0;
                let mut k = 0.5;
                while k <= ENTRY_REACH && entry.is_none() {
                    let (x, z) = if across {
                        (mid, edge + nz * k)
                    } else {
                        (edge + nx * k, mid)
                    };
                    entry = on_road(x, z, 0.0);
                    k += 0.5;
                }
            }
            let Some(e) = entry else {
                return SurfacePlot {
                    x: px,
                    z: pz,
                    w: pw,
                    d: pd,
                    entry: None,
                    front: None,
                };
            };
            let corners = if across {
                [[lo, edge], [hi, edge]]
            } else {
                [[edge, lo], [edge, hi]]
            };
            let ends = corners.map(|[x, z]| index.along(e.road, x, z));
            SurfacePlot {
                x: px,
                z: pz,
                w: pw,
                d: pd,
                entry: Some(e),
                front: Some([jmin(ends[0], ends[1]), jmax(ends[0], ends[1])]),
            }
        })
        .collect()
}

/// A lot's front where its world doesn't say (older saves): the side its nearest road is on.
fn front_of([x, z, w, d]: [f64; 4], on_road: &impl Fn(f64, f64, f64) -> Option<Entry>) -> f64 {
    let mids = [
        [x + w / 2.0, z - 1.0],
        [x - 1.0, z + d / 2.0],
        [x + w / 2.0, z + d + 1.0],
        [x + w + 1.0, z + d / 2.0],
    ];
    for k in 1..=ENTRY_REACH as usize {
        for f in 0..4 {
            let (px, pz) = (
                mids[f][0] + OUT[f][0] * (k - 1) as f64,
                mids[f][1] + OUT[f][1] * (k - 1) as f64,
            );
            if on_road(px, pz, 0.0).is_some() {
                return f as f64;
            }
        }
    }
    0.0
}

/// How steeply a world's land may rise from what is built: the surface's `bank`.
pub fn bank_of(world: &SurfaceWorld) -> f64 {
    world.slope.unwrap_or(DEFAULT_BANK)
}

/// The surface of a world's built land on `land`: its roads, its lots, the junctions the sim reports, its `bank`.
pub fn built_surface_of<'a>(world: &SurfaceWorld<'a>, land: Land) -> BuiltSurface<'a> {
    let roads = world.roads;
    BuiltSurface::new(
        land,
        roads,
        surface_plots(world),
        plan_junctions(world.junctions, roads),
        bank_of(world),
    )
}

/// A road's profile as `profile_of` gives it: per sample, how far along (m), where, its height and its cut or fill.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadProfile {
    pub s: Vec<f64>,
    pub x: Vec<f64>,
    pub z: Vec<f64>,
    pub y: Vec<f64>,
    /// How far the road there is cut into the land or stands over it (m, positive over it); 0 over water and along a trail.
    pub cut: Vec<f64>,
}

/// The height a road of `kind` drawn along `points` would have on `land`, every `PROFILE_STEP` m along it (see the
/// TS's `profileOf`). `ends`: the heights its first and last samples are held at, if any.
pub fn profile_of(
    points: &[[f64; 2]],
    kind: RoadKind,
    land: &Land,
    ends: (Option<f64>, Option<f64>),
) -> RoadProfile {
    let mut p = sample_line(points, &lengths(points), grade(kind));
    let n = p.y.len();
    let widen = |v: &[f32]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
    let mut out = RoadProfile {
        s: widen(&p.s),
        x: widen(&p.x),
        z: widen(&p.z),
        y: vec![0.0; n],
        cut: vec![0.0; n],
    };
    if kind == RoadKind::Trail {
        for i in 0..n {
            out.y[i] = height_at(land, p.x[i] as f64, p.z[i] as f64);
        }
        return out;
    }
    ground_of(&mut p, land);
    let mut fixed = vec![0_u8; n];
    let mut held: Vec<(usize, f64)> = Vec::new();
    if n > 0
        && let Some(y) = ends.0
    {
        held.push((0, y));
    }
    if n > 1
        && let Some(y) = ends.1
    {
        held.push((n - 1, y));
    }
    let hold = |p: &mut Profile| {
        for &(i, y) in &held {
            p.y[i] = y as f32;
        }
    };
    for &(i, _) in &held {
        fixed[i] = 1;
        p.pin[i] = 1;
    }
    hold(&mut p);
    within_road(&mut p, &fixed);
    let mut scratch = vec![0.0_f32; n];
    for _ in 0..PASSES {
        settle_pass(&mut p, &mut scratch);
        hold(&mut p);
        lift(&mut p);
    }
    within_road(&mut p, &fixed);
    lift(&mut p);
    for i in 0..n {
        out.y[i] = p.y[i] as f64;
        let ci = jmin(
            land.cols - 1.0,
            jmax(0.0, js::round(p.x[i] as f64 / LAND_CELL)),
        );
        let cj = jmin(
            land.rows - 1.0,
            jmax(0.0, js::round(p.z[i] as f64 / LAND_CELL)),
        );
        out.cut[i] = if wet(land, (cj * land.cols + ci) as usize) {
            0.0
        } else {
            p.y[i] as f64 - height_at(land, p.x[i] as f64, p.z[i] as f64)
        };
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    //! builtSurface.test.ts and profileOf.test.ts, the same cases and values; then every number the TS gives on the
    //! same worlds (`goldens/surface.json`, from `goldens/g03.ts`), to the bit.
    use super::*;
    use crate::land::blank_land;
    use crate::roads_basics::RoadEnd;
    use serde_json::Value;

    pub(crate) fn line(
        a: [f64; 2],
        b: [f64; 2],
        width: f64,
        kind: RoadKind,
        ends: [RoadEnd; 2],
        bridge: Option<[f64; 2]>,
    ) -> RoadPlan {
        let n = 1.0_f64.max(js::round(
            ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt(),
        )) as usize;
        let points = (0..=n)
            .map(|k| {
                [
                    a[0] + ((b[0] - a[0]) * k as f64) / n as f64,
                    a[1] + ((b[1] - a[1]) * k as f64) / n as f64,
                ]
            })
            .collect();
        RoadPlan {
            points,
            width,
            ends,
            name: None,
            lots: None,
            island: None,
            kind: Some(kind),
            area: None,
            bridge,
            bridges: None,
            oneway: None,
            raised: None,
            crosses: None,
        }
    }

    const W: f64 = 160.0;
    const D: f64 = 120.0;
    const CHANNEL: [f64; 2] = [70.0, 84.0];
    const WATER: f64 = 0.0;

    fn make_land() -> Land {
        let mut land = blank_land(W, D, "follow");
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
                let k = j * cols + i;
                if (CHANNEL[0]..=CHANNEL[1]).contains(&x) {
                    land.wl[k] = (WATER * 100.0) as i16;
                    land.h[k] = -150;
                } else {
                    land.h[k] = js::round(
                        (10.0 * (x / 25.0).sin() + 0.15 * z + 2.0 * (z / 7.0).sin()) * 100.0,
                    ) as i16;
                }
            }
        }
        land
    }

    fn test_roads() -> Vec<RoadPlan> {
        use RoadEnd::*;
        vec![
            line(
                [0.0, 40.0],
                [130.0, 40.0],
                7.0,
                RoadKind::Street,
                [Out, Join],
                Some([66.0, 88.0]),
            ),
            line(
                [30.0, 42.15],
                [30.0, 110.0],
                7.0,
                RoadKind::Lane,
                [Join, Dead],
                None,
            ),
            line(
                [130.0, 40.0],
                [159.0, 40.0],
                7.0,
                RoadKind::Country,
                [Join, Out],
                None,
            ),
            line(
                [110.0, 43.5],
                [110.0, 100.0],
                2.0,
                RoadKind::Trail,
                [Join, Dead],
                None,
            ),
            line(
                [55.0, 5.0],
                [55.0, 75.0],
                7.0,
                RoadKind::Street,
                [Dead, Dead],
                None,
            ),
        ]
    }
    const PLOTS: [[f64; 4]; 3] = [
        [10.0, 20.0, 15.0, 15.0],
        [34.0, 60.0, 15.0, 15.0],
        [130.0, 90.0, 10.0, 10.0],
    ];
    fn test_paths() -> Vec<PathRect> {
        vec![
            PathRect {
                x: 20.0,
                z: 35.0,
                w: 3.0,
                d: 1.5,
                look: None,
            },
            PathRect {
                x: 33.5,
                z: 66.0,
                w: 0.5,
                d: 1.0,
                look: None,
            },
        ]
    }
    const FACING: [f64; 3] = [2.0, 1.0, 0.0];

    fn world<'a>(roads: &'a [RoadPlan], paths: &'a [PathRect]) -> SurfaceWorld<'a> {
        SurfaceWorld {
            plots: PLOTS.to_vec(),
            roads,
            paths,
            facing: Some(&FACING),
            slope: Some(0.4),
            junctions: &[],
        }
    }

    fn close(a: f64, b: f64, digits: i32) -> bool {
        (a - b).abs() < 10f64.powi(-digits) / 2.0
    }
    fn heights(v: &[f32]) -> Vec<f64> {
        v.iter().map(|&y| y as f64).collect()
    }

    #[test]
    fn every_road_within_its_grade_a_trail_on_the_land_as_it_lies() {
        let (roads, paths) = (test_roads(), test_paths());
        let land = make_land();
        let surface = built_surface_of(&world(&roads, &paths), land.clone());
        for (i, r) in roads.iter().enumerate() {
            let (s, y) = surface.profile(i);
            if r.kind == Some(RoadKind::Trail) {
                let ls = lengths(&r.points);
                for k in 0..s.len() {
                    let p = point_at(&r.points, s[k] as f64, &ls).p;
                    assert!(close(y[k] as f64, height_at(&land, p[0], p[1]), 4));
                }
                continue;
            }
            assert!(s.len() > 1);
            for k in 0..s.len() - 1 {
                assert!(
                    (y[k + 1] as f64 - y[k] as f64).abs() / (s[k + 1] as f64 - s[k] as f64)
                        <= grade(r.kind.unwrap()) + 1e-3
                );
            }
        }
        let (s, y) = surface.profile(0);
        assert!((y[s.len() - 1] as f64 - y[0] as f64).abs() < 10.0 * 0.9);
    }

    #[test]
    fn a_junction_is_one_height_over_its_arms() {
        let (roads, paths) = (test_roads(), test_paths());
        let surface = built_surface_of(&world(&roads, &paths), make_land());
        let junctions = surface.junction_heights();
        assert_eq!(junctions.len(), 2);
        for j in &junctions {
            assert!(j.arms.len() >= 2);
            for a in &j.arms {
                assert!(a.to - a.from > 4.0);
                let mut s = a.from;
                while s <= a.to {
                    assert!(close(surface.road_y(a.road, s), j.y, 4));
                    s += 0.5;
                }
            }
        }
        assert!(close(surface.road_y(2, 0.0), surface.road_y(0, 130.0), 4));
    }

    #[test]
    fn a_lots_pad_stands_near_its_roads_height_where_its_way_in_meets_it() {
        let (roads, paths) = (test_roads(), test_paths());
        let land = make_land();
        let w = world(&roads, &paths);
        let surface = built_surface_of(&w, land.clone());
        let found = surface_plots(&w);
        assert_eq!(found[0].entry.unwrap().road, 0);
        assert!(close(found[0].entry.unwrap().s, 21.5, 1));
        assert!(close(found[0].front.unwrap()[0], 10.0, 1));
        assert!(close(found[0].front.unwrap()[1], 25.0, 1));
        assert_eq!(found[1].entry.unwrap().road, 1);
        assert!(found[2].entry.is_none());
        let cols = land.cols as usize;
        let middle = |p: [f64; 4]| {
            let mut under: Vec<f64> = Vec::new();
            let mut z = ((p[1] / LAND_CELL).floor() + 1.0) * LAND_CELL;
            while z < p[1] + p[3] {
                let mut x = ((p[0] / LAND_CELL).floor() + 1.0) * LAND_CELL;
                while x < p[0] + p[2] {
                    under.push(
                        land.h[(z / LAND_CELL) as usize * cols + (x / LAND_CELL) as usize] as f64
                            / 100.0,
                    );
                    x += LAND_CELL;
                }
                z += LAND_CELL;
            }
            (under.iter().cloned().fold(f64::INFINITY, f64::min)
                + under.iter().cloned().fold(f64::NEG_INFINITY, f64::max))
                / 2.0
        };
        for (i, p) in found.iter().enumerate() {
            let Some(e) = p.entry else { continue };
            assert_eq!(surface.entry_y(i), surface.road_y(e.road, e.s));
            assert!((surface.pad_y(i) - surface.entry_y(i)).abs() <= ENTRY_MAX + 1e-9);
            let m = middle([p.x, p.z, p.w, p.d]);
            if (m - surface.entry_y(i)).abs() < ENTRY_MAX - 0.01 {
                assert!(close(surface.pad_y(i), m, 4));
            }
        }
        assert!(close(surface.pad_y(2), middle(PLOTS[2]), 6));
        assert_eq!(surface.entry_y(2), surface.pad_y(2));
        assert_eq!(surface.at(17.0, 27.0), surface.pad_y(0));
        let graded = surface.graded();
        assert_eq!(
            graded[13 * cols + 8] as f64,
            js::round(surface.pad_y(0) * 100.0)
        );
    }

    fn slope_land(rise: f64) -> Land {
        let mut slope = blank_land(120.0, 60.0, "follow");
        let cols = slope.cols as usize;
        for j in 0..slope.rows as usize {
            for i in 0..cols {
                slope.h[j * cols + i] = js::round(rise * i as f64 * LAND_CELL * 100.0) as i16;
            }
        }
        slope
    }
    fn lot(
        x: f64,
        z: f64,
        w: f64,
        d: f64,
        entry: Option<(usize, f64)>,
        front: Option<[f64; 2]>,
    ) -> SurfacePlot {
        SurfacePlot {
            x,
            z,
            w,
            d,
            entry: entry.map(|(road, s)| Entry { road, s }),
            front,
        }
    }

    #[test]
    fn a_clone_is_solved_the_same_a_copy_solved_on_other_land_is_not() {
        let street = [line(
            [0.0, 20.0],
            [119.0, 20.0],
            7.0,
            RoadKind::Street,
            [RoadEnd::Out, RoadEnd::Out],
            None,
        )];
        let lots = vec![lot(
            20.0,
            0.0,
            20.0,
            16.0,
            Some((0, 30.0)),
            Some([20.0, 40.0]),
        )];
        let s = BuiltSurface::new(slope_land(0.08), &street, lots.clone(), Vec::new(), 0.4);
        assert!(s.clone().solved_same(&s));
        assert!(
            BuiltSurface::new(slope_land(0.08), &street, lots.clone(), Vec::new(), 0.4)
                .solved_same(&s)
        );
        let other = BuiltSurface::new(slope_land(0.06), &street, lots, Vec::new(), 0.4);
        assert!(!other.solved_same(&s));
    }

    #[test]
    fn lots_side_by_side_on_a_steep_street_step_no_more_than_pad_step() {
        let street = [line(
            [0.0, 20.0],
            [119.0, 20.0],
            7.0,
            RoadKind::Street,
            [RoadEnd::Out, RoadEnd::Out],
            None,
        )];
        let lots = vec![
            lot(20.0, 0.0, 20.0, 16.0, Some((0, 30.0)), Some([20.0, 40.0])),
            lot(40.0, 0.0, 20.0, 16.0, Some((0, 50.0)), Some([40.0, 60.0])),
        ];
        let both = BuiltSurface::new(slope_land(0.08), &street, lots, Vec::new(), 0.4);
        assert!((both.entry_y(1) - both.entry_y(0)).abs() > RETAIN_MAX);
        assert!((both.pad_y(1) - both.pad_y(0)).abs() <= PAD_STEP + 1e-9);
        for i in [0, 1] {
            assert!((both.pad_y(i) - both.entry_y(i)).abs() <= ENTRY_MAX + 1e-9);
        }
    }

    #[test]
    fn lots_that_touch_step_no_more_than_pad_step_a_lot_apart_is_held_by_none() {
        let slope = slope_land(0.04);
        let (a, b, apart) = (
            lot(10.0, 10.0, 15.0, 15.0, None, None),
            lot(25.0, 10.0, 15.0, 15.0, None, None),
            lot(80.0, 10.0, 15.0, 15.0, None, None),
        );
        let s = BuiltSurface::new(slope.clone(), &[], vec![a, b, apart], Vec::new(), 0.4);
        let step = s.pad_y(1) - s.pad_y(0);
        assert!(step > PAD_STEP - 1e-9);
        assert!(step <= PAD_STEP + 1e-9);
        assert!(s.pad_y(0) >= 0.72 - 1e-9);
        assert!(s.pad_y(1) <= 1.28 + 1e-9);
        assert!(close(s.pad_y(2), 0.04 * 88.0, 6));
        assert_eq!(
            BuiltSurface::new(slope, &[], vec![b, apart], Vec::new(), 0.4).pad_y(1),
            s.pad_y(2)
        );
    }

    #[test]
    fn the_bridge_clears_its_water() {
        let (roads, paths) = (test_roads(), test_paths());
        let land = make_land();
        let surface = built_surface_of(&world(&roads, &paths), land.clone());
        let (s, y) = surface.profile(0);
        let mut over = 0;
        for k in 0..s.len() {
            let sk = s[k] as f64;
            if sk < CHANNEL[0] || sk > CHANNEL[1] {
                continue;
            }
            over += 1;
            assert!(y[k] as f64 >= WATER + BRIDGE_CLEAR - 1e-4);
        }
        assert!(over > 4);
        assert!(surface.road_y(0, 77.0) >= WATER + BRIDGE_CLEAR + 0.22 - 1e-3);
        let k = 20 * land.cols as usize + 38;
        assert_eq!(surface.conformed[k] as f64, land.h[k] as f64 / 100.0);
    }

    #[test]
    fn the_land_is_graded_between_the_cones_under_a_road_a_little_below_it() {
        let (roads, paths) = (test_roads(), test_paths());
        let surface = built_surface_of(&world(&roads, &paths), make_land());
        let cols = surface.cols;
        let bank = 0.4;
        assert!(close(
            surface.conformed[20 * cols + 10] as f64,
            surface.road_y(0, 20.0) - ROAD_SINK,
            4
        ));
        let mut x = 10.0;
        while x <= 25.0 {
            let behind = surface.conformed[9 * cols + (x / LAND_CELL) as usize] as f64;
            assert!((behind - surface.pad_y(0)).abs() <= RETAIN_MAX + 1e-4);
            x += LAND_CELL;
        }
        let mut z = 46.0;
        while z <= 56.0 {
            let at = surface.conformed[(z / LAND_CELL) as usize * cols + 60] as f64;
            assert!((at - surface.road_y(0, 120.0)).abs() <= bank * (z - 40.0) + 1e-3);
            z += LAND_CELL;
        }
    }

    #[test]
    fn the_land_drawn_between_its_samples_stays_under_a_roads_edges() {
        let (roads, paths) = (test_roads(), test_paths());
        let surface = built_surface_of(&world(&roads, &paths), make_land());
        let near_lot = |x: f64, z: f64| {
            PLOTS.iter().any(|p| {
                x > p[0] - LAND_CELL
                    && x < p[0] + p[2] + LAND_CELL
                    && z > p[1] - LAND_CELL
                    && z < p[1] + p[3] + LAND_CELL
            })
        };
        let (mut worst, mut checked) = (f64::NEG_INFINITY, 0);
        for (road, r) in roads.iter().enumerate() {
            if r.kind == Some(RoadKind::Trail) {
                continue;
            }
            let ls = lengths(&r.points);
            let decks = bridge_spans(r);
            let mut s = 0.0;
            while s <= *ls.last().unwrap() {
                if !decks.iter().any(|&[a, b]| s >= a - 2.0 && s <= b + 2.0) {
                    let at = point_at(&r.points, s, &ls);
                    for side in [-1.0, 1.0] {
                        let o = side * (r.width / 2.0 - 0.25);
                        let (x, z) = (at.p[0] - at.t[1] * o, at.p[1] + at.t[0] * o);
                        if x < 0.0
                            || z < 0.0
                            || x > W - LAND_CELL
                            || z > D - LAND_CELL
                            || near_lot(x, z)
                            || surface.road_at(x, z).map(|r| r.0) != Some(road)
                        {
                            continue;
                        }
                        worst = worst.max(surface.land_at(x, z) - surface.at(x, z));
                        checked += 1;
                    }
                }
                s += 0.5;
            }
        }
        assert!(checked > 500);
        assert!(worst <= 0.005);
    }

    #[test]
    fn at_has_no_jump_along_a_road() {
        let (roads, paths) = (test_roads(), test_paths());
        let surface = built_surface_of(&world(&roads, &paths), make_land());
        for r in &roads {
            if r.kind == Some(RoadKind::Trail) {
                continue;
            }
            let ls = lengths(&r.points);
            let mut last: Option<f64> = None;
            let mut s = 0.0;
            while s <= *ls.last().unwrap() {
                let p = point_at(&r.points, s, &ls).p;
                let y = surface.at(p[0], p[1]);
                if let Some(l) = last {
                    assert!((y - l).abs() <= grade(r.kind.unwrap()) * 0.25 + 0.01);
                }
                last = Some(y);
                s += 0.25;
            }
        }
    }

    #[test]
    fn update_after_an_edit_is_the_surface_made_afresh_its_chunks_moved_on() {
        let (roads, paths) = (test_roads(), test_paths());
        let w = world(&roads, &paths);
        let mut before = built_surface_of(&w, make_land());
        let lane = heights(before.profile(1).1);
        let rect = LandRect {
            i0: 10.0,
            j0: 25.0,
            i1: 30.0,
            j1: 45.0,
        };
        let cols = before.cols;
        for j in 25..45 {
            for i in 10..30 {
                before.land.h[j * cols + i] += 400;
            }
        }
        let change = before.update(&rect);
        let fresh = built_surface_of(&w, before.land.clone());
        assert_eq!(before.conformed, fresh.conformed);
        for i in 0..roads.len() {
            assert_eq!(before.profile(i).1, fresh.profile(i).1);
        }
        for i in 0..PLOTS.len() {
            assert_eq!(before.pad_y(i), fresh.pad_y(i));
        }
        assert_eq!(before.graded(), fresh.graded());
        assert!(change.roads.contains(&1));
        let climbed = heights(before.profile(1).1)
            .iter()
            .zip(&lane)
            .map(|(y, l)| y - l)
            .fold(f64::NEG_INFINITY, f64::max);
        assert!(climbed > 0.2);
        assert!(change.plots.contains(&1));
        assert!(change.rect.is_some());
        assert_eq!(before.version(chunk_at(30.0, 80.0)), 1);
        assert_eq!(fresh.version(chunk_at(30.0, 80.0)), 0);
        let again = before.update(&rect);
        assert_eq!(
            again,
            SurfaceChange {
                roads: vec![],
                plots: vec![],
                rect: None
            }
        );
        assert_eq!(before.version(chunk_at(30.0, 80.0)), 1);
    }

    #[test]
    fn a_roads_list_of_bridges_is_solved_as_its_own_bridge_is_the_old_one_read_as_one() {
        let (roads, paths) = (test_roads(), test_paths());
        let surface = built_surface_of(&world(&roads, &paths), make_land());
        let mut listed = roads.clone();
        listed[0].bridges = Some(vec![listed[0].bridge.take().unwrap()]);
        let other = built_surface_of(&world(&listed, &paths), make_land());
        assert_eq!(other.profile(0).1, surface.profile(0).1);
        assert_eq!(other.conformed, surface.conformed);
        let mut two = roads[0].clone();
        two.bridges = Some(vec![[100.0, 110.0], [10.0, 5.0]]);
        assert_eq!(
            bridge_spans(&two),
            vec![[5.0, 10.0], [66.0, 88.0], [100.0, 110.0]]
        );
        let mut past = roads[0].clone();
        past.bridge = None;
        past.bridges = Some(vec![[120.0, 200.0]]);
        assert_eq!(bridge_spans(&past), vec![[120.0, 130.0]]);
    }

    #[test]
    fn the_land_raised_under_a_street_is_settled_within_a_cut_of_it_and_a_retaining_edge_of_a_lot()
    {
        let (roads, paths) = (test_roads(), test_paths());
        let w = world(&roads, &paths);
        let mut s = built_surface_of(&w, make_land());
        let cols = s.cols;
        let rect = LandRect {
            i0: 5.0,
            j0: 12.0,
            i1: 20.0,
            j1: 24.0,
        };
        for j in 12..24 {
            for i in 5..20 {
                s.land.h[j * cols + i] += 1200;
            }
        }
        let before = s.land.h.clone();
        let (more, change) = s.settle_cuts(&rect, SETTLE_PASSES, None);
        assert!(more.is_some());
        assert!(change.roads.contains(&0));
        let edited = s.land.clone();
        let fresh = built_surface_of(&w, edited.clone());
        let mut worst: f64 = 0.0;
        for j in 8..28 {
            for i in 1..24 {
                let k = j * cols + i;
                let off = if wet(&edited, k) {
                    0.0
                } else {
                    (edited.h[k] as f64 / 100.0 - fresh.conformed[k] as f64).abs()
                };
                worst = worst.max(off);
            }
        }
        assert!(worst <= CUT_MAX + 0.02);
        let far = 20 * cols + 70;
        assert_eq!(edited.h[far], before[far]);
    }

    #[test]
    fn a_surface_made_directly_is_the_one_a_world_gives() {
        let (roads, paths) = (test_roads(), test_paths());
        let w = world(&roads, &paths);
        let direct = BuiltSurface::new(make_land(), &roads, surface_plots(&w), Vec::new(), 0.4);
        assert_eq!(
            direct.conformed,
            built_surface_of(&w, make_land()).conformed
        );
    }

    #[test]
    fn the_land_under_a_decks_dry_reach_lies_under_its_stone() {
        let mut land = blank_land(W, D, "follow");
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let x = i as f64 * LAND_CELL;
                let k = j * cols + i;
                if (58.0..=72.0).contains(&x) {
                    (land.h[k], land.wl[k]) = (-150, 0);
                } else {
                    land.h[k] = if x < 40.0 { 400 } else { 40 };
                }
            }
        }
        let deck = [46.0, 74.0];
        let street = [line(
            [0.0, 60.0],
            [140.0, 60.0],
            7.0,
            RoadKind::Country,
            [RoadEnd::Out, RoadEnd::Out],
            Some(deck),
        )];
        let w = SurfaceWorld {
            plots: vec![],
            roads: &street,
            paths: &[],
            facing: None,
            slope: Some(0.4),
            junctions: &[],
        };
        let surface = built_surface_of(&w, land);
        let mut checked = 0;
        let mut i = (deck[0] / LAND_CELL).ceil() as usize + 1;
        while i as f64 * LAND_CELL <= 58.0 - 4.0 {
            let mut j = ((60.0 - 5.5) / LAND_CELL).ceil() as usize;
            while j as f64 * LAND_CELL <= 60.0 + 5.5 {
                assert!(
                    (surface.conformed[j * cols + i] as f64)
                        < surface.road_y(0, i as f64 * LAND_CELL) - 0.6
                );
                checked += 1;
                j += 1;
            }
            i += 1;
        }
        assert!(checked > 10);
    }

    fn off_grain(rise_x: f64, rise_z: f64) -> Land {
        let mut l = blank_land(60.0, 60.0, "follow");
        let cols = l.cols as usize;
        for j in 0..l.rows as usize {
            for i in 0..cols {
                l.h[j * cols + i] =
                    js::round((rise_x * i as f64 + rise_z * j as f64) * LAND_CELL * 100.0) as i16;
            }
        }
        l
    }
    const LOT: [f64; 4] = [11.0, 17.0, 9.0, 19.0];

    #[test]
    fn the_land_drawn_just_outside_a_lots_edges_meets_its_pad() {
        let gentle = off_grain(0.01, 0.02);
        let s = BuiltSurface::new(
            gentle.clone(),
            &[],
            vec![lot(LOT[0], LOT[1], LOT[2], LOT[3], None, None)],
            Vec::new(),
            0.75,
        );
        let pad = s.pad_y(0);
        let out = 0.01;
        let mut t = 0.0;
        while t <= 1.0 {
            let (x, z) = (LOT[0] + LOT[2] * t, LOT[1] + LOT[3] * t);
            assert!((s.land_at(x, LOT[1] - out) - pad).abs() < 0.01);
            assert!((s.land_at(x, LOT[1] + LOT[3] + out) - pad).abs() < 0.01);
            assert!((s.land_at(LOT[0] - out, z) - pad).abs() < 0.01);
            assert!((s.land_at(LOT[0] + LOT[2] + out, z) - pad).abs() < 0.01);
            t += 0.125;
        }
        assert!((height_at(&gentle, 15.0, LOT[1] - out) - pad).abs() > 0.15);
    }

    #[test]
    fn a_cell_further_out_the_land_as_it_lies_stored_and_solved_again_the_same() {
        let gentle = off_grain(0.01, 0.02);
        let the_lot = || vec![lot(LOT[0], LOT[1], LOT[2], LOT[3], None, None)];
        let s = BuiltSurface::new(gentle.clone(), &[], the_lot(), Vec::new(), 0.75);
        let cols = gentle.cols as usize;
        assert!(close(
            s.conformed[6 * cols + 7] as f64,
            gentle.h[6 * cols + 7] as f64 / 100.0,
            4
        ));
        let again = BuiltSurface::new(
            Land {
                h: s.graded(),
                ..gentle
            },
            &[],
            the_lot(),
            Vec::new(),
            0.75,
        );
        assert!(close(again.pad_y(0), s.pad_y(0), 2));
        for k in 0..again.conformed.len() {
            assert!((again.conformed[k] - s.conformed[k]).abs() < 0.006);
        }
    }

    #[test]
    fn on_a_steep_slope_the_land_beside_a_lots_edge_meets_its_pad() {
        let steep = off_grain(0.0, 0.1);
        let s = BuiltSurface::new(
            steep.clone(),
            &[],
            vec![lot(LOT[0], LOT[1], LOT[2], LOT[3], None, None)],
            Vec::new(),
            0.75,
        );
        let k = 8 * steep.cols as usize + 7;
        let pad = s.pad_y(0);
        assert!((s.conformed[k] as f64 - pad).abs() < 0.01);
        for n in 1..=6 {
            let t = n as f64 / 7.0;
            for (x, z) in [
                (LOT[0] + LOT[2] * t, LOT[1] - 0.01),
                (LOT[0] + LOT[2] * t, LOT[1] + LOT[3] + 0.01),
                (LOT[0] - 0.01, LOT[1] + LOT[3] * t),
                (LOT[0] + LOT[2] + 0.01, LOT[1] + LOT[3] * t),
            ] {
                assert!((s.land_at(x, z) - pad).abs() < 0.01);
            }
        }
    }

    // ---- profileOf.test.ts ----

    fn profile_land(pond: bool) -> Land {
        let mut land = blank_land(400.0, 200.0, "follow");
        let cols = land.cols as usize;
        for j in 0..land.rows as usize {
            for i in 0..cols {
                let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
                let k = j * cols + i;
                if pond && (180.0..=220.0).contains(&x) {
                    land.wl[k] = 0;
                    land.h[k] = -200;
                    continue;
                }
                let ridge = 30.0 * (-((x - 300.0) / 25.0).powi(2)).exp();
                land.h[k] = js::round(
                    (6.0 * (x / 30.0).sin() + 0.04 * x + 1.5 * (z / 11.0).sin() + ridge) * 100.0,
                ) as i16;
            }
        }
        land
    }
    fn bend(a: [f64; 2], b: [f64; 2]) -> Vec<[f64; 2]> {
        let n = 1.0_f64.max(js::round(
            ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt() / 5.0,
        )) as usize;
        (0..=n)
            .map(|k| {
                let f = k as f64 / n as f64;
                [
                    a[0] + (b[0] - a[0]) * f,
                    a[1] + (b[1] - a[1]) * f + 6.0 * (f * std::f64::consts::PI).sin(),
                ]
            })
            .collect()
    }
    fn most(cut: &[f64]) -> f64 {
        cut.iter().fold(f64::NEG_INFINITY, |m, c| m.max(c.abs()))
    }

    #[test]
    fn a_road_on_its_own_as_the_surface_solves_it() {
        let land = profile_land(false);
        let points = bend([10.0, 100.0], [250.0, 120.0]);
        for kind in [RoadKind::Street, RoadKind::Lane, RoadKind::Country] {
            let p = profile_of(&points, kind, &land, (None, None));
            let mut road = line(
                [0.0, 0.0],
                [1.0, 0.0],
                7.0,
                kind,
                [RoadEnd::Dead, RoadEnd::Dead],
                None,
            );
            road.points = points.clone();
            let roads = [road];
            let solved = BuiltSurface::new(land.clone(), &roads, vec![], vec![], 0.5);
            let (s, y) = solved.profile(0);
            assert_eq!(p.s.len(), s.len());
            for i in 0..s.len() {
                assert!(close(p.s[i], s[i] as f64, 4));
                assert!((p.y[i] - y[i] as f64).abs() < 0.01);
            }
        }
    }

    #[test]
    fn within_its_grade_its_samples_where_they_stand_its_cut_against_the_land() {
        let land = profile_land(false);
        let p = profile_of(
            &bend([10.0, 100.0], [250.0, 120.0]),
            RoadKind::Street,
            &land,
            (None, None),
        );
        for i in 0..p.s.len() - 1 {
            assert!(
                (p.y[i + 1] - p.y[i]).abs() / (p.s[i + 1] - p.s[i])
                    <= grade(RoadKind::Street) + 1e-3
            );
        }
        assert!(close(p.x[0], 10.0, 4));
        assert!(close(*p.z.last().unwrap(), 120.0, 4));
        for i in 0..p.s.len() {
            assert!(close(
                p.cut[i],
                p.y[i] - height_at(&land, p.x[i], p.z[i]),
                4
            ));
        }
    }

    #[test]
    fn held_at_its_ends_where_it_joins_a_road() {
        let land = profile_land(false);
        let points = bend([10.0, 100.0], [250.0, 120.0]);
        let free = profile_of(&points, RoadKind::Street, &land, (None, None));
        let (a, b) = (free.y[0] + 1.5, free.y[free.y.len() - 1] - 1.0);
        let p = profile_of(&points, RoadKind::Street, &land, (Some(a), Some(b)));
        assert!(close(p.y[0], a, 4));
        assert!(close(p.y[p.y.len() - 1], b, 4));
        for i in 0..p.s.len() - 1 {
            assert!(
                (p.y[i + 1] - p.y[i]).abs() / (p.s[i + 1] - p.s[i])
                    <= grade(RoadKind::Street) + 1e-3
            );
        }
    }

    #[test]
    fn over_a_ridge_too_steep_for_a_street_cut_past_cut_max_a_country_road_less() {
        let land = profile_land(false);
        let over = bend([240.0, 60.0], [360.0, 60.0]);
        let street = profile_of(&over, RoadKind::Street, &land, (None, None));
        let country = profile_of(&over, RoadKind::Country, &land, (None, None));
        assert!(most(&street.cut) > CUT_MAX);
        assert!(most(&country.cut) < most(&street.cut));
        let flat = profile_of(
            &bend([20.0, 60.0], [140.0, 60.0]),
            RoadKind::Street,
            &land,
            (None, None),
        );
        assert!(most(&flat.cut) < CUT_MAX);
    }

    #[test]
    fn a_trail_lies_on_the_land_over_water_nothing_is_cut() {
        let land = profile_land(false);
        let trail = profile_of(
            &bend([10.0, 100.0], [250.0, 120.0]),
            RoadKind::Trail,
            &land,
            (None, None),
        );
        for i in 0..trail.s.len() {
            assert!(close(
                trail.y[i],
                height_at(&land, trail.x[i], trail.z[i]),
                4
            ));
            assert_eq!(trail.cut[i], 0.0);
        }
        let wet = profile_land(true);
        let across = profile_of(
            &bend([100.0, 150.0], [300.0, 150.0]),
            RoadKind::Country,
            &wet,
            (None, None),
        );
        let in_pond: Vec<usize> = (0..across.x.len())
            .filter(|&i| across.x[i] > 180.0 + LAND_CELL && across.x[i] < 220.0 - LAND_CELL)
            .collect();
        assert!(in_pond.len() > 5);
        for i in in_pond {
            assert_eq!(across.cut[i], 0.0);
        }
    }

    #[test]
    fn cheap_enough_for_every_pointer_move() {
        let land = profile_land(false);
        let long = bend([5.0, 20.0], [395.0, 180.0]);
        let t0 = std::time::Instant::now();
        for _ in 0..20 {
            profile_of(&long, RoadKind::Street, &land, (None, None));
        }
        // (The TS's 5 ms each; a debug build is slower than the release the game runs, so 4 times that here.)
        assert!(t0.elapsed().as_secs_f64() * 1000.0 / 20.0 < 20.0);
    }

    // ---- the goldens ----

    pub(crate) fn num(v: &Value) -> f64 {
        match v {
            Value::Number(n) => n.as_f64().unwrap(),
            Value::String(s) if s == "NaN" => f64::NAN,
            Value::String(s) if s == "Infinity" => f64::INFINITY,
            Value::String(s) if s == "-Infinity" => f64::NEG_INFINITY,
            Value::Null => f64::NAN,
            _ => panic!("not a number: {v}"),
        }
    }
    pub(crate) fn nums(v: &Value) -> Vec<f64> {
        v.as_array().unwrap().iter().map(num).collect()
    }
    pub(crate) fn same(a: f64, b: f64) -> bool {
        a == b || (a.is_nan() && b.is_nan())
    }
    pub(crate) fn same_all(what: &str, got: &[f64], want: &[f64]) {
        assert_eq!(got.len(), want.len(), "{what}: length");
        for (k, (g, w)) in got.iter().zip(want).enumerate() {
            assert!(same(*g, *w), "{what}[{k}]: {g} != {w}");
        }
    }
    pub(crate) fn land_of(v: &Value) -> Land {
        let mut land = blank_land(
            num(&v["cols"]) * LAND_CELL,
            num(&v["rows"]) * LAND_CELL,
            "follow",
        );
        land.h = nums(&v["h"]).iter().map(|&h| h as i16).collect();
        land.wl = nums(&v["wl"]).iter().map(|&h| h as i16).collect();
        land
    }
    fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }
    pub(crate) fn golden() -> Value {
        serde_json::from_str(include_str!("../goldens/surface.json")).unwrap()
    }
    fn plots_of(v: &Value) -> Vec<SurfacePlot> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|p| SurfacePlot {
                x: num(&p["x"]),
                z: num(&p["z"]),
                w: num(&p["w"]),
                d: num(&p["d"]),
                entry: p.get("entry").filter(|e| !e.is_null()).map(|e| Entry {
                    road: num(&e["road"]) as usize,
                    s: num(&e["s"]),
                }),
                front: p.get("front").map(|f| [num(&f[0]), num(&f[1])]),
            })
            .collect()
    }
    fn check_plots(what: &str, got: &[SurfacePlot], want: &Value) {
        assert_eq!(got, plots_of(want).as_slice(), "{what}");
    }

    /// Everything `dump` (g03.ts) wrote, against the surface.
    fn check(what: &str, s: &BuiltSurface, want: &Value) {
        let f = |v: &[f32]| v.iter().map(|&x| x as f64).collect::<Vec<f64>>();
        same_all(
            &format!("{what}.conformed"),
            &f(&s.conformed),
            &nums(&want["conformed"]),
        );
        same_all(
            &format!("{what}.graded"),
            &s.graded().iter().map(|&h| h as f64).collect::<Vec<_>>(),
            &nums(&want["graded"]),
        );
        for (i, p) in want["profiles"].as_array().unwrap().iter().enumerate() {
            let (gs, gy) = s.profile(i);
            same_all(&format!("{what}.profiles[{i}].s"), &f(gs), &nums(&p["s"]));
            same_all(&format!("{what}.profiles[{i}].y"), &f(gy), &nums(&p["y"]));
        }
        same_all(
            &format!("{what}.pads"),
            &(0..s.plots.len()).map(|i| s.pad_y(i)).collect::<Vec<_>>(),
            &nums(&want["pads"]),
        );
        same_all(
            &format!("{what}.entries"),
            &(0..s.plots.len()).map(|i| s.entry_y(i)).collect::<Vec<_>>(),
            &nums(&want["entries"]),
        );
        let js_: Vec<SurfaceJunction> = want["junctions"]
            .as_array()
            .unwrap()
            .iter()
            .map(|j| SurfaceJunction {
                x: num(&j["x"]),
                z: num(&j["z"]),
                y: num(&j["y"]),
                arms: j["arms"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|a| SurfaceArm {
                        road: num(&a["road"]) as usize,
                        from: num(&a["from"]),
                        to: num(&a["to"]),
                    })
                    .collect(),
            })
            .collect();
        assert_eq!(s.junction_heights(), js_, "{what}.junctions");
        let ov: Vec<SurfaceCrossing> = want["overpasses"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| SurfaceCrossing {
                over: num(&o["over"]) as usize,
                s: num(&o["s"]),
                under: num(&o["under"]) as usize,
                s_under: num(&o["sUnder"]),
                x: num(&o["x"]),
                z: num(&o["z"]),
                y_over: num(&o["yOver"]),
                y_under: num(&o["yUnder"]),
            })
            .collect();
        assert_eq!(s.overpasses(), ov, "{what}.overpasses");
        assert_eq!(
            s.roads_sig() as f64,
            num(&want["roadsSig"]),
            "{what}.roadsSig"
        );
        let sigs: Vec<f64> = [0.0, 64.0, 128.0]
            .iter()
            .flat_map(|&x| [0.0, 64.0].map(|z| s.chunk_sig(chunk_at(x, z)) as f64))
            .collect();
        same_all(
            &format!("{what}.chunkSigs"),
            &sigs,
            &nums(&want["chunkSigs"]),
        );
    }

    fn check_probes(what: &str, s: &BuiltSurface, want: &Value, w: f64, d: f64) {
        for (k, p) in want["probes"].as_array().unwrap().iter().enumerate() {
            let (x, z) = (
                ((k as f64 * 37.3) % w) + 0.25,
                ((k as f64 * 23.9) % d) + 0.5,
            );
            assert!(same(s.at(x, z), num(&p[0])), "{what}.probes[{k}].at");
            assert!(
                same(s.land_at(x, z), num(&p[1])),
                "{what}.probes[{k}].landAt"
            );
            assert!(
                same(s.ground_under(x, z), num(&p[2])),
                "{what}.probes[{k}].groundUnder"
            );
            assert!(
                same(s.pad_at(x, z).unwrap_or(f64::NAN), num(&p[3])),
                "{what}.probes[{k}].padAt"
            );
            let road = s.road_at(x, z);
            match road {
                Some((r, sr)) => assert!(
                    num(&p[4]["road"]) as usize == r && same(sr, num(&p[4]["s"])),
                    "{what}.probes[{k}].roadAt"
                ),
                None => assert!(p[4].is_null(), "{what}.probes[{k}].roadAt"),
            }
        }
    }

    fn world_of<'a>(
        v: &Value,
        roads: &'a [RoadPlan],
        paths: &'a [PathRect],
        junctions: &'a [JunctionInfo],
    ) -> SurfaceWorld<'a> {
        SurfaceWorld {
            plots: v["plots"]
                .as_array()
                .unwrap()
                .iter()
                .map(|p| [num(&p["x"]), num(&p["z"]), num(&p["w"]), num(&p["d"])])
                .collect(),
            roads,
            paths,
            facing: None,
            slope: v["meta"]["world"]["landscape"]["slope"].as_f64(),
            junctions,
        }
    }

    #[test]
    fn surfaces_match_the_goldens() {
        let g = golden();
        // The test world, an edit, a settle.
        let t = &g["test"];
        let roads: Vec<RoadPlan> = from(&t["world"]["meta"]["roads"]);
        let paths: Vec<PathRect> = from(&t["world"]["meta"]["paths"]);
        let facing = nums(&t["world"]["meta"]["facing"]);
        let mut w = world_of(&t["world"], &roads, &paths, &[]);
        w.facing = Some(&facing);
        check_plots("test.surfacePlots", &surface_plots(&w), &t["surfacePlots"]);
        let mut s = built_surface_of(&w, land_of(&t["land"]));
        check("test", &s, t);
        check_probes("test", &s, t, W, D);
        let rect = LandRect {
            i0: 10.0,
            j0: 25.0,
            i1: 30.0,
            j1: 45.0,
        };
        let cols = s.cols;
        for j in 25..45 {
            for i in 10..30 {
                s.land.h[j * cols + i] += 400;
            }
        }
        let change = s.update(&rect);
        let u = &g["update"];
        assert_eq!(
            change.roads,
            nums(&u["change"]["roads"])
                .iter()
                .map(|&r| r as usize)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            change.plots,
            nums(&u["change"]["plots"])
                .iter()
                .map(|&r| r as usize)
                .collect::<Vec<_>>()
        );
        let r = &u["change"]["rect"];
        assert_eq!(
            change.rect,
            Some(LandRect {
                i0: num(&r["i0"]),
                j0: num(&r["j0"]),
                i1: num(&r["i1"]),
                j1: num(&r["j1"])
            })
        );
        let versions: Vec<f64> = [
            chunk_at(30.0, 80.0),
            chunk_at(0.0, 0.0),
            chunk_at(64.0, 0.0),
        ]
        .iter()
        .map(|&c| s.version(c) as f64)
        .collect();
        same_all("update.versions", &versions, &nums(&u["versions"]));
        assert_eq!(s.moves() as f64, num(&u["moves"]));
        check("update", &s, u);
        check_probes("update", &s, u, W, D);
        let mut hilly = built_surface_of(&w, land_of(&t["land"]));
        for j in 12..24 {
            for i in 5..20 {
                hilly.land.h[j * cols + i] += 1200;
            }
        }
        let (more, change) = hilly.settle_cuts(
            &LandRect {
                i0: 5.0,
                j0: 12.0,
                i1: 20.0,
                j1: 24.0,
            },
            SETTLE_PASSES,
            None,
        );
        let st = &g["settle"];
        let m = &st["settled"]["rect"];
        assert_eq!(
            more,
            Some(LandRect {
                i0: num(&m["i0"]),
                j0: num(&m["j0"]),
                i1: num(&m["i1"]),
                j1: num(&m["j1"])
            })
        );
        assert_eq!(
            change.roads,
            nums(&st["settled"]["change"]["roads"])
                .iter()
                .map(|&r| r as usize)
                .collect::<Vec<_>>()
        );
        assert_eq!(
            change.plots,
            nums(&st["settled"]["change"]["plots"])
                .iter()
                .map(|&r| r as usize)
                .collect::<Vec<_>>()
        );
        same_all(
            "settle.h",
            &hilly.land.h.iter().map(|&h| h as f64).collect::<Vec<_>>(),
            &nums(&st["h"]),
        );
        check("settle", &hilly, st);

        // The small cases.
        let ss = &g["steepStreet"];
        let street: Vec<RoadPlan> = from(&ss["roads"]);
        let s = BuiltSurface::new(
            land_of(&ss["land"]),
            &street,
            plots_of(&ss["lots"]),
            vec![],
            0.4,
        );
        check("steepStreet", &s, ss);
        check_probes("steepStreet", &s, ss, 120.0, 60.0);
        let tc = &g["touching"];
        let s = BuiltSurface::new(
            land_of(&tc["land"]),
            &[],
            plots_of(&tc["lots"]),
            vec![],
            0.4,
        );
        check("touching", &s, tc);
        let dk = &g["deck"];
        let roads: Vec<RoadPlan> = from(&dk["world"]["meta"]["roads"]);
        let s = built_surface_of(
            &world_of(&dk["world"], &roads, &[], &[]),
            land_of(&dk["land"]),
        );
        check("deck", &s, dk);
        check_probes("deck", &s, dk, W, D);
        for (n, og) in g["offGrain"].as_array().unwrap().iter().enumerate() {
            let s = BuiltSurface::new(
                land_of(&og["land"]),
                &[],
                plots_of(&og["lots"]),
                vec![],
                0.75,
            );
            check(&format!("offGrain[{n}]"), &s, og);
            check_probes(&format!("offGrain[{n}]"), &s, og, 60.0, 60.0);
        }

        // The big world: motorway pair, overpass, ramp, towns apart, ring, junctions.
        let b = &g["big"];
        let roads: Vec<RoadPlan> = from(&b["world"]["meta"]["roads"]);
        let paths: Vec<PathRect> = from(&b["world"]["meta"]["paths"]);
        let facing = nums(&b["world"]["meta"]["facing"]);
        let junctions: Vec<JunctionInfo> = from(&b["world"]["junctions"]);
        let mut w = world_of(&b["world"], &roads, &paths, &junctions);
        w.facing = Some(&facing);
        check_plots("big.surfacePlots", &surface_plots(&w), &b["surfacePlots"]);
        let s = built_surface_of(&w, land_of(&b["land"]));
        check("big", &s, b);
        check_probes("big", &s, b, 400.0, 320.0);
        w.facing = None;
        check_plots("bigFronts", &surface_plots(&w), &g["bigFronts"]);
    }

    #[test]
    fn profiles_match_the_goldens() {
        let g = golden();
        let p = &g["profiles"];
        let land = land_of(&p["land"]);
        for (n, c) in p["cases"].as_array().unwrap().iter().enumerate() {
            let points: Vec<[f64; 2]> = from(&c["points"]);
            let kind: RoadKind = from(&c["kind"]);
            let ends = (c["ends"]["start"].as_f64(), c["ends"]["end"].as_f64());
            let got = profile_of(&points, kind, &land, ends);
            for key in ["s", "x", "z", "y", "cut"] {
                let v = match key {
                    "s" => &got.s,
                    "x" => &got.x,
                    "z" => &got.z,
                    "y" => &got.y,
                    _ => &got.cut,
                };
                same_all(&format!("profiles[{n}].{key}"), v, &nums(&c["out"][key]));
            }
        }
    }

    /// How long the golden's big world takes to solve (`cargo test --release -p client-worldgen surface_timing -- --ignored --nocapture`).
    #[test]
    #[ignore]
    fn surface_timing() {
        let g = golden();
        let b = &g["big"];
        let roads: Vec<RoadPlan> = from(&b["world"]["meta"]["roads"]);
        let paths: Vec<PathRect> = from(&b["world"]["meta"]["paths"]);
        let facing = nums(&b["world"]["meta"]["facing"]);
        let junctions: Vec<JunctionInfo> = from(&b["world"]["junctions"]);
        let mut w = world_of(&b["world"], &roads, &paths, &junctions);
        w.facing = Some(&facing);
        let land = land_of(&b["land"]);
        let t0 = std::time::Instant::now();
        for _ in 0..20 {
            built_surface_of(&w, land.clone());
        }
        println!(
            "[built surface] 400 x 320 m, 11 roads, 8 lots: {:.2} ms",
            t0.elapsed().as_secs_f64() * 1000.0 / 20.0
        );
    }
}
