//! A land the town follows: a port of web/src/game/landFollow.ts (G-03).
//!
//! A place's land with its town graded into it (`with_land`): seeded bare from the generator's heights
//! (`seed_bare`), given gentle ground under its towns (`gentle_under`), its roads and lots graded in (`grade_land`,
//! `built_surface.rs`); the slope limits checked (`measure_land`) and, last, given up to (`settle_land`); step 2's
//! settle that gives nothing up but refuses the edits that broke a limit (`settle_edit`).
//!
//! What the TS reads of a world (`FollowWorld`: a `Pick` of `WorldStructure`) is a trait here, so the town's
//! preview and a full structure both serve.

use std::collections::{BTreeSet, HashMap, HashSet};

use client_base::content_types_b::CareerCategory;
use client_base::js;
use client_base::noise::{fbm, ridged, smoothstep};
use client_base::pmath;
use client_base::protocol_town::{
    Hills, LandscapeParams, PlaceKind, PlotInfo, RoadEnd, RoadKind, RoadPlan, TownPlace, WorldMeta,
    WorldZone, ZoneKind, default_landscape,
};
use client_base::protocol_world::{JunctionInfo, WorldStructure};

use crate::built_surface::{
    BRIDGE_CLEAR, BuiltSurface, CUT_MAX, RETAIN_MAX, SurfaceWorld, built_surface_of, cut_most_of,
    grade, jmax, jmin, profile_of, surface_plots,
};
use crate::centre::densest_centre;
use crate::land::{
    COVER, COVER_CELL, LAND_CELL, Land, NONE, SEA_CM, blank_land, cover_span, height_at,
};
use crate::land_edit::{APRON, BuiltLand, Protection, ZONE_ORDER, deck_tiles, land_zones};
use crate::land_masks::{rle, unrle};
use crate::open_draft::{Centre, DraftHeights, GentleArea, GentleBox, GentlePlane};
use crate::places::{hours_for, kind_hours};
use crate::roads_basics::{Pt, lengths, point_at};
use crate::roads_index::{RoadIndex, with_crosses};
use crate::roads_query::nearest;
use crate::roads_shapes::COURT;
use crate::town_types::{Dropped, NeighbourhoodDraft, PlotSlot, Rect, SlopesGivenUp, SlotKind};

/// The steepest a town's or a village's ground is tilted (rise per m: `gentler`).
pub const GENTLE_TILT: f64 = 0.06;
/// An area's lots this near its box and streets (m) are on its gentle ground; those further out have their own.
const AREA_LOTS: f64 = 30.0;
/// How much more a town's or a village's plane has to say in the blend than a lone lot's.
const TOWN_SAY: f64 = 1000.0;
/// Dry land stays this far over the sea's level (m) in a world with water.
const DRY_OVER: f64 = 0.15;
/// The land beside water rises from this far over it (m), no steeper than the world's slope.
const SHORE_OVER: f64 = 0.1;
/// A pond's level lies this far below the lowest of the land round it (m).
const POND_BELOW: f64 = 0.1;
/// Water that reaches the world's edge or is bigger than this (m²) is at the sea's level.
const POND_MOST: f64 = 8000.0;
/// A pond whose level would come within this (m) of the sea's is at the sea's.
const POND_OVER: f64 = 0.2;
/// The deepest water (m), and its bed going down from the shore as the renderer's sheet's does.
const DEPTH_MOST: f64 = 4.0;
fn bed_below(e: f64) -> f64 {
    jmin(DEPTH_MOST, e * 0.22 + e * e * 0.004)
}

/// What of a world the seeding and the grading read: its size, plots and meta, and the sim's junctions.
pub trait FollowWorld {
    fn width(&self) -> f64;
    fn depth(&self) -> f64;
    fn plots(&self) -> &[PlotInfo];
    fn meta(&self) -> Option<&WorldMeta>;
    fn junctions(&self) -> &[JunctionInfo];
}

impl FollowWorld for WorldStructure {
    fn width(&self) -> f64 {
        self.width
    }
    fn depth(&self) -> f64 {
        self.depth
    }
    fn plots(&self) -> &[PlotInfo] {
        &self.plots
    }
    fn meta(&self) -> Option<&WorldMeta> {
        self.meta.as_ref()
    }
    fn junctions(&self) -> &[JunctionInfo] {
        self.junctions.as_deref().unwrap_or(&[])
    }
}

/// A world as the menus' preview has it (`FollowWorld`'s parts alone).
#[derive(Clone, Debug, PartialEq)]
pub struct FollowParts {
    pub width: f64,
    pub depth: f64,
    pub plots: Vec<PlotInfo>,
    pub meta: Option<WorldMeta>,
    pub junctions: Vec<JunctionInfo>,
}

impl FollowWorld for FollowParts {
    fn width(&self) -> f64 {
        self.width
    }
    fn depth(&self) -> f64 {
        self.depth
    }
    fn plots(&self) -> &[PlotInfo] {
        &self.plots
    }
    fn meta(&self) -> Option<&WorldMeta> {
        self.meta.as_ref()
    }
    fn junctions(&self) -> &[JunctionInfo] {
        &self.junctions
    }
}

/// What the surface reads of a world.
pub fn surface_world<W: FollowWorld>(w: &W) -> SurfaceWorld<'_> {
    let meta = w.meta();
    SurfaceWorld {
        plots: w.plots().iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
        roads: meta.and_then(|m| m.roads.as_deref()).unwrap_or(&[]),
        paths: meta.and_then(|m| m.paths.as_deref()).unwrap_or(&[]),
        facing: meta.and_then(|m| m.facing.as_deref()),
        slope: meta
            .and_then(|m| m.world.as_ref())
            .and_then(|l| l.landscape.slope),
        junctions: w.junctions(),
    }
}

/// The built land of a world (`landEdit.ts` `builtOf`).
pub fn built_of<W: FollowWorld>(w: &W) -> BuiltLand {
    BuiltLand {
        width: w.width(),
        depth: w.depth(),
        plots: w.plots().iter().map(|p| [p.x, p.z, p.w, p.d]).collect(),
        roads: w.meta().and_then(|m| m.roads.clone()).unwrap_or_default(),
    }
}

/// `{ ...DEFAULT_LANDSCAPE, ...world.meta?.world?.landscape }`: a world's look (its landscape is whole in Rust).
fn look_of<W: FollowWorld>(w: &W) -> LandscapeParams {
    w.meta()
        .and_then(|m| m.world.as_ref())
        .map(|l| l.landscape.clone())
        .unwrap_or_else(default_landscape)
}

fn wet_at_k(l: &Land, k: usize) -> bool {
    l.wl[k] != NONE && l.wl[k] > l.h[k]
}

fn cm(v: f64) -> i16 {
    jmax(-32767.0, jmin(32767.0, js::round(v * 100.0))) as i16
}

/// `draft` with its land whose town follows its slopes (see the TS's `withLand`). `seeded`: given the land before it
/// is graded. `ease`: country roads whose land is eased to their own profile besides.
pub fn with_land<W: FollowWorld>(
    draft: &NeighbourhoodDraft,
    world: &W,
    seeded: Option<&mut dyn FnMut(Land)>,
    ease: &[RoadPlan],
) -> NeighbourhoodDraft {
    let Some(open) = &draft.open else {
        return draft.clone();
    };
    let land = match &open.land {
        Some(l) => (l.seeded == "follow").then(|| l.clone()),
        None => open.heights.as_ref().map(|_| seed_bare(draft)),
    };
    let Some(mut land) = land else {
        return draft.clone();
    };
    let areas: Vec<f64> = draft.slots.iter().map(|s| s.area.unwrap_or(0.0)).collect();
    let gentle = gentle_under(&mut land, world, &areas, None, None, None);
    if !ease.is_empty() {
        ease_along(&mut land, ease, look_of(world).rise);
    }
    if let Some(f) = seeded {
        f(land.clone());
    }
    grade_land(&mut land, &surface_world(world));
    let mut open = open.clone();
    open.land = Some(land);
    open.gentle = Some(gentle);
    NeighbourhoodDraft {
        open: Some(open),
        ..draft.clone()
    }
}

// ---- the limits checked, and the last resort -------------------------------------------------

/// How a world's built land sits on its land (`measure_land`).
#[derive(Clone, Debug, PartialEq)]
pub struct Slopes {
    /// The steepest of each kind of way (rise per m), in the order first met.
    pub grade: Vec<(RoadKind, f64)>,
    pub retain_land: f64,
    pub retain_lot: f64,
    pub retain_road: f64,
    pub cut_road: f64,
    pub cut_lot: f64,
    pub clear: f64,
    pub drift: f64,
}

/// Which limit a road or a pad breaks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverWhat {
    Climb,
    Cut,
    Edge,
    EdgePad,
}

/// How far a road or a pad is over a slope limit: `by` how much and the limit `most`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Over {
    pub what: OverWhat,
    pub by: f64,
    pub most: f64,
}

/// What `measure_land` found over the limits (see the TS's `LandMeasure`); `over_*` in the order first noted.
#[derive(Clone, Debug, PartialEq)]
pub struct LandMeasure {
    pub slopes: Slopes,
    pub problems: Vec<String>,
    pub pads: BTreeSet<usize>,
    pub roads: BTreeSet<usize>,
    pub over_pads: Vec<(usize, Over)>,
    pub over_roads: Vec<(usize, Over)>,
}

fn kind_name(k: RoadKind) -> &'static str {
    match k {
        RoadKind::Street => "street",
        RoadKind::Lane => "lane",
        RoadKind::Country => "country",
        RoadKind::Trail => "trail",
        RoadKind::Avenue => "avenue",
        RoadKind::Motorway => "motorway",
        RoadKind::Ramp => "ramp",
    }
}

fn note(into: &mut Vec<(usize, Over)>, n: usize, o: Over) {
    if !into.iter().any(|e| e.0 == n) {
        into.push((n, o));
    }
}

/// Pads are filed for `measure_land` by cells this wide (m).
const PAD_CELL: f64 = 16.0;

/// The slope limits checked on `world`'s built land as the renderer works it out from `land`, against `seeded`
/// (see the TS's `measureLand`). `margin` (m) the limits are kept within besides; `drift`: whether to measure how far
/// the land stored is from the surface.
pub fn measure_land<W: FollowWorld>(
    world: &W,
    land: &Land,
    seeded: &Land,
    margin: f64,
    drift: bool,
) -> LandMeasure {
    let mut out: Vec<String> = Vec::new();
    let mut pads: BTreeSet<usize> = BTreeSet::new();
    let mut bad: BTreeSet<usize> = BTreeSet::new();
    let sw = surface_world(world);
    let surface = built_surface_of(&sw, land.clone());
    let roads = sw.roads;
    let mut slopes = Slopes {
        grade: Vec::new(),
        retain_land: 0.0,
        retain_lot: 0.0,
        retain_road: 0.0,
        cut_road: 0.0,
        cut_lot: 0.0,
        clear: f64::INFINITY,
        drift: 0.0,
    };
    let (mut over_pads, mut over_roads) = (Vec::new(), Vec::new());
    let (cut_most, edge_most) = (CUT_MAX - margin, RETAIN_MAX + 0.01 - margin);
    let mountains = world
        .meta()
        .and_then(|m| m.world.as_ref())
        .and_then(|w| w.options.as_ref())
        .is_some_and(|o| o.hills == Hills::Mountains);
    let n_ = |v: f64| js::number_to_string(v);
    for (i, r) in roads.iter().enumerate() {
        let kind = r.kind.unwrap_or(RoadKind::Street);
        let (s, y) = surface.profile(i);
        let mut steepest: f64 = 0.0;
        for k in 0..s.len().saturating_sub(1) {
            let ds = s[k + 1] as f64 - s[k] as f64;
            if ds > 0.5 {
                steepest = jmax(steepest, (y[k + 1] as f64 - y[k] as f64).abs() / ds);
            }
        }
        match slopes.grade.iter_mut().find(|g| g.0 == kind) {
            Some(g) => g.1 = jmax(g.1, steepest),
            None => slopes.grade.push((kind, jmax(0.0, steepest))),
        }
        if kind == RoadKind::Trail {
            continue;
        }
        let name = r.name.clone().unwrap_or_else(|| i.to_string());
        let kn = kind_name(kind);
        if steepest > grade(kind) + 0.01 {
            out.push(format!(
                "{kn} {name} climbs {} % (at most {} %)",
                js::to_fixed(steepest * 100.0, 1),
                n_(grade(kind) * 100.0)
            ));
            note(
                &mut over_roads,
                i,
                Over {
                    what: OverWhat::Climb,
                    by: steepest,
                    most: grade(kind),
                },
            );
            bad.insert(i);
        }
        let span = r.bridge.filter(|b| b[1] > b[0]);
        let ls = lengths(&r.points);
        let (mut clear, mut cut) = (f64::INFINITY, 0.0);
        for k in 0..s.len() {
            let sk = s[k] as f64;
            let p = point_at(&r.points, sk, &ls).p;
            let at = (jmin(seeded.rows - 1.0, jmax(0.0, js::round(p[1] / LAND_CELL))) * seeded.cols
                + jmin(seeded.cols - 1.0, jmax(0.0, js::round(p[0] / LAND_CELL))))
                as usize;
            if let Some(b) = span
                && sk >= b[0]
                && sk <= b[1]
            {
                if wet_at_k(land, at) {
                    clear = jmin(clear, y[k] as f64 - land.wl[at] as f64 / 100.0);
                }
                continue;
            }
            if surface.raised_at(i, sk) {
                continue;
            }
            if !wet_at_k(seeded, at) {
                cut = jmax(cut, (y[k] as f64 - height_at(seeded, p[0], p[1])).abs());
            }
        }
        slopes.cut_road = jmax(slopes.cut_road, cut);
        let most = cut_most_of(kind, mountains);
        if cut > most - margin {
            if cut > most {
                out.push(format!(
                    "{kn} {name} is cut {} m into the land or stands over it (at most {})",
                    js::to_fixed(cut, 1),
                    n_(most)
                ));
                note(
                    &mut over_roads,
                    i,
                    Over {
                        what: OverWhat::Cut,
                        by: cut,
                        most,
                    },
                );
            }
            bad.insert(i);
        }
        if span.is_some() {
            slopes.clear = jmin(slopes.clear, clear);
            if clear < BRIDGE_CLEAR - 0.01 {
                out.push(format!(
                    "the bridge on {name} clears its water by {} m (at least {})",
                    js::to_fixed(clear, 2),
                    n_(BRIDGE_CLEAR)
                ));
            }
        }
    }
    let index = RoadIndex::new(roads);
    let all = surface_plots(&sw);
    let mut cells: HashMap<i64, Vec<usize>> = HashMap::new();
    let key = |cx: f64, cz: f64| (cx * 65536.0 + cz) as i64;
    for (n, q) in all.iter().enumerate() {
        let mut cz = ((q.z - LAND_CELL) / PAD_CELL).floor();
        while cz <= ((q.z + q.d + LAND_CELL) / PAD_CELL).floor() {
            let mut cx = ((q.x - LAND_CELL) / PAD_CELL).floor();
            while cx <= ((q.x + q.w + LAND_CELL) / PAD_CELL).floor() {
                cells.entry(key(cx, cz)).or_default().push(n);
                cx += 1.0;
            }
            cz += 1.0;
        }
    }
    let pad_near = |x: f64, z: f64, skip: usize, by: f64| -> Option<usize> {
        for &n in cells
            .get(&key((x / PAD_CELL).floor(), (z / PAD_CELL).floor()))
            .map(|v| v.as_slice())
            .unwrap_or(&[])
        {
            let q = &all[n];
            if n != skip
                && x >= q.x - by
                && x <= q.x + q.w + by
                && z >= q.z - by
                && z <= q.z + q.d + by
            {
                return Some(n);
            }
        }
        None
    };
    let plots = world.plots();
    let (ww, wd) = (world.width(), world.depth());
    for (n, p) in plots.iter().enumerate() {
        let pad = surface.pad_y(n);
        let mut cut: f64 = 0.0;
        let mut j = (p.z / LAND_CELL).ceil();
        while j <= ((p.z + p.d) / LAND_CELL).floor() {
            let mut i = (p.x / LAND_CELL).ceil();
            while i <= ((p.x + p.w) / LAND_CELL).floor() {
                if i >= 0.0 && j >= 0.0 && i < seeded.cols && j < seeded.rows {
                    cut = jmax(
                        cut,
                        (pad - seeded.h[(j * seeded.cols + i) as usize] as f64 / 100.0).abs(),
                    );
                }
                i += 1.0;
            }
            j += 1.0;
        }
        slopes.cut_lot = jmax(slopes.cut_lot, cut);
        if cut > cut_most {
            if cut > CUT_MAX {
                out.push(format!(
                    "lot {n} ({}×{} m) is cut {} m into the land or stands over it (at most {})",
                    n_(p.w),
                    n_(p.d),
                    js::to_fixed(cut, 1),
                    n_(CUT_MAX)
                ));
                note(
                    &mut over_pads,
                    n,
                    Over {
                        what: OverWhat::Cut,
                        by: cut,
                        most: CUT_MAX,
                    },
                );
            }
            pads.insert(n);
        }
        let mut edge = |x: f64, z: f64| {
            if x < 0.0 || z < 0.0 || x >= ww - 0.01 || z >= wd - 0.01 {
                return;
            }
            let step = (surface.at(x, z) - pad).abs();
            if let Some(other) = pad_near(x, z, n, LAND_CELL) {
                slopes.retain_lot = jmax(slopes.retain_lot, step);
                if step > edge_most {
                    let home_first = plots[n].public != plots[other].public;
                    let gives = if home_first {
                        if plots[n].public { other } else { n }
                    } else {
                        n.max(other)
                    };
                    if step > RETAIN_MAX + 0.01 {
                        out.push(format!(
                            "lot {n}'s edge stands {} m over the pad beside it (at most {})",
                            js::to_fixed(step, 2),
                            n_(RETAIN_MAX)
                        ));
                        note(
                            &mut over_pads,
                            gives,
                            Over {
                                what: OverWhat::EdgePad,
                                by: step,
                                most: RETAIN_MAX,
                            },
                        );
                    }
                    pads.insert(gives);
                }
            } else if index.on_road(x, z, LAND_CELL, None) {
                slopes.retain_road = jmax(slopes.retain_road, step);
            } else {
                slopes.retain_land = jmax(slopes.retain_land, step);
                if step > edge_most {
                    if step > RETAIN_MAX + 0.01 {
                        out.push(format!(
                            "lot {n}'s edge stands {} m over the land beside it (at most {})",
                            js::to_fixed(step, 2),
                            n_(RETAIN_MAX)
                        ));
                        note(
                            &mut over_pads,
                            n,
                            Over {
                                what: OverWhat::Edge,
                                by: step,
                                most: RETAIN_MAX,
                            },
                        );
                    }
                    pads.insert(n);
                }
            }
        };
        let mut t = 0.5;
        while t < p.w {
            edge(p.x + t, p.z - 0.3);
            edge(p.x + t, p.z + p.d + 0.3);
            t += 1.0;
        }
        let mut t = 0.5;
        while t < p.d {
            edge(p.x - 0.3, p.z + t);
            edge(p.x + p.w + 0.3, p.z + t);
            t += 1.0;
        }
    }
    if drift {
        let cols = land.cols as usize;
        let mut lot = vec![0_u8; land.h.len()];
        for p in plots {
            let mut j = (p.z / LAND_CELL).ceil();
            while j <= jmin(land.rows - 1.0, ((p.z + p.d) / LAND_CELL).floor()) {
                let mut i = (p.x / LAND_CELL).ceil();
                while i <= jmin(land.cols - 1.0, ((p.x + p.w) / LAND_CELL).floor()) {
                    lot[(j * land.cols + i) as usize] = 1;
                    i += 1.0;
                }
                j += 1.0;
            }
        }
        for k in 0..land.h.len() {
            if wet_at_k(land, k) {
                continue;
            }
            let (x, z) = ((k % cols) as f64 * LAND_CELL, (k / cols) as f64 * LAND_CELL);
            let on = if lot[k] != 0 {
                None
            } else {
                surface.road_at(x, z)
            };
            if let Some((r, s)) = on
                && let Some(b) = roads[r].bridge
                && s >= b[0]
                && s <= b[1]
            {
                continue;
            }
            let here = if lot[k] != 0 || on.is_some() {
                surface.at(x, z)
            } else {
                surface.conformed[k] as f64
            };
            slopes.drift = jmax(slopes.drift, (here - land.h[k] as f64 / 100.0).abs());
        }
    }
    LandMeasure {
        slopes,
        problems: out,
        pads,
        roads: bad,
        over_pads,
        over_roads,
    }
}

/// The last resort's rounds at most, and how far within the limits it keeps (m).
const SETTLE_ROUNDS: usize = 5;
const SETTLE_MARGIN: f64 = 0.15;

/// `draft` with its main town's centre made the densest again over the lots it has now.
fn recentred<W: FollowWorld>(draft: &NeighbourhoodDraft, world: &W) -> NeighbourhoodDraft {
    let Some(open) = &draft.open else {
        return draft.clone();
    };
    let Some(high) = open.high_streets.as_ref().and_then(|h| h.first()) else {
        return draft.clone();
    };
    let Some(area) = open.areas.get(high.area as usize) else {
        return draft.clone();
    };
    let Some(first) = open.centre.as_ref().and_then(|c| c.first()) else {
        return draft.clone();
    };
    let mut c: Centre = Centre {
        poly: first.poly.clone(),
        ..high.clone()
    };
    let plots = world.plots();
    let lots: Vec<(Rect, bool)> = draft
        .slots
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let p = &plots[i];
            (
                Rect {
                    x: p.x,
                    z: p.z,
                    w: p.w,
                    d: p.d,
                    look: None,
                },
                s.dress.is_some() && matches!(s.kind, SlotKind::Shop | SlotKind::Flats),
            )
        })
        .collect();
    let (w, d) = (draft.width as usize, draft.depth as usize);
    let water = unrle(&open.water, w * d);
    densest_centre(
        &mut c,
        &draft.roads,
        w,
        d,
        Some(&water),
        &draft.greens,
        &lots,
        &Rect {
            x: area.x,
            z: area.z,
            w: area.w,
            d: area.d,
            look: None,
        },
    );
    let mut open = open.clone();
    if let Some(centre) = open.centre.as_mut() {
        centre[0].poly = c.poly.clone();
    }
    open.high_streets = Some(vec![c]);
    NeighbourhoodDraft {
        open: Some(open),
        ..draft.clone()
    }
}

/// What `settle_land` gives: the draft, its preview, and what in it is still over a slope limit itself.
#[derive(Clone, Debug, PartialEq)]
pub struct Settled<W> {
    pub draft: NeighbourhoodDraft,
    pub world: W,
    pub marks: Vec<String>,
}

/// `with_land`, and the last resort (see the TS's `settleLand`). `preview`: the world as the menus' preview has it.
pub fn settle_land<W: FollowWorld>(
    laid: &NeighbourhoodDraft,
    preview: impl Fn(&NeighbourhoodDraft) -> W,
    mut seeded: Option<&mut dyn FnMut(Land)>,
    careers: &[CareerCategory],
    keep_roads: bool,
) -> Settled<W> {
    let mut draft = laid.clone();
    let mut given = SlopesGivenUp {
        lots: 0.0,
        roads: 0.0,
        courts: 0.0,
    };
    let mut ease: HashSet<String> = HashSet::new();
    let mut round = 0;
    loop {
        let world = preview(&unlanded(&draft));
        let mut first: Option<Land> = None;
        let eased: Vec<RoadPlan> = if ease.is_empty() {
            Vec::new()
        } else {
            draft
                .roads
                .iter()
                .filter(|r| ease.contains(&road_key(r)))
                .cloned()
                .collect()
        };
        let graded = with_land(&draft, &world, Some(&mut |l| first = Some(l)), &eased);
        let (Some(land), Some(first)) = (graded.open.as_ref().and_then(|o| o.land.as_ref()), first)
        else {
            return Settled {
                draft: graded,
                world,
                marks: Vec::new(),
            };
        };
        let courts = if keep_roads {
            Vec::new()
        } else {
            long_courts(&draft.roads)
        };
        let found = (round < SETTLE_ROUNDS)
            .then(|| measure_land(&world, land, &first, SETTLE_MARGIN, false));
        let next = found.as_ref().and_then(|f| {
            give_up(
                &draft, &world, f, &courts, &mut given, careers, &mut ease, keep_roads,
            )
        });
        let Some(next) = next else {
            if let Some(f) = seeded.as_mut() {
                f(first.clone());
            }
            let total = given.lots + given.roads + given.courts;
            let settled = if given.lots != 0.0 {
                recentred(&graded, &world)
            } else {
                graded.clone()
            };
            let measured = found.unwrap_or_else(|| measure_land(&world, land, &first, 0.0, false));
            let marks = over_of(&draft, &world, &measured)
                .into_iter()
                .map(|(k, _)| k)
                .collect();
            let draft = if total != 0.0 {
                let mut d = settled;
                let mut diag = d
                    .diagnostics
                    .clone()
                    .unwrap_or(crate::town_types::Diagnostics {
                        dropped: Vec::new(),
                        roads: None,
                        villages: None,
                        pieces: None,
                        slopes: None,
                        motorway: None,
                    });
                diag.slopes = Some(given);
                d.diagnostics = Some(diag);
                d
            } else {
                settled
            };
            return Settled {
                draft,
                world,
                marks,
            };
        };
        draft = next;
        round += 1;
    }
}

// ---- step 2's settle ---------------------------------------------------------------------------

/// An edit `settle_edit` refused: its index in the batch, why, and where.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EditRefusal {
    pub op: usize,
    pub why: String,
    pub at: Vec<Pt>,
    pub width: Option<f64>,
}

/// What `settle_edit` gives (see the TS's `EditSettled`).
#[derive(Clone, Debug, PartialEq)]
pub struct EditSettled<W> {
    pub draft: NeighbourhoodDraft,
    pub world: W,
    pub refused: Vec<EditRefusal>,
    pub marks: Vec<String>,
    pub step: usize,
}

/// What is over a limit, by its key, in the order first found: where, why in words, and a road's width.
#[derive(Clone, Debug, PartialEq)]
pub struct OverAt {
    pub at: Vec<Pt>,
    pub why: String,
    pub width: Option<f64>,
}
type OverMap = Vec<(String, OverAt)>;

fn set_over(map: &mut OverMap, key: String, v: OverAt) {
    match map.iter_mut().find(|e| e.0 == key) {
        Some(e) => e.1 = v,
        None => map.push((key, v)),
    }
}

/// Step 2's settle (see the TS's `settleEdit`). `steps`: the plans the batch went through, the first the plan last
/// settled, the last `plan`; `before`: what was over a limit in the last settle.
pub fn settle_edit<W: FollowWorld>(
    plan: &NeighbourhoodDraft,
    preview: impl Fn(&NeighbourhoodDraft) -> W,
    before: Option<&[String]>,
    steps: Option<&[NeighbourhoodDraft]>,
) -> EditSettled<W> {
    let path: Vec<&NeighbourhoodDraft> = match steps {
        Some(s) if s.len() > 1 => s[..s.len() - 1]
            .iter()
            .chain(std::iter::once(plan))
            .collect(),
        _ => vec![plan],
    };
    let mut at = path.len() - 1;
    let mut settled = settle_once(plan, &preview);
    let mut refused: Vec<EditRefusal> = Vec::new();
    if at > 0 {
        let mut first: Option<(NeighbourhoodDraft, W, OverMap)> = None;
        let had: HashSet<String> = match before {
            Some(b) => b.iter().cloned().collect(),
            None => {
                let f = settle_once(path[0], &preview);
                let keys = f.2.iter().map(|e| e.0.clone()).collect();
                first = Some(f);
                keys
            }
        };
        let things: Vec<Things> = path.iter().map(|d| things_of(d)).collect();
        loop {
            let fresh: Vec<&(String, OverAt)> =
                settled.2.iter().filter(|(k, _)| !had.contains(k)).collect();
            if fresh.is_empty() || at == 0 {
                break;
            }
            // (Each edit's reason, and whether the edit brought it in itself.)
            let mut blamed: Vec<(EditRefusal, bool)> = Vec::new();
            for (key, o) in fresh {
                let (op, own) = blame(key, &o.at, &things[..=at]);
                let r = EditRefusal {
                    op,
                    why: o.why.clone(),
                    at: o.at.clone(),
                    width: o.width.filter(|w| *w != 0.0),
                };
                match blamed.iter_mut().find(|b| b.0.op == op) {
                    None => blamed.push((r, own)),
                    Some(b) if own && !b.1 => *b = (r, own),
                    _ => {}
                }
            }
            for (r, _) in &blamed {
                if !refused.iter().any(|q| q.op == r.op) {
                    refused.push(r.clone());
                }
            }
            at = blamed.iter().map(|b| b.0.op).min().unwrap();
            settled = if at == 0 && first.is_some() {
                first.take().unwrap()
            } else {
                settle_once(path[at], &preview)
            };
        }
        refused.sort_by_key(|r| r.op);
    }
    let marks = settled.2.iter().map(|e| e.0.clone()).collect();
    EditSettled {
        draft: settled.0,
        world: settled.1,
        refused,
        marks,
        step: at,
    }
}

/// `plan` settled as `settle_edit` settles it, giving nothing up: the draft, its preview, what is over a limit.
fn settle_once<W: FollowWorld>(
    plan: &NeighbourhoodDraft,
    preview: &impl Fn(&NeighbourhoodDraft) -> W,
) -> (NeighbourhoodDraft, W, OverMap) {
    let open = plan.open.as_ref();
    let Some(laid) = open
        .and_then(|o| o.land.as_ref())
        .filter(|l| l.seeded == "follow")
    else {
        return (plan.clone(), preview(plan), Vec::new());
    };
    let open = open.unwrap();
    let world = preview(&unlanded(plan));
    let mut land = laid.clone();
    let (guard, zones) = open_under_built(&mut land, &world, &open.zones);
    let (w, d) = (plan.width as usize, plan.depth as usize);
    let mut walk = unrle(&open.water, w * d);
    for r in &plan.roads {
        if let Some(b) = r.bridge.filter(|b| b[1] > b[0]) {
            deck_tiles(r, b, plan.width, plan.depth, |t| walk[t] = 0);
        }
    }
    let areas: Vec<f64> = plan.slots.iter().map(|s| s.area.unwrap_or(0.0)).collect();
    let smooth = smooth_heights(&land);
    let gentle = gentle_under(
        &mut land,
        &world,
        &areas,
        open.gentle.as_deref(),
        Some(&guard.dist),
        Some(&smooth),
    );
    let seeded = land.clone();
    grade_land(&mut land, &surface_world(&world));
    let over = over_of(
        plan,
        &world,
        &measure_land(&world, &land, &seeded, 0.0, false),
    );
    let mut open = open.clone();
    open.land = Some(land);
    open.zones = zones;
    open.water = rle(&walk);
    open.gentle = Some(gentle);
    (
        NeighbourhoodDraft {
            open: Some(open),
            ..plan.clone()
        },
        world,
        over,
    )
}

/// The cover of `land` opened under and by what `world` builds (within 2 m), and `zones` with their woods, meadows and
/// fields made again from it. The guard measured from what is built, for the gentle ground.
pub fn open_under_built<W: FollowWorld>(
    land: &mut Land,
    world: &W,
    zones: &[WorldZone],
) -> (Protection, Vec<WorldZone>) {
    let guard = Protection::new(
        land.cols as usize,
        land.rows as usize,
        Some(&built_of(world)),
    );
    let cw = cover_span(land.cols) as usize;
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let c = (COVER_CELL / LAND_CELL) as usize;
    for r in 0..cover_span(land.rows) as usize {
        for q in 0..cw {
            if guard.dist[(rows - 1).min(r * c + 1) * cols + (cols - 1).min(q * c + 1)] <= 2.0 {
                land.cover[r * cw + q] = COVER.open;
            }
        }
    }
    let cover = land_zones(land, false, true);
    let out = ZONE_ORDER
        .iter()
        .flat_map(|&kind| {
            let from = if matches!(kind, ZoneKind::Fields | ZoneKind::Meadow | ZoneKind::Woods) {
                &cover[..]
            } else {
                zones
            };
            from.iter().filter(move |z| z.kind == kind).cloned()
        })
        .collect();
    (guard, out)
}

/// What `found` says is over a slope limit itself, by its key.
fn over_of<W: FollowWorld>(plan: &NeighbourhoodDraft, world: &W, found: &LandMeasure) -> OverMap {
    let mut over: OverMap = Vec::new();
    for &(i, o) in &found.over_roads {
        let r = &plan.roads[i];
        let kind = kind_name(r.kind.unwrap_or(RoadKind::Street));
        let name = r.name.clone().unwrap_or_else(|| format!("the {kind}"));
        set_over(
            &mut over,
            road_key(r),
            OverAt {
                at: r.points.clone(),
                why: over_words(&o, &name, kind),
                width: Some(r.width),
            },
        );
    }
    let plots = world.plots();
    for &(n, o) in &found.over_pads {
        let p = &plots[n];
        let at = vec![[p.x, p.z], [p.x + p.w, p.z + p.d]];
        let s = &plan.slots[n];
        let name = if s.name.is_empty() {
            "the lot"
        } else {
            &s.name
        };
        set_over(
            &mut over,
            slot_key(s),
            OverAt {
                at,
                why: over_words(&o, name, "lot"),
                width: None,
            },
        );
    }
    over
}

/// How `o` breaks a slope limit, in words, of `name` (a road of `kind`, or a lot).
pub fn over_words(o: &Over, name: &str, kind: &str) -> String {
    let m = |v: f64| format!("{} m", js::to_fixed(v, 1));
    let pct = |v: f64| js::number_to_string(js::round(v * 100.0));
    match o.what {
        OverWhat::Climb => format!(
            "{name} would climb {} %, more than a {kind} may ({} %)",
            pct(o.by),
            pct(o.most)
        ),
        OverWhat::Cut => format!(
            "the ground under {name} would have to be dug out or built up {} ({} at most)",
            m(o.by),
            m(o.most)
        ),
        OverWhat::Edge => format!(
            "{name} would stand {} over the land beside it ({} at most)",
            m(o.by),
            m(o.most)
        ),
        OverWhat::EdgePad => format!(
            "{name} would stand {} over the lot beside it ({} at most)",
            m(o.by),
            m(o.most)
        ),
    }
}

fn tenth(v: f64) -> String {
    js::number_to_string(js::round(v * 10.0) / 10.0)
}

/// A road's key across edits: where it begins and ends, its points, kind and width.
fn road_key(r: &RoadPlan) -> String {
    let (a, b) = (r.points[0], r.points[r.points.len() - 1]);
    format!(
        "road {},{} {},{} {} {} {}",
        tenth(a[0]),
        tenth(a[1]),
        tenth(b[0]),
        tenth(b[1]),
        r.points.len(),
        kind_name(r.kind.unwrap_or(RoadKind::Street)),
        js::number_to_string(r.width)
    )
}

/// Where a lot stands, as the town edits name it (`edit/lots.ts` `lotKey`).
pub(crate) fn lot_key(s: &PlotSlot) -> String {
    format!(
        "{},{}",
        js::number_to_string(js::round(s.x)),
        js::number_to_string(js::round(s.z))
    )
}

/// A lot's key across edits: where it stands, the way it faces, its size and its house.
fn slot_key(s: &PlotSlot) -> String {
    let opt = |v: Option<f64>| v.map(js::number_to_string).unwrap_or_default();
    format!(
        "lot {} {} {} {}x{} {}",
        lot_key(s),
        s.facing as u8,
        s.lot.map(|l| l.name()).unwrap_or(""),
        opt(s.w),
        opt(s.d),
        s.template
    )
}

/// A plan's roads and lots by their keys, in the order first met, and where each is.
struct Things {
    list: Vec<(String, Vec<Pt>)>,
    index: HashMap<String, usize>,
}

impl Things {
    fn has(&self, k: &str) -> bool {
        self.index.contains_key(k)
    }
}

fn things_of(draft: &NeighbourhoodDraft) -> Things {
    let mut t = Things {
        list: Vec::new(),
        index: HashMap::new(),
    };
    let mut set = |k: String, v: Vec<Pt>| match t.index.get(&k) {
        Some(&i) => t.list[i].1 = v,
        None => {
            t.index.insert(k.clone(), t.list.len());
            t.list.push((k, v));
        }
    };
    for r in &draft.roads {
        set(road_key(r), r.points.clone());
    }
    for s in &draft.slots {
        set(slot_key(s), vec![[s.x, s.z]]);
    }
    t
}

/// Which edit what is over a limit (`key`, at `at`) is laid to, and whether it brought it in itself.
fn blame(key: &str, at: &[Pt], steps: &[Things]) -> (usize, bool) {
    let ops = steps.len() - 1;
    for i in (0..ops).rev() {
        if steps[i + 1].has(key) && !steps[i].has(key) {
            return (i, true);
        }
    }
    let (mut best, mut far) = (ops - 1, f64::INFINITY);
    for i in 0..ops {
        let (a, b) = (&steps[i], &steps[i + 1]);
        for (one, other) in [(b, a), (a, b)] {
            for (k, pts) in &one.list {
                if other.has(k) {
                    continue;
                }
                let d = apart(at, pts);
                if d <= far {
                    (best, far) = (i, d);
                }
            }
        }
    }
    (best, false)
}

/// The least distance between two sets of points (m; every 4th of a long one, and its ends).
fn apart(a: &[Pt], b: &[Pt]) -> f64 {
    let thin = |p: &[Pt]| -> Vec<Pt> {
        if p.len() > 16 {
            p.iter()
                .enumerate()
                .filter(|(i, _)| i % 4 == 0 || *i == p.len() - 1)
                .map(|(_, q)| *q)
                .collect()
        } else {
            p.to_vec()
        }
    };
    let mut d = f64::INFINITY;
    for [x, z] in thin(a) {
        for [u, v] in thin(b) {
            d = jmin(d, pmath::hypot(x - u, z - v));
        }
    }
    d
}

/// `draft` without its land.
fn unlanded(draft: &NeighbourhoodDraft) -> NeighbourhoodDraft {
    let mut d = draft.clone();
    if let Some(o) = d.open.as_mut() {
        o.land = None;
    }
    d
}

/// A dead end reaching past `COURT` m beyond the last road it meets: its road, its end, how far along the last meeting is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Court {
    road: usize,
    end: usize,
    at: f64,
}

fn long_courts(roads: &[RoadPlan]) -> Vec<Court> {
    let mut joins: Vec<Vec<f64>> = vec![Vec::new(); roads.len()];
    for (i, r) in roads.iter().enumerate() {
        for end in [r.points[0], r.points[r.points.len() - 1]] {
            for (j, o) in roads.iter().enumerate() {
                if j == i {
                    continue;
                }
                let near = nearest(&o.points, end[0], end[1], None);
                if near.dist <= jmax(o.width, r.width) / 2.0 + 1.0 {
                    joins[j].push(near.s);
                }
            }
        }
    }
    let mut out = Vec::new();
    for (i, r) in roads.iter().enumerate() {
        if r.kind == Some(RoadKind::Trail) {
            continue;
        }
        let big_l = *lengths(&r.points).last().unwrap();
        for e in [0, 1] {
            if r.ends[e] != RoadEnd::Dead {
                continue;
            }
            let last = joins[i]
                .iter()
                .fold(0.0, |m, &s| jmax(m, if e == 1 { s } else { big_l - s }));
            if big_l - last > COURT + 0.5 {
                out.push(Court {
                    road: i,
                    end: e,
                    at: if e == 1 { last } else { big_l - last },
                });
            }
        }
    }
    out
}

/// `draft` without what `found` and `courts` say breaks the limits (see the TS's `giveUp`); None if it gives up nothing.
#[allow(clippy::too_many_arguments)]
fn give_up<W: FollowWorld>(
    draft: &NeighbourhoodDraft,
    world: &W,
    found: &LandMeasure,
    courts: &[Court],
    given: &mut SlopesGivenUp,
    careers: &[CareerCategory],
    ease: &mut HashSet<String>,
    keep_roads: bool,
) -> Option<NeighbourhoodDraft> {
    let open = draft.open.as_ref()?;
    let entries = surface_plots(&surface_world(world));
    let mut lots: BTreeSet<usize> = found.pads.clone();
    let mut roads: Vec<RoadPlan> = draft.roads.clone();
    let mut gone: BTreeSet<usize> = BTreeSet::new();
    let mut eased = false;
    for &r in &found.roads {
        if roads[r].kind != Some(RoadKind::Country) {
            continue;
        }
        let mut without = gone.clone();
        without.insert(r);
        if keep_roads || !one_network(&roads, &without) {
            let key = road_key(&roads[r]);
            if found
                .over_roads
                .iter()
                .find(|o| o.0 == r)
                .is_some_and(|o| o.1.what == OverWhat::Cut)
                && !ease.contains(&key)
            {
                eased = true;
                ease.insert(key);
            }
            continue;
        }
        gone.insert(r);
        given.roads += 1.0;
    }
    // A road's end that joined one left out, meeting nothing now: cut back to the last road that meets it (its lots past
    // that left out), not left in the air. Dead ends too long, cut back to `COURT` m past the last road they meet.
    let mut hung: Vec<(Court, f64)> = Vec::new();
    for (i, r) in roads.iter().enumerate() {
        if gone.is_empty() || gone.contains(&i) {
            continue;
        }
        let big_l = *lengths(&r.points).last().unwrap();
        let others: Vec<&RoadPlan> = (0..roads.len())
            .filter(|&j| j != i && !gone.contains(&j))
            .map(|j| &roads[j])
            .collect();
        let reach = |o: &RoadPlan| jmax(o.width, r.width) / 2.0 + 1.0;
        for e in [0, 1] {
            let p = r.points[if e == 1 { r.points.len() - 1 } else { 0 }];
            if r.ends[e] != RoadEnd::Join
                || others
                    .iter()
                    .any(|o| nearest(&o.points, p[0], p[1], None).dist <= reach(o))
            {
                continue;
            }
            // (Where along it the others' ends meet it.)
            let mut met: Vec<f64> = Vec::new();
            for o in &others {
                for q in [o.points[0], o.points[o.points.len() - 1]] {
                    let n = nearest(&r.points, q[0], q[1], None);
                    if n.dist <= reach(o) {
                        met.push(n.s);
                    }
                }
            }
            let at = if e == 1 {
                met.iter().fold(0.0, |a, &b| jmax(a, b))
            } else {
                met.iter().fold(big_l, |a, &b| jmin(a, b))
            };
            if if e == 1 { at > 0.0 } else { at < big_l } {
                hung.push((
                    Court {
                        road: i,
                        end: e,
                        at,
                    },
                    0.0,
                ));
            }
        }
    }
    let mut cut: BTreeSet<usize> = BTreeSet::new();
    for (c, past) in hung.into_iter().chain(courts.iter().map(|&c| (c, COURT))) {
        // (One cut once this round: the next its own, cut again next round.)
        if gone.contains(&c.road) || cut.contains(&c.road) {
            continue;
        }
        let r = &roads[c.road];
        let ls = lengths(&r.points);
        let big_l = *ls.last().unwrap();
        let (from, to) = if c.end == 1 {
            (0.0, c.at + past)
        } else {
            (c.at - past, big_l)
        };
        let mut pts: Vec<Pt> = vec![point_at(&r.points, from, &ls).p];
        for k in 0..r.points.len() {
            if ls[k] > from && ls[k] < to {
                pts.push(r.points[k]);
            }
        }
        pts.push(point_at(&r.points, to, &ls).p);
        let mut trimmed = roads.clone();
        trimmed[c.road] = RoadPlan {
            points: pts,
            ..r.clone()
        };
        if !one_network(&trimmed, &gone) {
            continue;
        }
        roads = trimmed;
        cut.insert(c.road);
        if past != 0.0 {
            given.courts += 1.0;
        }
        for (n, p) in entries.iter().enumerate() {
            if let Some(e) = p.entry
                && e.road == c.road
                && (e.s < from - 0.5 || e.s > to + 0.5)
            {
                lots.insert(n);
            }
        }
    }
    for (n, p) in entries.iter().enumerate() {
        if let Some(e) = p.entry
            && gone.contains(&e.road)
        {
            lots.insert(n);
        }
    }
    if !eased
        && gone.is_empty()
        && lots.is_empty()
        && roads
            .iter()
            .zip(&draft.roads)
            .all(|(r, d)| r.points.len() == d.points.len())
    {
        return None;
    }
    let kept: Vec<usize> = (0..roads.len()).filter(|i| !gone.contains(i)).collect();
    let roads = with_crosses(kept.iter().map(|&i| roads[i].clone()).collect(), &kept);
    given.lots += lots.len() as f64;
    let mut dropped: Vec<Dropped> = draft
        .diagnostics
        .as_ref()
        .map(|d| d.dropped.clone())
        .unwrap_or_default();
    dropped.extend(
        draft
            .slots
            .iter()
            .filter(|s| lots.contains(&(s.index as usize)))
            .map(|s| Dropped {
                name: s.name.clone(),
                kind: s.kind,
                lot: s.lot,
                place: None,
            }),
    );
    let mut removed = remove_lots(
        &NeighbourhoodDraft {
            roads,
            ..draft.clone()
        },
        &lots,
    );
    if let Some(ro) = removed.open.as_mut()
        && let Some(after) = ro.places.as_ref()
        && let Some(places) = rehome(open.places.as_deref().unwrap_or(&[]), after, careers)
    {
        ro.places = Some(places);
    }
    let mut diag = draft
        .diagnostics
        .clone()
        .unwrap_or(crate::town_types::Diagnostics {
            dropped: Vec::new(),
            roads: None,
            villages: None,
            pieces: None,
            slopes: None,
            motorway: None,
        });
    diag.dropped = dropped;
    removed.diagnostics = Some(diag);
    Some(removed)
}

pub(crate) use crate::edit::lots::remove_lots;

/// The main town's places given back the careers that worked there at places given up (see the TS's `rehome`); None
/// if no career lost its place.
fn rehome(
    before: &[TownPlace],
    after: &[TownPlace],
    careers: &[CareerCategory],
) -> Option<Vec<TownPlace>> {
    let working = |list: &[TownPlace]| -> HashSet<String> {
        list.iter()
            .filter(|p| p.area == 0.0)
            .flat_map(|p| p.work.clone().unwrap_or_default())
            .collect()
    };
    let (had, still) = (working(before), working(after));
    let lost: Vec<&str> = careers
        .iter()
        .map(|c| c.id.as_str())
        .filter(|id| had.contains(*id) && !still.contains(*id))
        .collect();
    if lost.is_empty() {
        return None;
    }
    let mut out = after.to_vec();
    for id in lost {
        let kind = before
            .iter()
            .find(|p| p.area == 0.0 && p.work.as_ref().is_some_and(|w| w.iter().any(|x| x == id)))
            .unwrap()
            .kind;
        let at = [
            out.iter().position(|p| p.area == 0.0 && p.kind == kind),
            out.iter()
                .position(|p| p.area == 0.0 && p.kind == PlaceKind::Office),
        ]
        .into_iter()
        .flatten()
        .next();
        let Some(at) = at else { continue };
        let p = &out[at];
        let base = p
            .hours
            .clone()
            .or(if matches!(p.kind, PlaceKind::Park | PlaceKind::Outdoor) {
                None
            } else {
                kind_hours(p.kind)
            });
        let mut work = p.work.clone().unwrap_or_default();
        work.push(id.to_string());
        let hours = match base {
            Some(b) => Some(hours_for(&b, &[id], careers)),
            None => p.hours.clone(),
        };
        out[at] = TownPlace {
            work: Some(work),
            hours,
            ..p.clone()
        };
    }
    Some(out)
}

/// The land along each of `roads` eased to that road's own profile on it (see the TS's `easeAlong`).
fn ease_along(land: &mut Land, roads: &[RoadPlan], reach: f64) {
    let (cols, rows) = (land.cols, land.rows);
    for r in roads {
        let p = profile_of(&r.points, RoadKind::Country, land, (None, None));
        let (s, y) = (&p.s, &p.y);
        if s.is_empty() {
            continue;
        }
        let ls = lengths(&r.points);
        let half = r.width / 2.0;
        let far = half + reach;
        let lo = |v: &mut dyn Iterator<Item = f64>| v.fold(f64::INFINITY, jmin);
        let hi = |v: &mut dyn Iterator<Item = f64>| v.fold(f64::NEG_INFINITY, jmax);
        let (xmin, xmax) = (
            lo(&mut r.points.iter().map(|p| p[0])),
            hi(&mut r.points.iter().map(|p| p[0])),
        );
        let (zmin, zmax) = (
            lo(&mut r.points.iter().map(|p| p[1])),
            hi(&mut r.points.iter().map(|p| p[1])),
        );
        let (i0, i1) = (
            jmax(0.0, ((xmin - far) / LAND_CELL).floor()),
            jmin(cols - 1.0, ((xmax + far) / LAND_CELL).ceil()),
        );
        let (j0, j1) = (
            jmax(0.0, ((zmin - far) / LAND_CELL).floor()),
            jmin(rows - 1.0, ((zmax + far) / LAND_CELL).ceil()),
        );
        let height_along = |at: f64| {
            let mut k = 0;
            while k + 1 < s.len() && s[k + 1] < at {
                k += 1;
            }
            if k + 1 >= s.len() {
                return y[s.len() - 1];
            }
            let gap = s[k + 1] - s[k];
            let f = jmax(
                0.0,
                jmin(1.0, (at - s[k]) / if gap == 0.0 { 1.0 } else { gap }),
            );
            y[k] + f * (y[k + 1] - y[k])
        };
        let mut j = j0;
        while j <= j1 {
            let mut i = i0;
            while i <= i1 {
                let k = (j * cols + i) as usize;
                if !wet_at_k(land, k) {
                    let near = nearest(&r.points, i * LAND_CELL, j * LAND_CELL, Some(&ls));
                    if near.dist < far {
                        let w = 1.0 - smoothstep(half, far, near.dist);
                        let own = land.h[k] as f64 / 100.0;
                        land.h[k] = cm(own + w * (height_along(near.s) - own));
                    }
                }
                i += 1.0;
            }
            j += 1.0;
        }
    }
}

/// Whether the roads but those `without` are one network (as the sim joins them) with a road out of the world on it.
fn one_network(roads: &[RoadPlan], without: &BTreeSet<usize>) -> bool {
    let mut parent: Vec<usize> = (0..roads.len()).collect();
    fn find(p: &mut [usize], i: usize) -> usize {
        if p[i] == i {
            return i;
        }
        let r = find(p, p[i]);
        p[i] = r;
        r
    }
    for (i, r) in roads.iter().enumerate() {
        if without.contains(&i) {
            continue;
        }
        for end in [r.points[0], r.points[r.points.len() - 1]] {
            for (j, o) in roads.iter().enumerate() {
                if j == i || without.contains(&j) {
                    continue;
                }
                if nearest(&o.points, end[0], end[1], None).dist
                    <= jmax(o.width, r.width) / 2.0 + 1.0
                {
                    let (a, b) = (find(&mut parent, i), find(&mut parent, j));
                    parent[a] = b;
                }
            }
        }
    }
    let nets: HashSet<usize> = (0..roads.len())
        .filter(|i| !without.contains(i))
        .map(|i| find(&mut parent, i))
        .collect();
    nets.len() == 1
        && roads
            .iter()
            .enumerate()
            .any(|(i, r)| !without.contains(&i) && r.ends.contains(&RoadEnd::Out))
}

/// The roads, lots and the land round them graded into `land` (its heights changed in place; water left as it is):
/// the surface it was graded to (its own land graded too).
pub fn grade_land<'a>(land: &mut Land, world: &SurfaceWorld<'a>) -> BuiltSurface<'a> {
    let mut surface = built_surface_of(world, land.clone());
    let graded = surface.graded();
    land.h.copy_from_slice(&graded);
    surface.land.h = graded;
    surface
}

/// A place's bare land (step 1), from its draft with no town on it (see the TS's `seedBare`).
///
/// Panics as the TS throws: the draft has no heights.
pub fn seed_bare(draft: &NeighbourhoodDraft) -> Land {
    let open = draft
        .open
        .as_ref()
        .expect("seedBare: the draft has no heights");
    let heights = open
        .heights
        .as_ref()
        .expect("seedBare: the draft has no heights");
    let mut land = blank_land(draft.width, draft.depth, "follow");
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let look = draft
        .world
        .as_ref()
        .map(|w| w.landscape.clone())
        .unwrap_or_else(default_landscape);
    let seed = draft.seed.unwrap_or(1.0);
    let n = cols * rows;
    let mut h = vec![0.0_f32; n];
    let mountains = look.mountains.is_some_and(|m| m != 0.0 && !m.is_nan());
    for j in 0..rows {
        for i in 0..cols {
            let (x, z) = (i as f64 * LAND_CELL, j as f64 * LAND_CELL);
            let base = between(heights, x, z);
            let mut detail = (fbm(x * 0.018, z * 0.018, seed, 4, 0.0) - 0.5) * look.hills
                + base * 0.3 * (fbm(x * 0.012, z * 0.012, seed + 517.0, 3, 0.0) - 0.5);
            if mountains && base > 15.0 {
                detail += base
                    * 0.35
                    * (ridged(x * 0.0075, z * 0.0075, seed + 211.0, 5) - 0.5)
                    * smoothstep(15.0, 25.0, base);
            }
            h[j * cols + i] = (base + detail) as f32;
        }
    }
    let water: Vec<Vec<Pt>> = open
        .zones
        .iter()
        .filter(|z| z.kind == ZoneKind::Water)
        .map(|z| z.poly.clone())
        .collect();
    let wet = scan(&water, cols, rows, LAND_CELL, 0.0);
    let sea = SEA_CM as f64 / 100.0;
    if wet.contains(&1) {
        for k in 0..n {
            if wet[k] == 0 {
                h[k] = jmax(h[k] as f64, sea + DRY_OVER) as f32;
            }
        }
        let mut piece = vec![-1_i64; n];
        for start in 0..n {
            if wet[start] == 0 || piece[start] >= 0 {
                continue;
            }
            let mut members = vec![start];
            piece[start] = start as i64;
            let (mut edge, mut rim) = (false, f64::INFINITY);
            let mut m = 0;
            while m < members.len() {
                let k = members[m];
                let (i, j) = ((k % cols) as i64, (k / cols) as i64);
                if i == 0 || j == 0 || i == cols as i64 - 1 || j == rows as i64 - 1 {
                    edge = true;
                }
                for (ni, nj) in [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)] {
                    if ni < 0 || nj < 0 || ni >= cols as i64 || nj >= rows as i64 {
                        continue;
                    }
                    let q = nj as usize * cols + ni as usize;
                    if wet[q] == 0 {
                        rim = jmin(rim, h[q] as f64);
                    } else if piece[q] < 0 {
                        piece[q] = start as i64;
                        members.push(q);
                    }
                }
                m += 1;
            }
            let pond = !edge
                && members.len() as f64 * LAND_CELL * LAND_CELL <= POND_MOST
                && rim - POND_BELOW > sea + POND_OVER;
            let level = if pond {
                js::round((rim - POND_BELOW) * 100.0) as i16
            } else {
                SEA_CM
            };
            for &k in &members {
                land.wl[k] = level;
            }
        }
        let mut into: Vec<f32> = wet
            .iter()
            .map(|&w| if w != 0 { f32::INFINITY } else { 0.0 })
            .collect();
        chamfer(cols, rows, |k, n, d| {
            if into[n] as f64 + d < into[k] as f64 {
                into[k] = (into[n] as f64 + d) as f32;
            }
        });
        for k in 0..n {
            if wet[k] != 0 {
                h[k] = (land.wl[k] as f64 / 100.0 - bed_below(into[k] as f64)) as f32;
            }
        }
        shore_clamp(&mut h, &land.wl, cols, rows, look.slope.unwrap_or(0.5));
    }
    for k in 0..n {
        land.h[k] = cm(h[k] as f64);
    }
    let (cw, cd) = (
        cover_span(land.cols) as usize,
        cover_span(land.rows) as usize,
    );
    for (kind, code) in [
        (ZoneKind::Fields, COVER.fields),
        (ZoneKind::Meadow, COVER.meadow),
        (ZoneKind::Woods, COVER.woods),
    ] {
        let polys: Vec<Vec<Pt>> = open
            .zones
            .iter()
            .filter(|z| z.kind == kind)
            .map(|z| z.poly.clone())
            .collect();
        let mask = scan(&polys, cw, cd, COVER_CELL, COVER_CELL / 2.0);
        for (c, &v) in mask.iter().enumerate() {
            if v != 0 {
                land.cover[c] = code;
            }
        }
    }
    land
}

/// The dry land beside water brought down to no higher over the water than the world's slope takes it (see the TS's `shoreClamp`).
fn shore_clamp(h: &mut [f32], wl: &[i16], cols: usize, rows: usize, bank: f64) {
    let sea = SEA_CM as f64 / 100.0;
    let wet = |h: &[f32], k: usize| wl[k] != NONE && wl[k] as f64 / 100.0 > h[k] as f64;
    let mut top = vec![0.0_f32; cols * rows];
    let mut any = false;
    for k in 0..h.len() {
        top[k] = if wet(h, k) {
            (wl[k] as f64 / 100.0 + SHORE_OVER) as f32
        } else {
            f32::INFINITY
        };
        any = any || wet(h, k);
    }
    if !any {
        return;
    }
    chamfer(cols, rows, |k, n, d| {
        if top[n] as f64 + bank * d < top[k] as f64 {
            top[k] = (top[n] as f64 + bank * d) as f32;
        }
    });
    for k in 0..h.len() {
        if !wet(h, k) {
            h[k] = jmin(
                jmax(h[k] as f64, sea + DRY_OVER),
                jmax(top[k] as f64, sea + DRY_OVER),
            ) as f32;
        }
    }
}

/// How far the fine hills are smoothed out under and round what is built (samples either way, and how many times).
const SMOOTH_REACH: usize = 8;
const SMOOTH_PASSES: usize = 3;

/// The land's dry heights (m) with its finer hills smoothed out (see the TS's `smoothHeights`).
///
/// As the TS has it to the bit: its running sums are a typed array of `max(cols, rows) + 1`, shorter than a row and
/// its reach either way (`length + 2 R + 1`), so a sum past its end is lost and read back as NaN, and every sample
/// within `R` of a row's or a column's far end, spread `R` further each pass, keeps its own height (`weight` NaN).
/// Only the first samples of each row and column are smoothed. A TS bug, kept: the world pins hold it.
pub fn smooth_heights(land: &Land) -> Vec<f32> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let n = cols * rows;
    let mut sum = vec![0.0_f32; n];
    let mut weight = vec![0.0_f32; n];
    for k in 0..n {
        if wet_at_k(land, k) {
            continue;
        }
        sum[k] = (land.h[k] as f64 / 100.0) as f32;
        weight[k] = 1.0;
    }
    let size = cols.max(rows) + 1;
    let mut line = vec![0.0_f64; size];
    let big_r = SMOOTH_REACH;
    let blur = |a: &mut Vec<f32>, line: &mut Vec<f64>| {
        let mut out = vec![0.0_f32; n];
        for (count, length, stride, step) in [(rows, cols, cols, 1), (cols, rows, 1, cols)] {
            let src = if step == 1 { a.clone() } else { out.clone() };
            for r in 0..count {
                let at = |i: i64| {
                    src[r * stride + (i.clamp(0, length as i64 - 1) as usize) * step] as f64
                };
                let get = |line: &[f64], i: usize| line.get(i).copied().unwrap_or(f64::NAN);
                line[0] = 0.0;
                for i in 0..length + 2 * big_r {
                    let v = get(line, i) + at(i as i64 - big_r as i64);
                    if i + 1 < size {
                        line[i + 1] = v;
                    }
                }
                for i in 0..length {
                    let v = ((get(line, i + 2 * big_r + 1) - get(line, i)) / (2 * big_r + 1) as f64)
                        as f32;
                    if step == 1 {
                        out[r * stride + i * step] = v;
                    } else {
                        a[r * stride + i * step] = v;
                    }
                }
            }
        }
    };
    for _ in 0..SMOOTH_PASSES {
        blur(&mut sum, &mut line);
        blur(&mut weight, &mut line);
    }
    (0..n)
        .map(|k| {
            if weight[k] > 1e-6 {
                (sum[k] as f64 / weight[k] as f64) as f32
            } else {
                (land.h[k] as f64 / 100.0) as f32
            }
        })
        .collect()
}

/// Gentler ground under the towns, the villages and the lots out on their own of `world`, fitted into `land` (see the
/// TS's `gentleUnder`). `area_of`: each plot's area; `kept`, `dist`, `smooth`: what the caller has already. The areas'
/// planes used, in their order.
pub fn gentle_under<W: FollowWorld>(
    land: &mut Land,
    world: &W,
    area_of: &[f64],
    kept: Option<&[GentlePlane]>,
    dist: Option<&[f32]>,
    smooth: Option<&[f32]>,
) -> Vec<GentlePlane> {
    let (cols, rows) = (land.cols as usize, land.rows as usize);
    let look = look_of(world);
    let own_dist;
    let dist = match dist {
        Some(d) => d,
        None => {
            own_dist = Protection::new(cols, rows, Some(&built_of(world))).dist;
            &own_dist
        }
    };
    let own_smooth;
    let smooth = match smooth {
        Some(s) => s,
        None => {
            own_smooth = smooth_heights(land);
            &own_smooth
        }
    };
    let n = cols * rows;
    let dry = |l: &Land, k: usize| l.wl[k] == NONE || l.wl[k] <= l.h[k];
    let mut h = vec![0.0_f32; n];
    for k in 0..n {
        let own = land.h[k] as f64 / 100.0;
        h[k] = if dry(land, k) {
            (smooth[k] as f64
                + smoothstep(APRON, APRON + look.rise, dist[k] as f64) * (own - smooth[k] as f64))
                as f32
        } else {
            own as f32
        };
    }
    let meta = world.meta();
    let areas: Vec<[f64; 4]> = meta
        .and_then(|m| m.areas.as_ref())
        .map(|a| a.iter().map(|a| [a.x, a.z, a.w, a.d]).collect())
        .unwrap_or_default();
    let roads = meta.and_then(|m| m.roads.as_deref()).unwrap_or(&[]);
    let is_dry: Vec<bool> = (0..n).map(|k| dry(land, k)).collect();
    let planes = gentler(
        &mut h,
        cols,
        rows,
        dist,
        world,
        &areas,
        roads,
        area_of,
        look.rise,
        &is_dry,
        kept.unwrap_or(&[]),
    );
    shore_clamp(&mut h, &land.wl, cols, rows, look.slope.unwrap_or(0.5));
    for k in 0..n {
        if dry(land, k) {
            land.h[k] = cm(h[k] as f64);
        }
    }
    planes
}

/// The land eased under what is built towards gentle ground (see the TS's `gentler`).
#[allow(clippy::too_many_arguments)]
fn gentler<W: FollowWorld>(
    h: &mut [f32],
    cols: usize,
    rows: usize,
    dist: &[f32],
    world: &W,
    areas: &[[f64; 4]],
    roads: &[RoadPlan],
    area_of: &[f64],
    reach: f64,
    dry: &[bool],
    kept: &[GentlePlane],
) -> Vec<GentlePlane> {
    let c = LAND_CELL;
    let (colsf, rowsf) = (cols as f64, rows as f64);
    let grow = |b: &mut GentleBox, x0: f64, z0: f64, x1: f64, z1: f64| {
        *b = GentleBox {
            x0: jmin(b.x0, x0),
            z0: jmin(b.z0, z0),
            x1: jmax(b.x1, x1),
            z1: jmax(b.z1, z1),
        };
    };
    let kept_for: Vec<Option<&GentlePlane>> = areas
        .iter()
        .map(|a| {
            kept.iter().find(|g| {
                g.area.x == a[0] && g.area.z == a[1] && g.area.w == a[2] && g.area.d == a[3]
            })
        })
        .collect();
    let plots = world.plots();
    let boxes: Vec<GentleBox> = areas
        .iter()
        .enumerate()
        .map(|(n, a)| {
            if let Some(k) = kept_for[n] {
                return k.bbox;
            }
            let mut b = GentleBox {
                x0: a[0],
                z0: a[1],
                x1: a[0] + a[2],
                z1: a[1] + a[3],
            };
            for r in roads {
                if r.area.unwrap_or(-1.0) != n as f64
                    || matches!(r.kind, Some(RoadKind::Country) | Some(RoadKind::Trail))
                {
                    continue;
                }
                for &[x, z] in &r.points {
                    grow(&mut b, x, z, x, z);
                }
            }
            let near = b;
            for (i, p) in plots.iter().enumerate() {
                if area_of.get(i).copied().unwrap_or(n as f64) == n as f64
                    && p.x < near.x1 + AREA_LOTS
                    && p.x + p.w > near.x0 - AREA_LOTS
                    && p.z < near.z1 + AREA_LOTS
                    && p.z + p.d > near.z0 - AREA_LOTS
                {
                    grow(&mut b, p.x, p.z, p.x + p.w, p.z + p.d);
                }
            }
            b
        })
        .collect();
    let within = |b: &GentleBox, x: f64, z: f64| x >= b.x0 && x <= b.x1 && z >= b.z0 && z <= b.z1;
    let mut alone: Vec<GentleBox> = Vec::new();
    for p in plots {
        let f = GentleBox {
            x0: p.x,
            z0: p.z,
            x1: p.x + p.w,
            z1: p.z + p.d,
        };
        if !boxes
            .iter()
            .any(|b| within(b, (f.x0 + f.x1) / 2.0, (f.z0 + f.z1) / 2.0))
        {
            alone.push(f);
        }
    }
    struct Plane {
        bbox: GentleBox,
        a: f64,
        bx: f64,
        bz: f64,
        cx: f64,
        cz: f64,
        town: bool,
    }
    let mut planes: Vec<Plane> = Vec::new();
    let mut used: Vec<GentlePlane> = Vec::new();
    for (n, b) in boxes.iter().chain(&alone).enumerate() {
        let own = n >= boxes.len();
        if !own && let Some(k) = kept_for[n] {
            planes.push(Plane {
                bbox: *b,
                a: k.a,
                bx: k.bx,
                bz: k.bz,
                cx: k.cx,
                cz: k.cz,
                town: true,
            });
            used.push(k.clone());
            continue;
        }
        let (i0, i1) = (
            jmax(0.0, (b.x0 / c).ceil()),
            jmin(colsf - 1.0, (b.x1 / c).floor()),
        );
        let (j0, j1) = (
            jmax(0.0, (b.z0 / c).ceil()),
            jmin(rowsf - 1.0, (b.z1 / c).floor()),
        );
        let mut pts: Vec<[f64; 3]> = Vec::new();
        let mut j = j0;
        while j <= j1 {
            let mut i = i0;
            while i <= i1 {
                let k = (j * colsf + i) as usize;
                if own || dist[k] == 0.0 {
                    pts.push([i * c, j * c, h[k] as f64]);
                }
                i += 1.0;
            }
            j += 1.0;
        }
        if pts.is_empty() {
            continue;
        }
        let len = pts.len() as f64;
        let cx = pts.iter().fold(0.0, |t, p| t + p[0]) / len;
        let cz = pts.iter().fold(0.0, |t, p| t + p[1]) / len;
        let mean = pts.iter().fold(0.0, |t, p| t + p[2]) / len;
        let (mut sxx, mut sxz, mut szz, mut sxh, mut szh) = (0.0, 0.0, 0.0, 0.0, 0.0);
        for &[x, z, v] in &pts {
            let (dx, dz, dv) = (x - cx, z - cz, v - mean);
            sxx += dx * dx;
            sxz += dx * dz;
            szz += dz * dz;
            sxh += dx * dv;
            szh += dz * dv;
        }
        let det = sxx * szz - sxz * sxz;
        let (mut bx, mut bz) = if det.abs() > 1e-9 {
            ((sxh * szz - szh * sxz) / det, (szh * sxx - sxh * sxz) / det)
        } else {
            (
                if sxx > 0.0 { sxh / sxx } else { 0.0 },
                if szz > 0.0 { szh / szz } else { 0.0 },
            )
        };
        let tilt = pmath::hypot(bx, bz);
        if tilt > GENTLE_TILT {
            (bx, bz) = ((bx * GENTLE_TILT) / tilt, (bz * GENTLE_TILT) / tilt);
        }
        planes.push(Plane {
            bbox: *b,
            a: mean,
            bx,
            bz,
            cx,
            cz,
            town: !own,
        });
        if !own {
            let a = areas[n];
            used.push(GentlePlane {
                area: GentleArea {
                    x: a[0],
                    z: a[1],
                    w: a[2],
                    d: a[3],
                },
                bbox: *b,
                a: mean,
                bx,
                bz,
                cx,
                cz,
            });
        }
    }
    let n = cols * rows;
    let mut sum = vec![0.0_f64; n];
    let mut weight = vec![0.0_f64; n];
    let mut most = vec![0.0_f32; n];
    for p in &planes {
        let b = &p.bbox;
        let (i0, i1) = (
            jmax(0.0, ((b.x0 - reach) / c).ceil()),
            jmin(colsf - 1.0, ((b.x1 + reach) / c).floor()),
        );
        let (j0, j1) = (
            jmax(0.0, ((b.z0 - reach) / c).ceil()),
            jmin(rowsf - 1.0, ((b.z1 + reach) / c).floor()),
        );
        let mut j = j0;
        while j <= j1 {
            let mut i = i0;
            while i <= i1 {
                let (x, z) = (i * c, j * c);
                let off = pmath::hypot(
                    jmax(jmax(b.x0 - x, 0.0), x - b.x1),
                    jmax(jmax(b.z0 - z, 0.0), z - b.z1),
                );
                let w = 1.0 - smoothstep(0.0, reach, off);
                if w > 0.0 {
                    let k = (j * colsf + i) as usize;
                    let say = pmath::pow(w, 8.0) * if p.town { TOWN_SAY } else { 1.0 };
                    sum[k] += say * (p.a + p.bx * (x - p.cx) + p.bz * (z - p.cz));
                    weight[k] += say;
                    if w > most[k] as f64 {
                        most[k] = w as f32;
                    }
                }
                i += 1.0;
            }
            j += 1.0;
        }
    }
    for k in 0..n {
        if weight[k] > 0.0 && dry[k] {
            h[k] = (h[k] as f64 + most[k] as f64 * (sum[k] / weight[k] - h[k] as f64)) as f32;
        }
    }
    used
}

/// The generator's heights (m) at (`x`, `z`), between its cells' middles.
fn between(g: &DraftHeights, x: f64, z: f64) -> f64 {
    let gx = jmin(g.cols - 1.0, jmax(0.0, x / g.cell - 0.5));
    let gz = jmin(g.rows - 1.0, jmax(0.0, z / g.cell - 0.5));
    let (x0, z0) = (gx.floor(), gz.floor());
    let (x1, z1) = (jmin(g.cols - 1.0, x0 + 1.0), jmin(g.rows - 1.0, z0 + 1.0));
    let (u, v) = (gx - x0, gz - z0);
    let at = |c: f64, r: f64| g.h[(r * g.cols + c) as usize] as f64;
    (at(x0, z0) * (1.0 - u) + at(x1, z0) * u) * (1.0 - v)
        + (at(x0, z1) * (1.0 - u) + at(x1, z1) * u) * v
}

/// The points of a `gw` x `gd` grid inside `polys` (even-odd over them all).
fn scan(polys: &[Vec<Pt>], gw: usize, gd: usize, step: f64, offset: f64) -> Vec<u8> {
    let mut mask = vec![0_u8; gw * gd];
    for poly in polys {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in poly {
            (lo, hi) = (jmin(lo, p[1]), jmax(hi, p[1]));
        }
        let mut j = jmax(0.0, ((lo - offset) / step).ceil());
        while j < jmin(gd as f64, ((hi - offset) / step).floor() + 1.0) {
            let zc = j * step + offset;
            let mut xs: Vec<f64> = Vec::new();
            let mut b = poly.len().wrapping_sub(1);
            for a in 0..poly.len() {
                let ([xa, za], [xb, zb]) = (poly[a], poly[b]);
                if (za > zc) != (zb > zc) {
                    xs.push(((xb - xa) * (zc - za)) / (zb - za) + xa);
                }
                b = a;
            }
            xs.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
            let mut k = 0;
            while k + 1 < xs.len() {
                let mut i = jmax(0.0, ((xs[k] - offset) / step).ceil());
                while i < jmin(gw as f64, ((xs[k + 1] - offset) / step).ceil()) {
                    mask[(j as usize) * gw + i as usize] ^= 1;
                    i += 1.0;
                }
                k += 2;
            }
            j += 1.0;
        }
    }
    mask
}

/// Two chamfer passes over a `cols` x `rows` grid of `LAND_CELL` m samples.
fn chamfer(cols: usize, rows: usize, mut relax: impl FnMut(usize, usize, f64)) {
    let (side, diag) = (LAND_CELL, LAND_CELL * std::f64::consts::SQRT_2);
    for j in 0..rows {
        for i in 0..cols {
            let k = j * cols + i;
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
        for i in (0..cols).rev() {
            let k = j * cols + i;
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

#[cfg(test)]
mod tests {
    //! landFollow.slow.test.ts needs the generator (`generateWorld`, `runTownJob`, `populate`, `assembleTown`: G-06, G-07,
    //! G-08) and is not ported here. In its place, every number and word the TS gives on a made-up place's draft and
    //! preview (`goldens/follow.json`, from `goldens/g03.ts`), to the bit: its bare land, the smoothing, the gentle
    //! ground, the land graded and eased, the limits measured, the last resort (lots and a dead end given up, a road
    //! eased), step 2's settle and its refusals, and the lots removed.
    use super::*;
    use crate::built_surface::tests::{nums, same_all};
    use crate::open_draft::OpenWorldDraft;
    use crate::town_types::{Diagnostics, Shell, WorldInfo};
    use client_base::protocol_town::{CarPark, TownArea, WorldLook};
    use serde_json::{Value, json};
    use std::collections::BTreeMap;

    fn from<T: serde::de::DeserializeOwned>(v: &Value) -> T {
        serde_json::from_value(v.clone()).unwrap()
    }
    fn golden() -> Value {
        serde_json::from_str(include_str!("../goldens/follow.json")).unwrap()
    }
    fn ints<T: Copy + Into<f64>>(v: &[T]) -> Vec<f64> {
        v.iter().map(|&x| x.into()).collect()
    }

    fn draft_of(v: &Value) -> NeighbourhoodDraft {
        let o = &v["open"];
        let hs = &o["heights"];
        NeighbourhoodDraft {
            name: from(&v["name"]),
            size: None,
            width: from(&v["width"]),
            depth: from(&v["depth"]),
            slots: from(&v["slots"]),
            roads: from(&v["roads"]),
            greens: vec![],
            households: vec![],
            shells: Some(from(&v["shells"])),
            residents_most: None,
            seed: Some(from(&v["seed"])),
            world: Some(from::<WorldInfo>(&v["world"])),
            open: Some(OpenWorldDraft {
                areas: from(&o["areas"]),
                zones: from(&o["zones"]),
                water: from(&o["water"]),
                pads: from(&o["pads"]),
                parking: vec![],
                car_parks: Some(from(&o["carParks"])),
                places: Some(from(&o["places"])),
                centre: Some(from(&o["centre"])),
                high_streets: Some(from(&o["highStreets"])),
                squares: None,
                relief: None,
                heights: Some(DraftHeights {
                    cell: from(&hs["cell"]),
                    cols: from(&hs["cols"]),
                    rows: from(&hs["rows"]),
                    h: nums(&hs["h"]).iter().map(|&x| x as f32).collect(),
                }),
                land: None,
                plan: None,
                site: None,
                gentle: None,
                uses: None,
            }),
            diagnostics: None,
        }
    }

    /// The preview g03.ts gives the TS (`preview`).
    fn preview(d: &NeighbourhoodDraft) -> FollowParts {
        let w = d.world.as_ref().unwrap();
        let plots: Vec<Value> = d
            .slots
            .iter()
            .enumerate()
            .map(|(i, s)| json!({ "id": i, "name": s.name, "x": s.x, "z": s.z, "w": s.w, "d": s.d, "public": s.kind != SlotKind::House, "entry": null, "house": null, "angle": 0 }))
            .collect();
        let look = WorldLook {
            kind: "heath".into(),
            size: None,
            landscape: w.landscape.clone(),
            options: w.options.clone(),
            fields: None,
            town_seed: None,
            people_seed: None,
            shaped: None,
            edited: None,
        };
        let meta = json!({ "roads": d.roads, "areas": d.open.as_ref().unwrap().areas, "facing": d.slots.iter().map(|s| s.facing as u8).collect::<Vec<_>>(), "world": look });
        FollowParts {
            width: d.width,
            depth: d.depth,
            plots: from(&Value::Array(plots)),
            meta: Some(from(&meta)),
            junctions: vec![],
        }
    }

    fn check_land(what: &str, land: &Land, want: &Value) {
        same_all(&format!("{what}.h"), &ints(&land.h), &nums(&want["h"]));
        if !want["wl"].is_null() {
            same_all(&format!("{what}.wl"), &ints(&land.wl), &nums(&want["wl"]));
        }
        if !want["cover"].is_null() {
            same_all(
                &format!("{what}.cover"),
                &ints(&land.cover),
                &nums(&want["cover"]),
            );
        }
    }

    fn check_planes(what: &str, got: &[GentlePlane], want: &Value) {
        let want = want.as_array().unwrap();
        assert_eq!(got.len(), want.len(), "{what}");
        for (g, w) in got.iter().zip(want) {
            let a = &w["area"];
            let b = &w["box"];
            let v = [
                g.area.x, g.area.z, g.area.w, g.area.d, g.bbox.x0, g.bbox.z0, g.bbox.x1, g.bbox.z1,
                g.a, g.bx, g.bz, g.cx, g.cz,
            ];
            let e = [
                &a["x"], &a["z"], &a["w"], &a["d"], &b["x0"], &b["z0"], &b["x1"], &b["z1"],
                &w["a"], &w["bx"], &w["bz"], &w["cx"], &w["cz"],
            ]
            .map(crate::built_surface::tests::num);
            same_all(what, &v, &e);
        }
    }

    fn check_draft(what: &str, got: &NeighbourhoodDraft, want: &Value) {
        assert_eq!(
            got.slots,
            from::<Vec<PlotSlot>>(&want["slots"]),
            "{what}.slots"
        );
        assert_eq!(
            got.roads,
            from::<Vec<RoadPlan>>(&want["roads"]),
            "{what}.roads"
        );
        assert_eq!(
            got.shells,
            Some(from::<Vec<Shell>>(&want["shells"])),
            "{what}.shells"
        );
        assert_eq!(
            got.diagnostics,
            if want["diagnostics"].is_null() {
                None
            } else {
                Some(from::<Diagnostics>(&want["diagnostics"]))
            },
            "{what}.diagnostics"
        );
        let (o, w) = (got.open.as_ref().unwrap(), &want["open"]);
        assert_eq!(
            o.places,
            Some(from::<Vec<TownPlace>>(&w["places"])),
            "{what}.places"
        );
        assert_eq!(
            o.pads,
            from::<BTreeMap<u32, f64>>(&w["pads"]),
            "{what}.pads"
        );
        assert_eq!(
            o.car_parks,
            Some(from::<Vec<CarPark>>(&w["carParks"])),
            "{what}.carParks"
        );
        assert_eq!(o.areas, from::<Vec<TownArea>>(&w["areas"]), "{what}.areas");
        assert_eq!(o.centre, Some(from(&w["centre"])), "{what}.centre");
        assert_eq!(
            o.high_streets,
            Some(from(&w["highStreets"])),
            "{what}.highStreets"
        );
        assert_eq!(o.zones, from::<Vec<WorldZone>>(&w["zones"]), "{what}.zones");
        same_all(&format!("{what}.water"), &o.water, &nums(&w["water"]));
        match &o.land {
            Some(l) => check_land(&format!("{what}.land"), l, &w["land"]),
            None => assert!(w["land"].is_null(), "{what}.land"),
        }
        match &o.gentle {
            Some(g) => check_planes(&format!("{what}.gentle"), g, &w["gentle"]),
            None => assert!(w["gentle"].is_null(), "{what}.gentle"),
        }
    }

    fn strings(v: &Value) -> Vec<String> {
        from(v)
    }

    #[test]
    fn a_land_the_town_follows_matches_the_golden() {
        let g = golden();
        let draft = draft_of(&g["draft"]);
        let c = crate::world::tests::content();
        let careers = &c.career_categories;

        let bare = seed_bare(&draft);
        check_land("bare", &bare, &g["bare"]);
        same_all(
            "smooth",
            &smooth_heights(&bare)
                .iter()
                .map(|&v| v as f64)
                .collect::<Vec<_>>(),
            &nums(&g["smooth"]),
        );
        let world = preview(&draft);
        let mut gentle = bare.clone();
        let areas: Vec<f64> = draft.slots.iter().map(|s| s.area.unwrap_or(0.0)).collect();
        let planes = gentle_under(&mut gentle, &world, &areas, None, None, None);
        check_planes("planes", &planes, &g["planes"]);
        same_all("gentle", &ints(&gentle.h), &nums(&g["gentle"]));

        let mut seeded: Option<Land> = None;
        let laid = with_land(&draft, &world, Some(&mut |l| seeded = Some(l)), &[]);
        check_draft("laid", &laid, &g["laid"]);
        let seeded = seeded.unwrap();
        same_all("seeded", &ints(&seeded.h), &nums(&g["seeded"]));
        let eased = with_land(
            &draft,
            &world,
            None,
            &[draft.roads[2].clone(), draft.roads[5].clone()],
        );
        same_all(
            "eased",
            &ints(&eased.open.unwrap().land.unwrap().h),
            &nums(&g["eased"]),
        );

        let graded = laid.open.as_ref().unwrap().land.as_ref().unwrap();
        let m = measure_land(&world, graded, &seeded, 0.0, true);
        let want = &g["measured"];
        assert_eq!(m.problems, strings(&want["problems"]));
        assert_eq!(
            m.pads.iter().map(|&n| n as f64).collect::<Vec<_>>(),
            nums(&want["pads"])
        );
        assert_eq!(
            m.roads.iter().map(|&n| n as f64).collect::<Vec<_>>(),
            nums(&want["roads"])
        );
        let s = &want["slopes"];
        let got = [
            m.slopes.retain_land,
            m.slopes.retain_lot,
            m.slopes.retain_road,
            m.slopes.cut_road,
            m.slopes.cut_lot,
            m.slopes.clear,
            m.slopes.drift,
        ];
        let exp = [
            &s["retain"]["land"],
            &s["retain"]["lot"],
            &s["retain"]["road"],
            &s["cut"]["road"],
            &s["cut"]["lot"],
            &s["clear"],
            &s["drift"],
        ]
        .map(crate::built_surface::tests::num);
        same_all("slopes", &got, &exp);
        let grades: Vec<(String, f64)> = s["grade"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), v.as_f64().unwrap()))
            .collect();
        // (The golden's object comes back with its keys sorted.)
        let mut ours: Vec<(String, f64)> = m
            .slopes
            .grade
            .iter()
            .map(|(k, v)| (kind_name(*k).to_string(), *v))
            .collect();
        ours.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(ours, grades);
        let overs = |list: &[(usize, Over)], want: &Value| {
            let w = want.as_array().unwrap();
            assert_eq!(list.len(), w.len());
            for ((n, o), e) in list.iter().zip(w) {
                let what = match o.what {
                    OverWhat::Climb => "climb",
                    OverWhat::Cut => "cut",
                    OverWhat::Edge => "edge",
                    OverWhat::EdgePad => "edgePad",
                };
                assert_eq!(
                    (*n as f64, what, o.by, o.most),
                    (
                        e[0].as_f64().unwrap(),
                        e[1]["what"].as_str().unwrap(),
                        e[1]["by"].as_f64().unwrap(),
                        e[1]["most"].as_f64().unwrap()
                    )
                );
            }
        };
        overs(&m.over_pads, &want["over"]["pads"]);
        overs(&m.over_roads, &want["over"]["roads"]);

        let mut opened = bare.clone();
        let zones = draft.open.as_ref().unwrap().zones.clone();
        let (_, open_zones) = open_under_built(&mut opened, &world, &zones);
        assert_eq!(open_zones, from::<Vec<WorldZone>>(&g["openZones"]));
        same_all("opened", &ints(&opened.cover), &nums(&g["opened"]));

        let settled = settle_land(&draft, preview, None, careers, false);
        check_draft("settled", &settled.draft, &g["settled"]["draft"]);
        assert_eq!(settled.marks, strings(&g["settled"]["marks"]));
        let kept = settle_land(&draft, preview, None, careers, true);
        check_draft("kept", &kept.draft, &g["kept"]["draft"]);
        assert_eq!(kept.marks, strings(&g["kept"]["marks"]));

        // Step 2.
        let mut plan = settled.draft.clone();
        plan.open.as_mut().unwrap().land = Some(seeded.clone());
        let mut s1 = plan.clone();
        s1.slots.push(from(&g["edit"]["s1"]));
        let mut s2 = s1.clone();
        s2.roads.push(from(&g["edit"]["s2"]));
        let steps = [plan, s1, s2.clone()];
        let check_edit = |what: &str, e: &EditSettled<FollowParts>, want: &Value| {
            assert_eq!(e.marks, strings(&want["marks"]), "{what}.marks");
            assert_eq!(e.step as f64, want["step"].as_f64().unwrap(), "{what}.step");
            let refused: Vec<EditRefusal> = want["refused"]
                .as_array()
                .unwrap()
                .iter()
                .map(|r| EditRefusal {
                    op: r["op"].as_u64().unwrap() as usize,
                    why: from(&r["why"]),
                    at: from(&r["at"]),
                    width: r["width"].as_f64(),
                })
                .collect();
            assert_eq!(e.refused, refused, "{what}.refused");
        };
        let edit = settle_edit(&s2, preview, None, Some(&steps));
        check_edit("edit", &edit, &g["edit"]);
        check_draft("edit", &edit.draft, &g["edit"]["draft"]);
        let before = settle_edit(&s2, preview, Some(&[]), Some(&steps));
        check_edit("editBefore", &before, &g["editBefore"]);

        let words: Vec<String> = [
            OverWhat::Climb,
            OverWhat::Cut,
            OverWhat::Edge,
            OverWhat::EdgePad,
        ]
        .iter()
        .map(|&what| {
            over_words(
                &Over {
                    what,
                    by: 0.2134,
                    most: 0.08,
                },
                "Mill Lane",
                "lane",
            )
        })
        .collect();
        assert_eq!(words, strings(&g["words"]));

        let removed = remove_lots(&draft, &BTreeSet::from([0, 3, 9]));
        check_draft("removed", &removed, &g["removed"]);
    }
}
