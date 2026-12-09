//! The whole town's street (`render/shared/street.ts` `TownStreet`): laid out once, planned per 64 m chunk for a focus lot
//! (see the TS file's rules). Each part (a plot's share, a road side's kerb, a chunk's fences, the street's own) is planned
//! on its own and kept, planned again only when what it stands among changes.
//!
//! Differences from the TS, all forced by ownership: what the street is laid out from that its indexes borrow (the roads
//! as they are drawn, the town's paving) is a `StreetBase` the caller makes first; worlds are borrowed (`&'a`), compared by
//! value where the TS compares identity; a part planned with a borrowed closure (the viewed house's `walled`) keeps the
//! answer, not the closure. The TS's keys are strings of hashes; these hash the same inputs (`Debug` text where the TS
//! strings JSON), so they are equal exactly when the TS's are, not equal to them.

use super::building_dress::dress_building;
use super::decks::{DeckHeights, OverpassOptions, PainterAt, bridge, overpass};
use super::fences::{FenceOut, has_corner, wall_corners, write_fences};
use super::furniture::{
    bin, blob, field_layers, hydrant, lamps, mailbox, parked, pool, streetlight,
};
use super::painter::Painter;
use super::shown_fences::shown_fences;
use super::town_buildings::{TownBuilding, far_building, lot_look_building};
use super::{
    BUSH, Batches, ChunkPlan, FLOWERS, FOLIAGE, HEDGE, Inst, LotPlan, ObjectLook, Parts,
    PorchLamps, StreetPlan, StreetSource, batch, casts_shadow, layout_of,
};
use crate::cars::{
    CAR_PAINT, CARS, DriveEnd, car_age, garage_at, garage_for, hash, park_car, pick,
};
use crate::geometry::{Geo, Routed, encode_finish};
use crate::house::{
    FarPlot, GarageSpec, HousePart, HousePlanner, Lamp, SilhouettePlan, SilhouetteSpec, WallBox,
    as_drawn, canopy_back,
};
use crate::model_entry::StandIn;
use crate::model_entry::placement_variation;
use crate::roads::land_surface::Levels;
use crate::roads::markings::junction_stretches;
use crate::roads::motorway::{
    DeckLevels, MOTORWAY_SIGN, all_barriers, barrier, deck_levels, lifted_stretches,
    motorway_pairs, sign_spots, without,
};
use crate::roads::paving::{PathGround, is_paths, path_layers, paved_rects};
use crate::roads::road_meshes::{
    KERB, Kerb, Parts as MeshParts, ROAD_Y, RoadLevels, RoadMeshes, WALK_Y, level_stops,
    road_meshes, town_roads, walk_stops,
};
use crate::roads::street_ground::{
    LayerOptions, PARKING_SIGN, PathGroundOf, StreetGround, Terrain, paving_layers, paving_of,
};
use crate::roads::town_paving::Rect as PavingRect;
use crate::roads::town_paving::TownPaving;
use client_base::chunks::{
    FNV_OFFSET, HasRect, Rect as CRect, RectGrid, chunk_at, chunk_coords, chunk_id,
    distance_to_rect, hash_numbers, hash_string,
};
use client_base::js;
use client_base::protocol_build::{Axis, FenceEdge, FenceKind, ObjectPlacement, Opening, WallEdge};
use client_base::protocol_town::{
    Hours, LotLook, PathRect, PlotInfo, PlotKind, RoadKind, RoadPlan,
};
use client_base::protocol_world::{GarageInfo, PorchInfo, PorchPieceInfo, WorldStructure};
use client_base::road_kinds::{is_separated, kind_info};
use client_base::storeys::{ground_depth, object_centre, storey_of_row, storey_row};
use client_worldgen::garage::Rect;
use client_worldgen::junctions::{
    JunctionCuts, JunctionPlan, carriageway, has_sidewalks, junctions_of,
};
use client_worldgen::roads_basics::{SIDEWALK, centroid, lengths, point_at};
use client_worldgen::roads_index::{RoadIndex, bridge_spans, raised_spans, road_index, stretch_of};
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

const DRIVEWAY_MIN_WIDTH: f64 = 1.8;
const KERBSIDE_REACH: f64 = 0.3;
const CAR_SWING: f64 = 1.2;
pub const RANK_APART: f64 = 60.0;
const RANK_OBJECT: &str = "busStop";
const RANK_OUT: f64 = 4.0;
const RANK_BACK: f64 = 0.62;
pub const RANK_HALF: f64 = 1.49;
pub const RANK_GAP: f64 = 1.2;
const RANK_SPAN: f64 = 10.0;
/// Half wall thickness (as in house.rs).
const T: f64 = 0.07;
const MAILBOX: [&str; 5] = ["#22262A", "#2F4A3A", "#E8E6E0", "#8C2A26", "#2E4568"];
const BIN: [&str; 3] = ["#3C6B3A", "#55595E", "#2E5C8A"];
const AWNINGS: [(&str, &str); 5] = [
    ("#2F6B4F", "#F2F0EA"),
    ("#B8322B", "#F2F0EA"),
    ("#2E5C8A", "#F2F0EA"),
    ("#C98F2E", "#F7EBD3"),
    ("#6B3E5E", "#F2E6EE"),
];
pub const POLE_CLEAR: f64 = 1.5;
const BAY_CLEAR: f64 = 0.5;
const MEDIAN_TREE: &str = "model.tree.maple";
const MEDIAN_TREE_EVERY: f64 = 12.0;
const MEDIAN_TREE_CLEAR: f64 = 5.0;
const MEDIAN_MATERIAL: &str = "material.ground";
const UPRIGHT: f64 = 0.5;
const SIDEWALK_MATERIAL: &str = "material.sidewalk";

/// Props drawn from manifest models (the street and town packs).
pub mod prop {
    pub const BENCH: &str = "model.street.bench";
    pub const PLANTER: &str = "model.street.planter";
    pub const FLOWER_TUB: &str = "model.street.flowerTub";
    pub const SIGN: &str = "model.street.sign";
    pub const TAXI_SIGN: &str = "model.street.taxiSign";
    pub const SHELTER: &str = "model.busStop";
    pub const FOUNTAIN: &str = "model.fountainTown";
    pub const POT: &str = "model.street.pot";
    pub const PATH_LIGHT: &str = "model.street.pathLight";
    pub const LITTER_BIN: &str = "model.litterBin";
}

/// No plot: what the menus' town and a game with no lot in view plan with.
pub const NO_FOCUS: f64 = -1.0;

/// The menus' town or the game's street.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Game,
    Town,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Home,
    House,
    Park,
    Shop,
    Empty,
}

fn overlaps(a: &Rect, b: &Rect, m: f64) -> bool {
    a.x - m < b.x + b.w && a.x + a.w + m > b.x && a.z - m < b.z + b.d && a.z + a.d + m > b.z
}
fn rect_of(p: &PlotInfo) -> Rect {
    Rect {
        x: p.x,
        z: p.z,
        w: p.w,
        d: p.d,
    }
}
fn crect(r: &Rect) -> CRect {
    CRect {
        x: r.x,
        z: r.z,
        w: r.w,
        d: r.d,
    }
}
fn local_rect(turned: bool, r: Rect) -> Rect {
    if turned {
        Rect {
            x: r.z,
            z: -(r.x + r.w),
            w: r.d,
            d: r.w,
        }
    } else {
        r
    }
}
fn town_rect(turned: bool, r: Rect) -> Rect {
    if turned {
        Rect {
            x: -(r.z + r.d),
            z: r.x,
            w: r.d,
            d: r.w,
        }
    } else {
        r
    }
}
fn town_point(turned: bool, x: f64, z: f64) -> (f64, f64) {
    if turned { (-z, x) } else { (x, z) }
}
fn town_yaw(turned: bool, yaw: f64) -> f64 {
    if turned { yaw - PI / 2.0 } else { yaw }
}
fn town_box(turned: bool, b: [f64; 4]) -> [f64; 4] {
    let r = town_rect(
        turned,
        Rect {
            x: b[0],
            z: b[1],
            w: b[2] - b[0],
            d: b[3] - b[1],
        },
    );
    [r.x, r.z, r.x + r.w, r.z + r.d]
}
fn mix(h: i32, v: f64) -> i32 {
    js::imul(h ^ js::to_int32(v), 16777619)
}
/// A 32-bit hash of `x`'s `Debug` text (what the TS strings as JSON for its keys).
fn hd<T: std::fmt::Debug + ?Sized>(x: &T) -> i32 {
    hash_string(&format!("{x:?}"), FNV_OFFSET) as i32
}
fn key_of(id: f64) -> i64 {
    id as i64
}

/// A plot as its dressing is laid out (see the TS's `PlotLayout`).
#[derive(Clone, Debug)]
pub struct PlotLayout {
    pub plot: PlotInfo,
    pub info: PlotInfo,
    pub turned: bool,
    pub kind: Kind,
    pub base: Kind,
    pub front: f64,
    pub edge: f64,
    /// Wall bounding box as laid out (x0, z0, x1, z1).
    pub house: Option<[f64; 4]>,
    pub door: Option<f64>,
    pub path: Option<Rect>,
    pub drive: Option<Rect>,
}

/// A thing's kind and where and how it stands, hashed.
fn pose_hash(o: &ObjectPlacement) -> i32 {
    let i = js::to_int32;
    let mut h = js::imul(i(o.x), 73856093)
        ^ js::imul(i(o.z), 19349663)
        ^ js::imul(i(o.rot * 90.0 + o.turn.unwrap_or(0.0) + 1.0), 83492791);
    let off = o.offset.unwrap_or([0.0, 0.0]);
    h ^= js::imul(i(off[0] + 1000.0), 40503)
        ^ js::imul(i(off[1] + 1000.0), 2246822519u32 as i32)
        ^ js::imul(
            i(js::round(o.lift.unwrap_or(0.0) * 100.0)),
            3266489917u32 as i32,
        );
    for c in o.def.encode_utf16() {
        h = js::imul(h ^ c as i32, 16777619);
    }
    h
}

/// How a lot with a look looks from outside, its place's hours, and whether a place has flats over it.
#[derive(Clone, Debug, PartialEq)]
pub struct LotDress {
    pub look: LotLook,
    pub hours: Option<Hours>,
    pub flats: bool,
}

/// The lots' looks by plot id (see the TS's `lotDresses`).
pub fn lot_dresses(world: &WorldStructure) -> Vec<(f64, LotDress)> {
    let mut out: Vec<(f64, LotDress)> = Vec::new();
    let Some(looks) = world.meta.as_ref().and_then(|m| m.lot_looks.as_ref()) else {
        return out;
    };
    let mut hours: HashMap<i64, Hours> = HashMap::new();
    for p in world
        .meta
        .as_ref()
        .and_then(|m| m.places.as_ref())
        .into_iter()
        .flatten()
    {
        if let Some(h) = &p.hours {
            hours.insert(p.plot as i64, h.clone());
        }
    }
    let flats: HashSet<i64> = world.flats.iter().flatten().map(|f| f.of as i64).collect();
    // (`Object.entries` of integer keys: ascending, as the map's keys are.)
    for (k, look) in looks {
        let i = *k as usize;
        let Some(plot) = world.plots.get(i) else {
            continue;
        };
        if !(plot.public || plot.kind == Some(PlotKind::Flats)) {
            continue;
        }
        out.push((
            plot.id,
            LotDress {
                look: look.clone(),
                hours: hours.get(&(i as i64)).cloned(),
                flats: flats.contains(&(plot.id as i64)),
            },
        ));
    }
    out
}

/// What the street is laid out from that its indexes borrow, made first by the caller: the roads as the street draws
/// them (each list with where its roads are in `all`, the TS's identity), and the town's paving.
pub struct StreetBase<'w> {
    pub all: Cow<'w, [RoadPlan]>,
    /// The streets and lanes (not country roads or trails).
    pub roads: Vec<RoadPlan>,
    pub roads_at: Vec<Option<usize>>,
    pub country: Vec<RoadPlan>,
    pub trail: Vec<RoadPlan>,
    pub trail_at: Vec<Option<usize>>,
    /// `roads`, then the country roads: the roads with a surface drawn.
    pub surfaced: Vec<RoadPlan>,
    pub surfaced_at: Vec<Option<usize>>,
    /// The roads that stop a sidewalk (`walk_stops`).
    pub walk: Vec<RoadPlan>,
    pub walk_at: Vec<Option<usize>>,
    pub paving: TownPaving,
}

impl<'w> StreetBase<'w> {
    pub fn new(world: &'w WorldStructure) -> StreetBase<'w> {
        let all = town_roads(world);
        let pick = |f: &dyn Fn(&RoadPlan) -> bool| -> (Vec<RoadPlan>, Vec<Option<usize>>) {
            let at: Vec<usize> = all
                .iter()
                .enumerate()
                .filter(|(_, r)| f(r))
                .map(|(i, _)| i)
                .collect();
            (
                at.iter().map(|&i| all[i].clone()).collect(),
                at.into_iter().map(Some).collect(),
            )
        };
        let (roads, roads_at) =
            pick(&|r| r.kind != Some(RoadKind::Country) && r.kind != Some(RoadKind::Trail));
        let (country, country_at) = pick(&|r| r.kind == Some(RoadKind::Country));
        let (trail, trail_at) = pick(&|r| r.kind == Some(RoadKind::Trail));
        let surfaced = [roads.clone(), country.clone()].concat();
        let surfaced_at = [roads_at.clone(), country_at].concat();
        let walk = walk_stops(&all);
        let walk_at = walk_identity(&all, &walk);
        StreetBase {
            paving: paving_of(world),
            all,
            roads,
            roads_at,
            country,
            trail,
            trail_at,
            surfaced,
            surfaced_at,
            walk,
            walk_at,
        }
    }
}

/// Where each of `walk_stops(all)`'s roads is in `all`, as the TS's objects are the same or new: the streets and lanes as
/// they are; a country road the same only where neither of its joining ends found a road to begin at (`trimJoins`).
fn walk_identity(all: &[RoadPlan], walk: &[RoadPlan]) -> Vec<Option<usize>> {
    let cars: Vec<usize> = (0..all.len())
        .filter(|&i| all[i].kind != Some(RoadKind::Trail))
        .collect();
    let car_roads: Vec<RoadPlan> = cars.iter().map(|&i| all[i].clone()).collect();
    let index = RoadIndex::new(&car_roads);
    let mut out: Vec<Option<usize>> = cars
        .iter()
        .filter(|&&i| has_sidewalks(Some(&all[i])))
        .map(|&i| Some(i))
        .collect();
    for (k, &i) in cars.iter().enumerate() {
        let r = &all[i];
        if r.kind != Some(RoadKind::Country) {
            continue;
        }
        let mut same = true;
        for e in [0, 1] {
            if r.ends[e] != client_base::protocol_town::RoadEnd::Join {
                continue;
            }
            let pts = &r.points;
            let [ex, ez] = if e == 0 { pts[0] } else { pts[pts.len() - 1] };
            let mut parent: Option<usize> = None;
            let mut near = f64::INFINITY;
            for j in 0..car_roads.len() {
                let d = if j == k {
                    f64::INFINITY
                } else {
                    index.distance(j, ex, ez, Some(4.0))
                };
                if d < near {
                    (parent, near) = (Some(j), d);
                }
            }
            let Some(parent) = parent else { continue };
            let kerb = car_roads[parent].width / 2.0 - SIDEWALK;
            let keep = |p: &[f64; 2]| index.distance(parent, p[0], p[1], Some(kerb + 1.0)) >= kerb;
            let kept = if e == 0 {
                let at = pts.iter().position(keep).unwrap_or(0);
                pts.len() - at
            } else {
                let at = pts.iter().rev().position(keep).unwrap_or(0);
                pts.len() - at
            };
            if kept >= 2 {
                same = false;
            }
        }
        out.push(if same { Some(i) } else { None });
    }
    debug_assert_eq!(out.len(), walk.len());
    out
}

/// Levels asked by roads of another list than theirs (`roads`, where each is in the levels' own list: `at`): as the TS's
/// `Map<RoadPlan, ...>` finds the same objects in both, and asks the rest as roads not among its own.
struct Rebased<'r> {
    inner: &'r dyn RoadLevels,
    inner_roads: &'r [RoadPlan],
    roads: &'r [RoadPlan],
    at: &'r [Option<usize>],
}

fn lv<'x>(r: &'x Option<Rebased<'x>>) -> Option<&'x dyn RoadLevels> {
    r.as_ref().map(|x| x as &dyn RoadLevels)
}

fn rebase<'r>(
    inner: Option<(&'r dyn RoadLevels, &'r [RoadPlan])>,
    roads: &'r [RoadPlan],
    at: &'r [Option<usize>],
) -> Option<Rebased<'r>> {
    inner.map(|(inner, inner_roads)| Rebased {
        inner,
        inner_roads,
        roads,
        at,
    })
}

impl RoadLevels for Rebased<'_> {
    fn road(&self, road: &RoadPlan, s: f64) -> f64 {
        match self
            .roads
            .iter()
            .position(|r| std::ptr::eq(r, road))
            .and_then(|i| self.at[i])
        {
            Some(j) => self.inner.road(&self.inner_roads[j], s),
            None => self.inner.road(road, s),
        }
    }
    fn junction(&self, x: f64, z: f64) -> f64 {
        self.inner.junction(x, z)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BlockerKind {
    Thing,
    LegacyGarage,
    Garage,
}

#[derive(Clone, Copy, Debug)]
struct Blocker {
    r: Rect,
    plot: f64,
    kind: BlockerKind,
    hash: i32,
}
impl HasRect for Blocker {
    fn rect(&self) -> CRect {
        crect(&self.r)
    }
}
#[derive(Clone, Copy)]
struct PlotCell {
    r: Rect,
    l: usize,
}
impl HasRect for PlotCell {
    fn rect(&self) -> CRect {
        crect(&self.r)
    }
}
#[derive(Clone, Copy)]
struct OpeningCell {
    r: Rect,
    i: usize,
}
impl HasRect for OpeningCell {
    fn rect(&self) -> CRect {
        crect(&self.r)
    }
}

/// A lot with a look closed, dressed (`lot_dressed`).
#[derive(Clone)]
struct Dressed {
    t: TownBuilding,
    parts: Vec<HousePart>,
    panes: Vec<Geo>,
}

/// A plot's share of the street.
#[derive(Clone)]
struct PlotOut {
    parts: Parts,
    silhouettes: Option<SilhouettePlan<'static>>,
    spec: Option<SilhouetteSpec<'static>>,
    lot: Option<LotPlan>,
    dressed: Option<Dressed>,
}

/// A road side's kerbside furniture, by chunk.
#[derive(Clone)]
struct KerbOut {
    chunks: Vec<(i64, Parts, u32)>,
    touched: HashSet<i64>,
    cells: Vec<Rect>,
    rank: Option<RankKerb>,
}

/// The taxi rank of a road side and what stands round it along the kerb: for checks.
#[derive(Clone, Debug, PartialEq)]
pub struct RankKerb {
    pub shelter: f64,
    pub sign: Option<f64>,
    pub others: Vec<f64>,
}

#[derive(Clone)]
struct PlotKey {
    l: usize,
    variant: f64,
    id: (i64, i64),
    hash: i32,
    key: String,
}

#[derive(Clone)]
struct FenceKey {
    id: f64,
    list: Vec<FenceEdge>,
    round: Vec<FenceEdge>,
    hash: i32,
}

/// The street's own in a chunk.
#[derive(Clone, Default)]
struct StaticPart {
    parts: Parts,
    road: Geo,
    trail: Geo,
    marks: Geo,
    median: Geo,
}

struct Fronting {
    l: usize,
    road: usize,
    side: i8,
}

struct Gathered {
    key: String,
    plots: Vec<PlotKey>,
    kerbs: Vec<(RowKey, f64)>,
    fence: Option<FenceKey>,
    layers: Vec<(String, Vec<PathRect>, &'static str, f64)>,
}

/// Rows of the street (road sides) in the TS's insertion order.
type RowKey = (usize, i8);

/// The whole town's street (see the file's comment).
pub struct TownStreet<'a> {
    pub plots: Vec<PlotLayout>,
    pub mode: Mode,
    planner: &'a HousePlanner,
    world: &'a WorldStructure,
    options: &'a StreetSource<'a>,
    base: &'a StreetBase<'a>,
    index: RoadIndex<'a>,
    walk_stops: RoadIndex<'a>,
    junctions: Vec<JunctionPlan>,
    cuts: JunctionCuts,
    levels: Option<Levels<'a>>,
    deck: Option<DeckLevels<'a>>,
    ground_tiles: StreetGround<'a>,
    terrain: RefCell<Option<(u32, Terrain)>>,
    plot_index: HashMap<i64, usize>,
    paths: Vec<PathRect>,
    fields: Vec<PathRect>,
    w: f64,
    d: f64,
    by_id: HashMap<i64, usize>,
    plot_grid: RefCell<RectGrid<PlotCell>>,
    sides: Vec<(Option<usize>, Option<usize>)>,
    fronting: Vec<Option<Fronting>>,
    meeting: Vec<(PathRect, usize, i8)>,
    opening_grid: RefCell<RectGrid<OpeningCell>>,
    openings_of: Option<Vec<Opening>>,
    objects_of: Option<Vec<ObjectPlacement>>,
    rooms_of: Option<Vec<u16>>,
    poses: Option<Vec<i32>>,
    garages_key: String,
    garages_of: Option<Option<Vec<GarageInfo>>>,
    blocked: RefCell<RectGrid<Blocker>>,
    objects_by_plot: HashMap<i64, Vec<ObjectPlacement>>,
    garages: HashMap<i64, Option<GarageSpec>>,
    plot_units: HashMap<(i64, i64), (i32, PlotOut, f64, f64)>,
    kerb_units: HashMap<(RowKey, i64), (i32, KerbOut, String)>,
    fences_of: Option<Vec<FenceEdge>>,
    fences_by_chunk: Vec<(i64, Vec<FenceEdge>)>,
    post_owner: HashMap<(i64, i64), i64>,
    wall_corner_set: HashSet<(i64, i64)>,
    walls_of: Option<Vec<WallEdge>>,
    wall_edges: RefCell<Option<HashSet<(u8, i64, i64)>>>,
    fence_units: HashMap<i64, (i32, Parts)>,
    dresses: Vec<(f64, LotDress)>,
    dresses_of: Option<String>,
    dresses_key: String,
    porches_key: String,
    statics: Option<Vec<(i64, StaticPart)>>,
    static_key: Option<String>,
    cars: Option<Vec<(i64, Parts)>>,
    kerbs_key: Option<String>,
    rows: Vec<(RowKey, Vec<usize>)>,
    ranks: Vec<(RowKey, [f64; 2])>,
    bays: RefCell<Option<HashMap<RowKey, Vec<[f64; 3]>>>>,
    mouths: RefCell<Option<HashMap<RowKey, String>>>,
    legacy: RefCell<HashMap<(i64, i64), Option<GarageSpec>>>,
    pub footprints: Vec<(String, [f64; 2])>,
    pub stand_ins: Vec<(String, StandIn)>,
    /// What the street before handed on (`inherit`).
    pub handed_on: (bool, usize),
    static_sigs: HashMap<i64, Option<u32>>,
    far_memo: HashMap<i64, (u64, u32, f64, Option<(String, Geo)>)>,
    far: HashMap<i64, (String, Geo)>,
    keys: HashMap<(i64, i64), (u64, u32, String)>,
    gathered: Option<((i64, i64), u64, Gathered)>,
    version: u64,
    by_chunk: Option<Vec<(i64, Vec<usize>)>>,
    ground_rects: Option<Vec<(String, Vec<PathRect>, &'static str, f64)>>,
}

impl<'a> TownStreet<'a> {
    /// `previous`: the street of the town shown before, if of the same mode: what of it this town plans just as it did is
    /// taken over (`inherit`).
    pub fn new(
        planner: &'a HousePlanner,
        world: &'a WorldStructure,
        base: &'a StreetBase<'a>,
        options: &'a StreetSource<'a>,
        mode: Mode,
        previous: Option<TownStreet<'_>>,
    ) -> TownStreet<'a> {
        Self::new_on(planner, world, base, options, mode, previous, None)
    }

    /// `new`, standing on `surface` where it is one solved for this town's roads (the landscape's, laid out for the same
    /// town: one surface solved, not two), else on its own.
    pub fn new_on(
        planner: &'a HousePlanner,
        world: &'a WorldStructure,
        base: &'a StreetBase<'a>,
        options: &'a StreetSource<'a>,
        mode: Mode,
        previous: Option<TownStreet<'_>>,
        surface: Option<client_worldgen::built_surface::BuiltSurface<'a>>,
    ) -> TownStreet<'a> {
        let meta = world.meta.as_ref();
        let streets: Vec<Rect> = meta
            .and_then(|m| m.streets.as_ref())
            .into_iter()
            .flatten()
            .filter(|s| s.w >= s.d)
            .map(|s| Rect {
                x: s.x,
                z: s.z,
                w: s.w,
                d: s.d,
            })
            .collect();
        let index = road_index(&base.roads);
        let walk_stops = road_index(&base.walk);
        let junctions = junctions_of(world, &base.all);
        let cuts = JunctionCuts::of(&junctions);
        // (A town from before roads has its streets as roads of its own: no surface of the land for them.)
        let levels = meta.and_then(|m| m.roads.as_deref()).and_then(|roads| {
            match surface.filter(|s| s.roads == &*base.all) {
                Some(s) => Some(Levels::new(s, roads)),
                None => crate::roads::land_surface::levels_of(world, roads),
            }
        });
        let deck = deck_levels(&base.all);
        let paths: Vec<PathRect> = meta.and_then(|m| m.paths.clone()).unwrap_or_default();
        let fields: Vec<PathRect> = meta
            .and_then(|m| m.world.as_ref())
            .and_then(|w| w.fields.as_ref())
            .into_iter()
            .flatten()
            .map(|f| PathRect {
                x: f.x,
                z: f.z,
                w: f.w,
                d: f.d,
                look: None,
            })
            .collect();
        let plots = layout(world, &streets, &paths, None);
        let mut plot_index = HashMap::new();
        for (i, p) in world.plots.iter().enumerate() {
            plot_index.insert(key_of(p.id), i);
        }
        let mut by_id = HashMap::new();
        let mut grid = RectGrid::new(16.0);
        for (i, l) in plots.iter().enumerate() {
            by_id.insert(key_of(l.info.id), i);
            grid.add(PlotCell {
                r: rect_of(&l.info),
                l: i,
            });
        }
        // Rows of plots along one street edge: who is left and right of whom.
        let mut rows_of: Vec<((bool, i64), Vec<usize>)> = Vec::new();
        for (i, l) in plots.iter().enumerate() {
            let k = (l.turned, (l.edge * 1e6).round() as i64);
            match rows_of.iter_mut().find(|(rk, _)| *rk == k) {
                Some((_, row)) => row.push(i),
                None => rows_of.push((k, vec![i])),
            }
        }
        let mut sides = vec![(None, None); plots.len()];
        for (_, row) in &mut rows_of {
            row.sort_by(|a, b| {
                plots[*a]
                    .plot
                    .x
                    .partial_cmp(&plots[*b].plot.x)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            for (k, &i) in row.iter().enumerate() {
                let p = &plots[i].plot;
                let left = (k > 0
                    && (plots[row[k - 1]].plot.x + plots[row[k - 1]].plot.w - p.x).abs() < 0.01)
                    .then(|| row[k - 1]);
                let right = (k + 1 < row.len()
                    && (p.x + p.w - plots[row[k + 1]].plot.x).abs() < 0.01)
                    .then(|| row[k + 1]);
                sides[i] = (left, right);
            }
        }
        let fronting: Vec<Option<Fronting>> = plots
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let (cx, cz) = town_point(l.turned, l.plot.x + l.plot.w / 2.0, l.edge);
                index.nearest(cx, cz, None).map(|n| Fronting {
                    l: i,
                    road: n.road,
                    side: n.side,
                })
            })
            .collect();
        let meeting: Vec<(PathRect, usize, i8)> = paths
            .iter()
            .filter_map(|p| {
                let near = index.nearest(p.x + p.w / 2.0, p.z + p.d / 2.0, None)?;
                (near.dist <= base.roads[near.road].width / 2.0 + f64::max(p.w, p.d) / 2.0 + 0.6)
                    .then(|| (p.clone(), near.road, near.side))
            })
            .collect();
        let mut rows: Vec<(RowKey, Vec<usize>)> = Vec::new();
        for r in 0..base.roads.len() {
            for side in [1i8, -1] {
                rows.push(((r, side), Vec::new()));
            }
        }
        for (i, f) in fronting.iter().enumerate() {
            if let Some(f) = f {
                if let Some((_, list)) = rows.iter_mut().find(|(k, _)| *k == (f.road, f.side)) {
                    list.push(i);
                }
            }
        }
        let mut street = TownStreet {
            plots,
            mode,
            planner,
            world,
            options,
            base,
            index,
            walk_stops,
            junctions,
            cuts,
            levels,
            deck,
            ground_tiles: StreetGround::new(&base.paving),
            terrain: RefCell::new(None),
            plot_index,
            paths,
            fields,
            w: world.width,
            d: ground_depth(&layout_of(world)),
            by_id,
            plot_grid: RefCell::new(grid),
            sides,
            fronting,
            meeting,
            opening_grid: RefCell::new(RectGrid::new(8.0)),
            openings_of: None,
            objects_of: None,
            rooms_of: None,
            poses: None,
            garages_key: String::new(),
            garages_of: None,
            blocked: RefCell::new(RectGrid::new(4.0)),
            objects_by_plot: HashMap::new(),
            garages: HashMap::new(),
            plot_units: HashMap::new(),
            kerb_units: HashMap::new(),
            fences_of: None,
            fences_by_chunk: Vec::new(),
            post_owner: HashMap::new(),
            wall_corner_set: HashSet::new(),
            walls_of: None,
            wall_edges: RefCell::new(None),
            fence_units: HashMap::new(),
            dresses: Vec::new(),
            dresses_of: None,
            dresses_key: String::new(),
            porches_key: String::new(),
            statics: None,
            static_key: None,
            cars: None,
            kerbs_key: None,
            rows,
            ranks: Vec::new(),
            bays: RefCell::new(None),
            mouths: RefCell::new(None),
            legacy: RefCell::new(HashMap::new()),
            footprints: Vec::new(),
            stand_ins: Vec::new(),
            handed_on: (false, 0),
            static_sigs: HashMap::new(),
            far_memo: HashMap::new(),
            far: HashMap::new(),
            keys: HashMap::new(),
            gathered: None,
            version: 0,
            by_chunk: None,
            ground_rects: None,
        };
        street.set_world(world);
        street.ranks = street.choose_ranks();
        if let Some(previous) = previous {
            if previous.mode == mode {
                street.inherit(previous);
            }
        }
        street
    }

    /// The surface the street stands on (None: a town on flat land).
    pub fn surface(&self) -> Option<&client_worldgen::built_surface::BuiltSurface<'a>> {
        self.levels.as_ref().map(|l| &l.surface)
    }

    /// The surface the street stands on, to change in place (the land shaped by the brushes, then `land_moved`).
    pub fn surface_mut(&mut self) -> Option<&mut client_worldgen::built_surface::BuiltSurface<'a>> {
        self.levels.as_mut().map(|l| &mut l.surface)
    }

    /// Takes over from `previous` what this one would plan just as it did (see the TS's `inherit`).
    fn inherit(&mut self, mut previous: TownStreet<'_>) {
        if previous.statics.is_some() && previous.static_key_of() == self.static_key_of() {
            self.statics = previous.statics.take();
            for (id, sig) in previous.static_sigs.drain() {
                self.static_sigs.insert(id, sig);
            }
            self.handed_on.0 = true;
        }
        if previous.kerbs_key_of() != self.kerbs_key_of() {
            return;
        }
        let units: Vec<_> = previous.kerb_units.drain().collect();
        for ((row, variant), unit) in units {
            if !self.rows.iter().any(|(k, _)| *k == row)
                || unit.2 != self.row_carry(row, variant as f64)
            {
                continue;
            }
            let moved = unit.1.chunks.iter().any(|(c, ..)| {
                previous.surface().map_or(0, |s| s.chunk_sig(*c as f64))
                    != self.surface().map_or(0, |s| s.chunk_sig(*c as f64))
            });
            if moved {
                continue;
            }
            self.kerb_units.insert((row, variant), unit);
            self.handed_on.1 += 1;
        }
    }

    fn road(&self, r: usize) -> &'a RoadPlan {
        &self.base.roads[r]
    }

    /// The spans along `kerb` (road `r`'s side `side`) kept clear of what stands at the kerb.
    fn kerb_mouths(&self, r: usize, side: i8, kerb: &Kerb) -> Vec<(f64, f64)> {
        let world = self.world;
        let mut mouths = Vec::new();
        for (p, road, s) in &self.meeting {
            if *road != r || *s != side {
                continue;
            }
            let corners = [
                [p.x, p.z],
                [p.x + p.w, p.z],
                [p.x, p.z + p.d],
                [p.x + p.w, p.z + p.d],
            ]
            .map(|[x, z]| kerb.along(x, z));
            let swing = if world.cars.is_some() && f64::min(p.w, p.d) >= DRIVEWAY_MIN_WIDTH {
                CAR_SWING
            } else {
                0.0
            };
            mouths.push((
                corners.iter().copied().fold(f64::INFINITY, f64::min) - swing,
                corners.iter().copied().fold(f64::NEG_INFINITY, f64::max) + swing,
            ));
        }
        for [x, z, _] in world.light_poles.iter().flatten() {
            let Some(near) = self.index.nearest(*x, *z, Some(8.0)) else {
                continue;
            };
            if near.road != r || near.side != side {
                continue;
            }
            let s = kerb.along(*x, *z);
            mouths.push((s - POLE_CLEAR, s + POLE_CLEAR));
        }
        for [x, z, half] in self.bays_on(r, side) {
            let s = kerb.along(x, z);
            mouths.push((s - half - BAY_CLEAR, s + half + BAY_CLEAR));
        }
        mouths
    }

    /// The taxi bays on road `r`'s side `side`.
    fn bays_on(&self, r: usize, side: i8) -> Vec<[f64; 3]> {
        if self.bays.borrow().is_none() {
            let mut by: HashMap<RowKey, Vec<[f64; 3]>> = HashMap::new();
            for b in self.world.taxi_bays.iter().flatten() {
                let Some(near) = self.index.nearest(b[0], b[1], Some(8.0)) else {
                    continue;
                };
                by.entry((near.road, near.side)).or_default().push(*b);
            }
            *self.bays.borrow_mut() = Some(by);
        }
        self.bays
            .borrow()
            .as_ref()
            .unwrap()
            .get(&(r, side))
            .cloned()
            .unwrap_or_default()
    }

    /// What every kerb and the street's own are planned from beyond their own row.
    fn kerbs_key_of(&mut self) -> String {
        if self.kerbs_key.is_none() {
            let w = self.world;
            let text = format!(
                "{:?}",
                (
                    &self.base.walk,
                    &self.base.country,
                    &self.base.trail,
                    &self.junctions,
                    &w.light_poles,
                    &w.taxi_bays,
                    &w.pull_over_streets,
                    w.cars.is_some(),
                    self.w,
                    self.d,
                    self.options.ground,
                    (self.options.has)(prop::FOUNTAIN)
                )
            );
            self.kerbs_key = Some(format!("{:x}", hash_string(&text, FNV_OFFSET)));
        }
        self.kerbs_key.clone().unwrap()
    }

    /// What the static parts are planned from (`plan_statics`): the kerbs' key but for what only the kerbs read (the
    /// light poles, taxi bays and pull-overs, which another town's lots move: U-07J), and the levels.
    fn static_key_of(&mut self) -> String {
        if self.static_key.is_none() {
            let text = format!(
                "{:?}",
                (
                    &self.base.roads,
                    &self.base.walk,
                    &self.base.country,
                    &self.base.trail,
                    &self.junctions,
                    self.w,
                    self.d,
                    self.options.ground,
                    (self.options.has)(prop::FOUNTAIN)
                )
            );
            let k = format!("{:x}|{}", hash_string(&text, FNV_OFFSET), self.levels_key());
            self.static_key = Some(k);
        }
        self.static_key.clone().unwrap()
    }

    /// The heights the street's own stands at.
    fn levels_key(&self) -> String {
        let Some(levels) = &self.levels else {
            return "-".into();
        };
        let mut beds: Vec<f64> = Vec::new();
        for road in &self.base.surfaced {
            for [s0, s1] in bridge_spans(road) {
                let ls = lengths(&road.points);
                let mut u = s0;
                while u <= s1 {
                    let p = point_at(&road.points, u, &ls).p;
                    beds.push(js::round(levels.surface.land_at(p[0], p[1]) * 1000.0));
                    u += 2.0;
                }
            }
            for [s0, s1] in raised_spans(road) {
                let ls = lengths(&road.points);
                let mut u = s0;
                while u <= s1 {
                    let p = point_at(&road.points, u, &ls).p;
                    beds.push(js::round(levels.ground_under(p[0], p[1]) * 1000.0));
                    u += 2.0;
                }
            }
        }
        let jh: Vec<_> = levels
            .surface
            .junction_heights()
            .iter()
            .map(|j| (j.x, j.z, j.y))
            .collect();
        format!(
            "{}|{}|{}",
            levels.surface.roads_sig(),
            hd(&jh),
            hash_numbers(&beds, FNV_OFFSET)
        )
    }

    /// What road side `row`'s kerbside furniture is planned from of its own (with lot `focus` in view).
    fn row_carry(&self, row: RowKey, focus: f64) -> String {
        let list: Vec<_> = self
            .rows
            .iter()
            .find(|(k, _)| *k == row)
            .map(|(_, l)| l.clone())
            .unwrap_or_default()
            .into_iter()
            .map(|i| {
                let l = &self.plots[self.fronting[i].as_ref().unwrap().l];
                (
                    l.plot.x,
                    l.plot.z,
                    l.plot.w,
                    l.plot.d,
                    l.turned,
                    l.edge,
                    l.door,
                    l.drive,
                    self.kind_of(l, focus),
                )
            })
            .collect();
        if self.mouths.borrow().is_none() {
            let mut m: HashMap<RowKey, String> = HashMap::new();
            for (p, road, side) in &self.meeting {
                m.entry((*road, *side))
                    .or_default()
                    .push_str(&format!("{},{},{},{};", p.x, p.z, p.w, p.d));
            }
            *self.mouths.borrow_mut() = Some(m);
        }
        let mouths = self
            .mouths
            .borrow()
            .as_ref()
            .unwrap()
            .get(&row)
            .cloned()
            .unwrap_or_default();
        let rank = self
            .ranks
            .iter()
            .find(|(k, _)| *k == row)
            .map(|(_, a)| format!("{},{}", a[0], a[1]))
            .unwrap_or_else(|| "-".into());
        format!(
            "{}|{}|{}",
            hd(&list),
            hash_string(&mouths, FNV_OFFSET),
            rank
        )
    }

    /// The taxi ranks at the rows' ends, where they stand: for checks.
    pub fn rank_spots(&self) -> Vec<[f64; 2]> {
        self.ranks.iter().map(|(_, a)| *a).collect()
    }

    /// The taxi rank of road `r`'s `side` and what stands round it along the kerb: for checks.
    pub fn rank_kerb(&mut self, r: usize, side: i8) -> Option<RankKerb> {
        self.kerb_of((r, side), NO_FOCUS).rank.clone()
    }

    /// Which road sides get a taxi rank at their row's end (see the TS's `chooseRanks`).
    fn choose_ranks(&self) -> Vec<(RowKey, [f64; 2])> {
        let mut spots: Vec<(RowKey, String, usize, [f64; 2], f64)> = Vec::new();
        for (key, ids) in &self.rows {
            let at = if ids.is_empty() {
                None
            } else {
                self.rank_spot(key.0, key.1, ids)
            };
            if let Some(at) = at {
                spots.push((
                    *key,
                    format!("{}|{}", key.0, key.1),
                    key.0,
                    at,
                    hash(at[0], at[1], 81.0),
                ));
            }
        }
        spots.sort_by(|a, b| {
            a.4.partial_cmp(&b.4)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    if a.1 < b.1 {
                        std::cmp::Ordering::Less
                    } else {
                        std::cmp::Ordering::Greater
                    }
                })
        });
        let mut taken: Vec<[f64; 2]> = self
            .world
            .objects
            .iter()
            .filter(|o| o.def == RANK_OBJECT)
            .map(|o| {
                let (x, z) = object_centre(o.x, o.z, o.w, o.d, o.offset);
                [x, z]
            })
            .collect();
        let mut roads = HashSet::new();
        let mut out = Vec::new();
        for (key, _, road, at, _) in spots {
            if roads.contains(&road)
                || taken
                    .iter()
                    .any(|[x, z]| client_base::pmath::hypot(x - at[0], z - at[1]) < RANK_APART)
            {
                continue;
            }
            roads.insert(road);
            taken.push(at);
            out.push((key, at));
        }
        out
    }

    /// Where the taxi rank at the end of road `r`'s row on `side` would stand, if there's room.
    fn rank_spot(&self, r: usize, side: i8, row_ids: &[usize]) -> Option<[f64; 2]> {
        let kerb = Kerb::new(self.road(r), r, side, &self.walk_stops, &self.cuts);
        let spans: Vec<(f64, f64)> = row_ids
            .iter()
            .map(|&i| {
                let l = &self.plots[self.fronting[i].as_ref().unwrap().l];
                let at = |u: f64| town_point(l.turned, u, l.edge);
                let (a, b) = (
                    kerb.along(at(l.plot.x).0, at(l.plot.x).1),
                    kerb.along(at(l.plot.x + l.plot.w).0, at(l.plot.x + l.plot.w).1),
                );
                (f64::min(a, b), f64::max(a, b))
            })
            .collect();
        let first = side > 0;
        let corner = if first {
            spans.iter().map(|s| s.0).fold(f64::INFINITY, f64::min)
        } else {
            spans.iter().map(|s| s.1).fold(f64::NEG_INFINITY, f64::max)
        };
        let cs = corner + if first { -1.0 } else { 1.0 } * RANK_OUT;
        if !(cs > 1.0 && cs < kerb.length - 1.0 && kerb.open(cs)) {
            return None;
        }
        if self
            .kerb_mouths(r, side, &kerb)
            .iter()
            .any(|(a, b)| cs > a - 1.6 && cs < b + 1.6)
        {
            return None;
        }
        let [cx, cz] = kerb.at(cs, -RANK_BACK);
        let shelter = Rect {
            x: cx - 1.6,
            z: cz - 1.6,
            w: 3.2,
            d: 3.2,
        };
        if self.index.on_road(cx, cz, 1.0, Some(r))
            || !self.free(&shelter, 0.2, NO_FOCUS, None, None)
        {
            return None;
        }
        for c in self.plot_grid.borrow_mut().near(&crect(&shelter), 0.0) {
            if overlaps(&shelter, &rect_of(&self.plots[c.l].info), 0.0) {
                return None;
            }
        }
        Some([cx, cz])
    }

    /// What the street is laid out from beyond what each part of it keeps track of itself: a town with another layout key
    /// needs a new `TownStreet`.
    pub fn layout_key(world: &WorldStructure, mode: Mode) -> String {
        let m = world.meta.as_ref();
        let meta = m
            .map(|m| {
                hd(&(
                    m.seed.unwrap_or(0.0),
                    &m.streets,
                    &m.roads,
                    &m.paths,
                    &m.facing,
                    m.world.as_ref().map(|w| &w.fields),
                    &m.home,
                    &m.garden_fences,
                ))
                .to_string()
            })
            .unwrap_or_else(|| "-".into());
        let cars = if mode == Mode::Town {
            world
                .cars
                .as_ref()
                .map_or("-".into(), |c| hd(c).to_string())
        } else {
            world.cars.is_some().to_string()
        };
        let opt = |v: Option<i32>| v.map_or("-".to_string(), |h| h.to_string());
        let plots: Vec<_> = world
            .plots
            .iter()
            .map(|p| (p.id, p.x, p.z, p.w, p.d, p.public, p.entry))
            .collect();
        [
            format!("{mode:?}"),
            world.width.to_string(),
            world.depth.to_string(),
            format!("{:?}", world.storey_depth),
            format!("{:?}", world.storeys),
            format!("{:?}", world.basement),
            meta,
            if world.garages.is_some() {
                "garages".into()
            } else {
                "-".into()
            },
            cars,
            opt(world.pull_over_streets.as_ref().map(hd)),
            opt(world.light_poles.as_ref().map(hd)),
            opt(world.taxi_bays.as_ref().map(hd)),
            opt(world.junctions.as_ref().map(hd)),
            hd(&plots).to_string(),
        ]
        .join("|")
    }

    /// The land under the town moved: the street stands on its surface as it is now (`surface_mut` changed it in place, or
    /// `surface` replaces it). Each chunk's key is worked out again. False on a town on flat land.
    pub fn land_moved(
        &mut self,
        surface: Option<client_worldgen::built_surface::BuiltSurface<'a>>,
    ) -> bool {
        let Some(levels) = &mut self.levels else {
            return false;
        };
        if let Some(s) = surface {
            // (Not one solved for other roads: the TS asks for the same objects, here the same roads.)
            if s.roads != &*self.base.all {
                return false;
            }
            let roads = self
                .world
                .meta
                .as_ref()
                .and_then(|m| m.roads.as_deref())
                .unwrap_or(&[]);
            *levels = Levels::new(s, roads);
        }
        *self.terrain.borrow_mut() = None;
        self.statics = None;
        self.static_sigs.clear();
        self.version += 1;
        true
    }

    /// The height (m) the street stands at at (`x`, `z`), on its surface (None: a town on flat land).
    pub fn level_at(&self, x: f64, z: f64) -> Option<f64> {
        self.levels.as_ref().map(|l| l.at(x, z))
    }

    /// How many bridge decks the street draws.
    pub fn bridge_count(&self) -> usize {
        self.base
            .surfaced
            .iter()
            .map(|r| bridge_spans(r).len())
            .sum()
    }

    /// Takes the world's things, houses and rooms as they are now (the layout stays: see `layout_key`).
    pub fn set_world(&mut self, world: &'a WorldStructure) {
        self.world = world;
        let meta = world.meta.as_ref();
        let dresses_of = format!(
            "{:?}",
            (
                meta.map(|m| &m.lot_looks),
                meta.map(|m| &m.places),
                &world.plots,
                &world.flats
            )
        );
        if self.dresses_of.as_deref() != Some(&dresses_of) {
            self.dresses_of = Some(dresses_of);
            self.dresses = lot_dresses(world);
            let key = format!("{:?}", self.dresses);
            if key != self.dresses_key {
                self.dresses_key = key;
                self.version += 1;
            }
        }
        let fences = shown_fences(world, self.options.fence_styles);
        if self.fences_of.as_ref() != Some(&fences) {
            let mut by: Vec<(i64, Vec<FenceEdge>)> = Vec::new();
            let mut owner = HashMap::new();
            for f in &fences {
                if f.z > self.d {
                    continue;
                }
                let id = key_of(if f.axis == Axis::H {
                    chunk_at(f.x + 0.5, f.z)
                } else {
                    chunk_at(f.x, f.z + 0.5)
                });
                match by.iter_mut().find(|(k, _)| *k == id) {
                    Some((_, l)) => l.push(f.clone()),
                    None => by.push((id, vec![f.clone()])),
                }
                let ends = if f.axis == Axis::H {
                    [(f.x, f.z), (f.x + 1.0, f.z)]
                } else {
                    [(f.x, f.z), (f.x, f.z + 1.0)]
                };
                for (x, z) in ends {
                    owner.entry(corner(x, z)).or_insert(id);
                }
            }
            self.fences_of = Some(fences);
            self.fences_by_chunk = by;
            self.post_owner = owner;
            self.version += 1;
        }
        if self.walls_of.as_ref() != Some(&world.walls) {
            self.walls_of = Some(world.walls.clone());
            self.wall_corner_set = wall_corners(world.walls.iter().map(|w| (w.axis, w.x, w.z)));
            *self.wall_edges.borrow_mut() = None;
            self.fence_units.clear();
            self.version += 1;
        }
        if self.rooms_of.as_ref() != Some(&world.rooms) {
            self.rooms_of = Some(world.rooms.clone());
            self.version += 1;
        }
        if self.openings_of.as_ref() != Some(&world.openings) {
            self.openings_of = Some(world.openings.clone());
            *self.wall_edges.borrow_mut() = None;
            let mut grid = RectGrid::new(8.0);
            let lay = layout_of(world);
            for (i, o) in world.openings.iter().enumerate() {
                let k = storey_of_row(&lay, o.edge.z);
                if k < 0.0 {
                    continue;
                }
                let z = if k > 0.0 {
                    o.edge.z - storey_row(&lay, k)
                } else {
                    o.edge.z
                };
                grid.add(OpeningCell {
                    r: Rect {
                        x: o.edge.x - 1.0,
                        z: z - 1.0,
                        w: 2.0,
                        d: 2.0,
                    },
                    i,
                });
            }
            *self.opening_grid.borrow_mut() = grid;
            self.version += 1;
        }
        let porches = format!("{:?}", (&world.porches, &world.porch_pieces));
        if porches != self.porches_key {
            self.porches_key = porches;
            self.version += 1;
        }
        let mut relaid = false;
        let streets: Vec<Rect> = meta
            .and_then(|m| m.streets.as_ref())
            .into_iter()
            .flatten()
            .filter(|s| s.w >= s.d)
            .map(|s| Rect {
                x: s.x,
                z: s.z,
                w: s.w,
                d: s.d,
            })
            .collect();
        let index: HashMap<i64, usize> = world
            .plots
            .iter()
            .enumerate()
            .map(|(i, p)| (key_of(p.id), i))
            .collect();
        let same = |a: &PlotInfo, b: &PlotInfo| {
            a.public == b.public && a.storeys == b.storeys && a.house == b.house && a.roof == b.roof
        };
        for li in 0..self.plots.len() {
            let Some(&i) = index.get(&key_of(self.plots[li].info.id)) else {
                continue;
            };
            let info = &world.plots[i];
            if *info == self.plots[li].info {
                continue;
            }
            if same(info, &self.plots[li].info) {
                self.plots[li].info = info.clone();
                continue;
            }
            let one = WorldStructure {
                plots: vec![info.clone()],
                ..world.clone()
            };
            let fresh = layout(
                &one,
                &streets,
                &self.paths,
                meta.and_then(|m| m.facing.as_ref())
                    .and_then(|f| f.get(i))
                    .copied(),
            );
            if let Some(fresh) = fresh.into_iter().next() {
                let l = &mut self.plots[li];
                l.info = fresh.info;
                l.house = fresh.house;
                l.plot = fresh.plot;
                l.base = fresh.base;
                l.kind = fresh.base;
            }
            relaid = true;
        }
        if relaid {
            self.legacy.borrow_mut().clear();
        }
        if !relaid
            && self.objects_of.as_ref() == Some(&world.objects)
            && self.garages_of.as_ref() == Some(&world.garages)
        {
            return;
        }
        let poses: Vec<i32> = world
            .objects
            .iter()
            .flat_map(|o| {
                [
                    pose_hash(o),
                    js::to_int32(o.w * 1024.0 + o.d),
                    js::to_int32(o.id),
                ]
            })
            .collect();
        let garages_key = format!("{:?}", world.garages);
        let same_poses = self.poses.as_ref() == Some(&poses);
        self.poses = Some(poses);
        if !relaid && same_poses && garages_key == self.garages_key {
            self.objects_of = Some(world.objects.clone());
            self.garages_of = Some(world.garages.clone());
            return;
        }
        self.garages_key = garages_key;
        self.version += 1;
        self.objects_of = Some(world.objects.clone());
        self.garages_of = Some(world.garages.clone());
        let mut blocked = RectGrid::new(4.0);
        let mut by_plot: HashMap<i64, Vec<ObjectPlacement>> = HashMap::new();
        for o in &world.objects {
            let plot = self
                .plot_at_tile(o.x, o.z)
                .map_or(-1.0, |l| self.plots[l].info.id);
            blocked.add(Blocker {
                r: Rect {
                    x: o.x,
                    z: o.z,
                    w: o.w,
                    d: o.d,
                },
                plot,
                kind: BlockerKind::Thing,
                hash: pose_hash(o),
            });
            by_plot.entry(key_of(plot)).or_default().push(o.clone());
        }
        self.objects_by_plot = by_plot;
        *self.blocked.borrow_mut() = blocked;
        self.legacy.borrow_mut().clear();
        let mut garages: Vec<(i64, Option<GarageSpec>)> = Vec::new();
        for li in 0..self.plots.len() {
            let l = &self.plots[li];
            if l.base == Kind::Shop || l.base == Kind::Park {
                continue;
            }
            if let Some(list) = &world.garages {
                if let Some(g) = list.iter().find(|g| g.plot == l.plot.id) {
                    if l.house.is_some() || g.rot.is_some() {
                        garages.push((
                            key_of(l.info.id),
                            Some(GarageSpec {
                                x0: g.x0,
                                z0: g.z0,
                                x1: g.x1,
                                z1: g.z1,
                                door: g.rot.map(garage_door),
                            }),
                        ));
                    }
                }
            } else if l.base == Kind::House && l.house.is_some() {
                garages.push((key_of(l.info.id), self.legacy_garage(li, NO_FOCUS)));
            }
        }
        {
            let mut blocked = self.blocked.borrow_mut();
            for (plot, g) in &garages {
                if let Some(g) = g {
                    let h = mix(
                        mix(
                            mix(js::to_int32(g.x0 * 100.0), g.z0 * 100.0),
                            mix(js::to_int32(g.x1 * 100.0), g.z1 * 100.0) as f64,
                        ),
                        g.door.map_or(0.0, |d| d[0] * 3.0 + d[1] + 5.0),
                    );
                    blocked.add(Blocker {
                        r: Rect {
                            x: g.x0 - T,
                            z: g.z0 - T,
                            w: g.x1 - g.x0 + 2.0 * T,
                            d: g.z1 - g.z0 + 2.0 * T,
                        },
                        plot: *plot as f64,
                        kind: if world.garages.is_some() {
                            BlockerKind::Garage
                        } else {
                            BlockerKind::LegacyGarage
                        },
                        hash: h,
                    });
                }
            }
        }
        self.garages = garages.into_iter().collect();
    }

    /// The garage a game from before garages gets beside a neighbour's house (see the TS's `legacyGarage`).
    fn legacy_garage(&self, li: usize, focus: f64) -> Option<GarageSpec> {
        let l = &self.plots[li];
        let variant = if self.mode == Mode::Game
            && self
                .plots_near(&rect_of(&l.info), 2.0)
                .iter()
                .any(|&n| self.plots[n].info.id == focus)
        {
            focus
        } else {
            NO_FOCUS
        };
        let key = (key_of(l.info.id), key_of(variant));
        if let Some(known) = self.legacy.borrow().get(&key) {
            return *known;
        }
        let things: Vec<Rect> = self
            .blocked
            .borrow_mut()
            .near(&crect(&rect_of(&l.info)), 4.0)
            .into_iter()
            .filter(|b| b.kind == BlockerKind::Thing && !self.gone(b, variant))
            .map(|b| b.r)
            .collect();
        let out = garage(l, &things).map(|g| {
            let [x0, z0, x1, z1] = town_box(l.turned, [g.x0, g.z0, g.x1, g.z1]);
            GarageSpec {
                x0,
                z0,
                x1,
                z1,
                door: None,
            }
        });
        self.legacy.borrow_mut().insert(key, out);
        out
    }

    fn plot_at_tile(&self, x: f64, z: f64) -> Option<usize> {
        for c in self.plot_grid.borrow_mut().near(
            &CRect {
                x: x + 0.5,
                z: z + 0.5,
                w: 0.0,
                d: 0.0,
            },
            0.0,
        ) {
            let r = &self.plots[c.l].info;
            if x >= r.x && z >= r.z && x < r.x + r.w && z < r.z + r.d {
                return Some(c.l);
            }
        }
        None
    }

    fn gone(&self, b: &Blocker, focus: f64) -> bool {
        b.plot == focus
            && focus != NO_FOCUS
            && (b.kind == BlockerKind::LegacyGarage
                || (b.kind == BlockerKind::Thing && self.mode == Mode::Game))
    }

    fn kind_of(&self, l: &PlotLayout, focus: f64) -> Kind {
        if l.info.id == focus {
            Kind::Home
        } else {
            l.base
        }
    }

    /// The plot under a ground point, or the nearest within `reach` m.
    pub fn plot_near(&self, x: f64, z: f64, reach: f64) -> Option<PlotInfo> {
        let mut best: Option<PlotInfo> = None;
        let mut best_d = reach;
        for c in self.plot_grid.borrow_mut().near(
            &CRect {
                x,
                z,
                w: 0.0,
                d: 0.0,
            },
            reach,
        ) {
            let r = &self.plots[c.l].info;
            let d = distance_to_rect(x, z, r.x, r.z, r.w, r.d);
            if d <= best_d {
                (best, best_d) = (Some(r.clone()), d);
            }
        }
        best
    }

    /// Whether a rectangle is clear of the street's blockers (see the TS's `free`).
    fn free(
        &self,
        r: &Rect,
        m: f64,
        focus: f64,
        mut touched: Option<&mut HashSet<i64>>,
        cells: Option<&mut Vec<Rect>>,
    ) -> bool {
        let game = self.mode == Mode::Game;
        if let Some(c) = cells {
            c.push(Rect {
                x: r.x - m,
                z: r.z - m,
                w: r.w + 2.0 * m,
                d: r.d + 2.0 * m,
            });
        }
        let mut clear = true;
        for b in self.blocked.borrow_mut().near(&crect(r), m) {
            if !overlaps(r, &b.r, m) {
                continue;
            }
            if let Some(t) = touched.as_deref_mut() {
                if b.plot >= 0.0 {
                    t.insert(key_of(b.plot));
                }
            }
            if self.gone(b, focus) {
                continue;
            }
            clear = false;
        }
        if game {
            for c in self.plot_grid.borrow_mut().near(&crect(r), 0.0) {
                let info = &self.plots[c.l].info;
                if !overlaps(r, &rect_of(info), 0.0) {
                    continue;
                }
                if let Some(t) = touched.as_deref_mut() {
                    t.insert(key_of(info.id));
                }
                if info.id == focus {
                    clear = false;
                }
            }
        }
        clear
    }

    /// A hash of the blockers in rectangles (those of the focus lot left out in the game).
    fn blockers_hash(&self, rects: &[Rect], focus: f64, mut h: i32) -> i32 {
        for r in rects {
            for b in self.blocked.borrow_mut().near(&crect(r), 0.0) {
                if self.gone(b, focus) {
                    continue;
                }
                h = mix(h, b.hash as f64);
                h = mix(h, b.r.w * 31.0 + b.r.d);
            }
        }
        h
    }

    fn plots_near(&self, r: &Rect, m: f64) -> Vec<usize> {
        self.plot_grid
            .borrow_mut()
            .near(&crect(r), m)
            .into_iter()
            .filter(|c| overlaps(r, &rect_of(&self.plots[c.l].info), m))
            .map(|c| c.l)
            .collect()
    }

    /// A plot's pad (m): the level its share of the street stands at (0 without a surface).
    fn pad_of(&self, l: &PlotLayout) -> f64 {
        let Some(levels) = &self.levels else {
            return 0.0;
        };
        match self.plot_index.get(&key_of(l.info.id)) {
            None => levels.at(l.info.x + l.info.w / 2.0, l.info.z + l.info.d / 2.0),
            Some(&i) => levels.surface.pad_y(i),
        }
    }

    fn plot_chunk(l: &PlotLayout) -> f64 {
        chunk_at(l.info.x + l.info.w / 2.0, l.info.z + l.info.d / 2.0)
    }

    fn ground_rects(&mut self) -> &[(String, Vec<PathRect>, &'static str, f64)] {
        if self.ground_rects.is_none() {
            let mut v: Vec<(String, Vec<PathRect>, &'static str, f64)> =
                path_layers(&self.paths, "");
            v.extend(field_layers(&self.fields, ""));
            self.ground_rects = Some(v);
        }
        self.ground_rects.as_ref().unwrap()
    }

    fn plots_by_chunk(&mut self) -> &[(i64, Vec<usize>)] {
        if self.by_chunk.is_none() {
            let mut out: Vec<(i64, Vec<usize>)> = Vec::new();
            for (i, l) in self.plots.iter().enumerate() {
                let id = key_of(Self::plot_chunk(l));
                match out.iter_mut().find(|(k, _)| *k == id) {
                    Some((_, list)) => list.push(i),
                    None => out.push((id, vec![i])),
                }
            }
            self.by_chunk = Some(out);
        }
        self.by_chunk.as_ref().unwrap()
    }

    fn plots_in(&mut self, id: f64) -> Vec<usize> {
        self.plots_by_chunk()
            .iter()
            .find(|(k, _)| *k == key_of(id))
            .map(|(_, l)| l.clone())
            .unwrap_or_default()
    }

    /// Plans the street's own and every road side's kerbside furniture now (else they are planned when first asked for).
    pub fn prepare(&mut self) {
        self.static_parts();
        let rows: Vec<RowKey> = self.rows.iter().map(|(k, _)| *k).collect();
        for r in rows {
            self.kerb_of(r, NO_FOCUS);
        }
    }

    /// Every chunk with something of the street in it.
    pub fn chunk_ids(&mut self) -> Vec<f64> {
        let mut ids: HashSet<i64> = HashSet::new();
        for l in &self.plots {
            ids.insert(key_of(Self::plot_chunk(l)));
        }
        for (id, _) in self.static_parts() {
            ids.insert(*id);
        }
        for (id, _) in self.car_parts() {
            ids.insert(*id);
        }
        let rows: Vec<RowKey> = self.rows.iter().map(|(k, _)| *k).collect();
        for r in rows {
            for (id, ..) in &self.kerb_of(r, NO_FOCUS).chunks {
                ids.insert(*id);
            }
        }
        for f in &self.fields {
            ids.insert(key_of(chunk_at(f.x + f.w / 2.0, f.z + f.d / 2.0)));
        }
        for (id, _) in &self.fences_by_chunk {
            ids.insert(*id);
        }
        if self.options.ground {
            let rects: Vec<PathRect> = self
                .ground_rects()
                .iter()
                .flat_map(|(_, r, ..)| r.clone())
                .collect();
            for r in rects {
                ids.insert(key_of(chunk_at(r.x + r.w / 2.0, r.z + r.d / 2.0)));
            }
        }
        for id in self.ground_tiles.chunks(self.world) {
            ids.insert(key_of(id));
        }
        let mut out: Vec<i64> = ids.into_iter().collect();
        out.sort_unstable();
        out.into_iter().map(|i| i as f64).collect()
    }

    /// The chunk the focus lot's own share is in.
    pub fn focus_chunk(&self, focus: f64) -> Option<f64> {
        self.by_id
            .get(&key_of(focus))
            .map(|&i| Self::plot_chunk(&self.plots[i]))
    }

    /// Whether a wall (or a door or a window in one) stands on an edge.
    fn walled(&self, axis: Axis, x: f64, z: f64) -> bool {
        if self.wall_edges.borrow().is_none() {
            let mut set = HashSet::new();
            for e in &self.world.walls {
                set.insert(edge(e.axis, e.x, e.z));
            }
            for o in &self.world.openings {
                set.insert(edge(o.edge.axis, o.edge.x, o.edge.z));
            }
            *self.wall_edges.borrow_mut() = Some(set);
        }
        self.wall_edges
            .borrow()
            .as_ref()
            .unwrap()
            .contains(&edge(axis, x, z))
    }

    fn backed(&self, p: &PorchPieceInfo) -> bool {
        p.kind == client_base::protocol_world::PorchPieceKind::Canopy
            && canopy_back(p)
                .iter()
                .any(|(axis, x, z)| self.walled(*axis, *x, *z))
    }

    fn openings_near(&self, x0: f64, z0: f64, x1: f64, z1: f64, m: f64) -> Vec<usize> {
        self.opening_grid
            .borrow_mut()
            .near(
                &CRect {
                    x: x0,
                    z: z0,
                    w: x1 - x0,
                    d: z1 - z0,
                },
                m,
            )
            .into_iter()
            .map(|c| c.i)
            .collect()
    }

    /// What a plot's share is planned from with lot `focus` in view (see the TS's `plotKey`).
    fn plot_key(&self, li: usize, focus: f64) -> PlotKey {
        let l = &self.plots[li];
        let deps = self.plots_near(&rect_of(&l.info), 2.0);
        let variant = if deps.iter().any(|&d| self.plots[d].info.id == focus) {
            focus
        } else {
            NO_FOCUS
        };
        let id = (key_of(l.info.id), key_of(variant));
        let at = self
            .by_id
            .get(&key_of(variant))
            .map(|&i| &self.plots[i].info);
        let key = format!(
            "{}|{}",
            place_of(&l.info),
            at.map_or("-".to_string(), place_of)
        );
        let (left, right) = self.sides[li];
        let mut h = hd(&(
            &l.info.house,
            &l.info.roof,
            &l.info.storeys,
            l.info.public,
            left.map(|i| self.plots[i].info.house),
            right.map(|i| self.plots[i].info.house),
        ));
        if let Some((_, dress)) = self.dresses.iter().find(|(p, _)| *p == l.info.id) {
            h = mix(h, hd(dress) as f64);
        }
        h = mix(
            h,
            hd(&(
                l.turned,
                l.front,
                l.edge,
                l.door,
                l.path,
                l.drive,
                l.base,
                l.plot.x,
                l.plot.z,
                l.plot.w,
                l.plot.d,
                l.info.entry,
            )) as f64,
        );
        h = mix(
            mix(h, js::round(self.pad_of(l) * 1000.0)),
            (if self.world.cars.is_some() { 1.0 } else { 2.0 })
                + if self.world.garages.is_some() {
                    4.0
                } else {
                    8.0
                },
        );
        h = self.blockers_hash(
            &[Rect {
                x: l.info.x - 1.0,
                z: l.info.z - 1.0,
                w: l.info.w + 2.0,
                d: l.info.d + 2.0,
            }],
            variant,
            h,
        );
        if self.world.garages.is_none() && l.base == Kind::House {
            let g = self.legacy_garage(li, variant);
            h = mix(
                h,
                g.map_or(7.0, |g| {
                    hash_numbers(&[g.x0, g.z0, g.x1, g.z1], FNV_OFFSET) as f64
                }),
            );
        }
        if let Some([x0, z0, x1, z1]) = l.info.house {
            for i in self.openings_near(x0, z0, x1, z1, 1.0) {
                let o = &self.world.openings[i];
                h = mix(
                    mix(
                        mix(h, o.edge.x),
                        o.edge.z * 7.0 + if o.edge.axis == Axis::H { 1.0 } else { 2.0 },
                    ),
                    if o.kind == client_base::protocol_build::DoorOrWindow::Door {
                        4.0
                    } else {
                        6.0
                    },
                );
            }
            h = mix(h, self.cover_of(l));
            h = mix(h, hd(&self.boxes_of(l)) as f64);
        }
        for p in self.world.porches.iter().flatten() {
            if p.plot == l.info.id {
                h = mix(
                    mix(
                        mix(h, p.x),
                        p.z * 7.0 + if p.axis == Axis::H { 1.0 } else { 2.0 },
                    ),
                    p.out + 3.0,
                );
            }
        }
        for p in self.world.porch_pieces.iter().flatten() {
            if p.plot == l.info.id {
                h = mix(
                    mix(
                        mix(mix(mix(h, p.x), p.z), p.w * 64.0 + p.d * 8.0 + p.rot),
                        hd(&p.kind) as f64,
                    ),
                    if self.backed(p) { 1.0 } else { 0.0 },
                );
            }
        }
        let w = self.w;
        for o in self
            .objects_by_plot
            .get(&key_of(l.info.id))
            .into_iter()
            .flatten()
        {
            h = mix(
                h,
                if self
                    .world
                    .rooms
                    .get((o.z * w + o.x) as usize)
                    .copied()
                    .unwrap_or(0)
                    != 0
                {
                    1.0
                } else {
                    0.0
                },
            );
        }
        PlotKey {
            l: li,
            variant,
            id,
            hash: h,
            key,
        }
    }

    fn plot_out(&mut self, k: &PlotKey) -> &PlotOut {
        let fresh = !matches!(self.plot_units.get(&k.id), Some((h, ..)) if *h == k.hash);
        if fresh {
            let out = self.plan_plot(k.l, k.variant);
            let chunk = Self::plot_chunk(&self.plots[k.l]);
            self.plot_units
                .insert(k.id, (k.hash, out, chunk, k.variant));
        }
        &self.plot_units[&k.id].1
    }

    /// Lets go of the parts kept that the street won't soon plan a chunk from (see the TS's `keepUnits`).
    pub fn keep_units(&mut self, chunks: Option<&HashSet<i64>>, focus: f64) {
        self.plot_units.retain(|_, u| {
            !(chunks.is_some_and(|c| !c.contains(&key_of(u.2)))
                || (u.3 != NO_FOCUS && u.3 != focus))
        });
        if let Some(c) = chunks {
            self.fence_units.retain(|id, _| c.contains(id));
        }
    }

    /// How many plots' shares are kept (for the tests).
    pub fn plot_units_kept(&self) -> usize {
        self.plot_units.len()
    }

    /// A plot's share of the street with lot `focus` in view (see the TS's `planPlot`).
    fn plan_plot(&mut self, li: usize, focus: f64) -> PlotOut {
        let world = self.world;
        let game = self.mode == Mode::Game;
        let mut parts = Parts::new();
        let l = self.plots[li].clone();
        let kind = self.kind_of(&l, focus);
        let home = kind == Kind::Home;
        let mut silhouettes = None;
        let mut spec_out = None;
        let mut lot = None;
        let dress = if (kind == Kind::Shop || kind == Kind::House) && l.house.is_some() {
            self.dresses
                .iter()
                .find(|(p, _)| *p == l.info.id)
                .map(|(_, d)| d.clone())
        } else {
            None
        };
        let porches: Option<Vec<PorchInfo>> = world
            .porches
            .as_ref()
            .map(|ps| ps.iter().filter(|p| p.plot == l.info.id).cloned().collect());
        let pieces: Option<Vec<PorchPieceInfo>> = world
            .porch_pieces
            .as_ref()
            .map(|ps| ps.iter().filter(|p| p.plot == l.info.id).cloned().collect());
        let lone_garage = if home && game && l.house.is_none() {
            self.garages.get(&key_of(l.info.id)).copied().flatten()
        } else {
            None
        };
        let lone: Option<[f64; 4]> = lone_garage.map(|g| [g.x0, g.z0, g.x1, g.z1]).or_else(|| {
            if home && game && l.house.is_none() {
                pieces
                    .as_ref()
                    .and_then(|p| p.first())
                    .map(|p| [p.x, p.z, p.x + p.w, p.z + p.d])
            } else {
                None
            }
        });
        if (kind == Kind::House || kind == Kind::Shop || home)
            && (l.house.is_some() || lone.is_some())
        {
            let g = if kind == Kind::Shop || dress.is_some() {
                None
            } else if world.garages.is_some() {
                self.garages.get(&key_of(l.info.id)).copied().flatten()
            } else if home {
                None
            } else {
                self.legacy_garage(li, focus)
            };
            let [x0, z0, x1, z1] = l.info.house.or(lone).unwrap();
            let front = if l.turned {
                [-l.front, 0.0]
            } else {
                [0.0, l.front]
            };
            let mut spec = SilhouetteSpec {
                x0,
                z0,
                x1,
                z1,
                lot: [l.info.x, l.info.z],
                home,
                dressing_only: home && game,
                front,
                door: l.door,
                porches: porches.clone(),
                pieces: pieces.clone(),
                walled: None,
                garage: g,
                roof: l.plot.roof,
                cover: Some(self.cover_of(&l)),
                storeys: l.plot.storeys,
                boxes: l.info.house.map(|_| self.boxes_of(&l)),
                lived: kind == Kind::House && self.options.lived,
            };
            if let Some(dress) = &dress {
                self.outdoors(&l, &mut parts);
                let dressed = self.lot_dressed(&l, dress);
                return PlotOut {
                    parts,
                    silhouettes,
                    spec: Some(spec),
                    lot,
                    dressed: Some(dressed),
                };
            }
            let mut near: Vec<usize> = self.openings_near(x0, z0, x1, z1, 2.0);
            near.sort_unstable();
            let openings: Vec<Opening> = near
                .into_iter()
                .map(|i| world.openings[i].clone())
                .collect();
            let plan = {
                let walled = |a: Axis, x: f64, z: f64| self.walled(a, x, z);
                let mut s = spec.clone();
                if s.dressing_only
                    && pieces.as_ref().is_some_and(|p| {
                        p.iter()
                            .any(|p| p.kind == client_base::protocol_world::PorchPieceKind::Canopy)
                    })
                {
                    s.walled = Some(&walled);
                }
                unbind(
                    self.planner
                        .silhouettes(&[s], &openings, Some(&layout_of(world))),
                )
            };
            spec.walled = None;
            if spec.dressing_only {
                let mut lp = LotPlan {
                    silhouettes: plan.clone(),
                    props: Geo::new(),
                    glow: Geo::new(),
                    pools: Geo::new(),
                    porches: Vec::new(),
                };
                let mut looks: Vec<u32> = Vec::new();
                for (_, look) in &plan.lamps {
                    if let Some(look) = look {
                        if !looks.contains(look) {
                            looks.push(*look);
                        }
                    }
                }
                for look in looks {
                    let (mut props, mut glow, mut pools) = (
                        Painter::new(Geo::new()),
                        Painter::new(Geo::new()),
                        Geo::new(),
                    );
                    lamps(
                        plan.lamps.iter().filter(|l| l.1 == Some(look)),
                        &mut props,
                        &mut glow,
                        &mut pools,
                    );
                    lp.porches.push(PorchLamps {
                        look,
                        props: props.geo,
                        glow: glow.geo,
                        pools,
                    });
                }
                let (mut props, mut glow) = (Painter::new(Geo::new()), Painter::new(Geo::new()));
                lamps(
                    plan.lamps.iter().filter(|l| l.1.unwrap_or(0) == 0),
                    &mut props,
                    &mut glow,
                    &mut lp.pools,
                );
                lp.props = props.geo;
                lp.glow = glow.geo;
                lot = Some(lp);
            } else {
                lamps(
                    plan.lamps.iter(),
                    &mut parts.props,
                    &mut parts.glow,
                    &mut parts.pools,
                );
                silhouettes = Some(plan);
            }
            spec_out = Some(spec);
        }
        if kind == Kind::House && l.house.is_some() {
            self.garden(&l, focus, &mut parts);
        }
        if kind == Kind::Shop && l.house.is_some() {
            awning(&l, &mut parts);
        }
        if !home {
            self.outdoors(&l, &mut parts);
        }
        PlotOut {
            parts,
            silhouettes,
            spec: spec_out,
            lot,
            dressed: None,
        }
    }

    /// The things outdoors on a lot not in view (the game's: `StreetSource.look`), into `parts`.
    fn outdoors(&mut self, l: &PlotLayout, parts: &mut Parts) {
        let world = self.world;
        let (Mode::Game, Some(look)) = (self.mode, self.options.look) else {
            return;
        };
        let (w, d) = (self.w, self.d);
        for o in self
            .objects_by_plot
            .get(&key_of(l.info.id))
            .cloned()
            .unwrap_or_default()
        {
            if o.z + o.d > d {
                continue;
            }
            let mut indoors = false;
            let mut z = o.z;
            while z < o.z + o.d {
                let mut x = o.x;
                while x < o.x + o.w {
                    indoors =
                        indoors || world.rooms.get((z * w + x) as usize).copied().unwrap_or(0) != 0;
                    x += 1.0;
                }
                z += 1.0;
            }
            let Some(ObjectLook {
                model,
                footprint,
                stand_in,
            }) = look(&o.def)
            else {
                continue;
            };
            if indoors {
                continue;
            }
            set_in(&mut self.footprints, &model, footprint);
            set_in(&mut self.stand_ins, &model, stand_in);
            let (cx, cz) = object_centre(o.x, o.z, o.w, o.d, o.offset);
            let v = placement_variation((self.options.vary)(&model), o.x, o.z);
            parts.put(
                self.options.has,
                None,
                &model,
                cx,
                cz,
                (o.rot * PI) / 2.0 + (o.turn.unwrap_or(0.0) * PI) / 180.0 + v.turn,
                v.size,
                v.size,
                o.lift.unwrap_or(0.0),
            );
        }
    }

    /// A lot with a look as drawn closed (`lot_look_building` on its walls' box).
    fn lot_building(&self, l: &PlotLayout, dress: &LotDress) -> TownBuilding {
        let [x0, z0, x1, z1] = l.info.house.unwrap();
        let pad = self.pad_of(l);
        TownBuilding {
            chunk: Some(Self::plot_chunk(l)),
            ..lot_look_building(
                [x0 - T, z0 - T, x1 + T, z1 + T],
                &dress.look,
                l.info.storeys.unwrap_or(1.0),
                pad,
                &|_, _| pad,
                dress.hours.as_ref(),
                dress.flats,
            )
        }
    }

    /// `lot_building` dressed: its door where the lot's own front door is, the flats' where the next one is.
    fn lot_dressed(&self, l: &PlotLayout, dress: &LotDress) -> Dressed {
        let t = self.lot_building(l, dress);
        let [x0, z0, x1, z1] = l.info.house.unwrap();
        let (fx, fz) = if l.turned {
            (-l.front, 0.0)
        } else {
            (0.0, l.front)
        };
        let doors = self.front_doors(l, fx, fz);
        let door = doors.first().copied();
        let flats = doors.get(1).copied();
        let [mx, mz] = door.unwrap_or([
            (x0 + x1) / 2.0 + (fx * (x1 - x0)) / 2.0,
            (z0 + z1) / 2.0 + (fz * (z1 - z0)) / 2.0,
        ]);
        let d = dress_building(
            &t,
            dress.look.use_,
            Some([mx + fx * 6.0, mz + fz * 6.0]),
            door,
            flats,
        );
        Dressed {
            t,
            parts: d.parts,
            panes: d.panes,
        }
    }

    /// The middles of a lot's front doors (see the TS's `frontDoors`).
    fn front_doors(&self, l: &PlotLayout, fx: f64, fz: f64) -> Vec<[f64; 2]> {
        let [x0, z0, x1, z1] = l.info.house.unwrap();
        let along_x = fz != 0.0;
        let line = if fz > 0.0 {
            z1
        } else if fz < 0.0 {
            z0
        } else if fx > 0.0 {
            x1
        } else {
            x0
        };
        let lay = layout_of(self.world);
        let mut tiles: Vec<f64> = Vec::new();
        for i in self.openings_near(x0, z0, x1, z1, 1.0) {
            let o = &self.world.openings[i];
            let e = &o.edge;
            if o.kind != client_base::protocol_build::DoorOrWindow::Door
                || storey_of_row(&lay, e.z) != 0.0
            {
                continue;
            }
            let on = if along_x {
                e.axis == Axis::H && e.z == line && e.x >= x0 && e.x < x1
            } else {
                e.axis == Axis::V && e.x == line && e.z >= z0 && e.z < z1
            };
            let a = if along_x { e.x } else { e.z };
            if on && !tiles.contains(&a) {
                tiles.push(a);
            }
        }
        let mid = if along_x {
            (x0 + x1) / 2.0
        } else {
            (z0 + z1) / 2.0
        };
        let mut order = tiles.clone();
        order.sort_by(|p, q| {
            ((p + 0.5 - mid).abs() - (q + 0.5 - mid).abs())
                .partial_cmp(&0.0)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        let mut out = Vec::new();
        for a in order {
            if !tiles.contains(&a) {
                continue;
            }
            let (mut lo, mut hi) = (a, a);
            while tiles.contains(&(lo - 1.0)) {
                lo -= 1.0;
            }
            while tiles.contains(&(hi + 1.0)) {
                hi += 1.0;
            }
            tiles.retain(|t| *t < lo || *t > hi);
            let c = (lo + hi + 1.0) / 2.0;
            out.push(if along_x { [c, line] } else { [line, c] });
        }
        out
    }

    /// A neighbour's garden (see the TS's `garden`), with lot `focus` in view.
    fn garden(&self, l: &PlotLayout, focus: f64, parts: &mut Parts) {
        let world = self.world;
        let (plot, front, turned) = (&l.plot, l.front, l.turned);
        let h = l.house.unwrap();
        let is_free = |r: Rect, m: f64| self.free(&town_rect(turned, r), m, focus, None, None);
        let front_wall = if front > 0.0 { h[3] + T } else { h[1] - T };
        let has = self.options.has;
        // A game without cars of its own: a car on some driveways, for good.
        let end = if world.cars.is_none() {
            l.drive.map(|d| DriveEnd {
                x: d.x + d.w / 2.0,
                z: if front > 0.0 { d.z } else { d.z + d.d },
                front,
                street: 0.0,
            })
        } else {
            None
        };
        if let Some(car) = end.and_then(|e| park_car(&rect_of(plot), &e, false)) {
            let (x, z) = town_point(turned, car.x, car.z);
            parked(
                parts,
                x,
                z,
                town_yaw(turned, car.yaw),
                &CARS[car.body],
                CAR_PAINT[car.paint],
                0.0,
                1,
            );
        }
        let door = l.door;
        let depth = 0.85;
        let bed_rect = |a: f64, b: f64| Rect {
            x: a,
            z: f64::min(front_wall, front_wall + front * depth),
            w: b - a,
            d: depth,
        };
        let runs: Vec<(f64, f64)> = match door {
            None => vec![(h[0] + 0.1, h[2] - 0.1)],
            Some(d) => vec![(h[0] + 0.1, d - 1.3), (d + 1.3, h[2] - 0.1)],
        };
        let plant = |parts: &mut Parts, kind: usize, x: f64, z: f64, sx: f64, sy: f64, yaw: f64| {
            let (tx, tz) = town_point(turned, x, z);
            parts.plants[kind].push(Inst::new(tx, tz, sx, sy, town_yaw(turned, yaw)));
        };
        for (a0, a1) in runs {
            if a1 - a0 < 1.2 {
                continue;
            }
            let r = bed_rect(a0, a1);
            if !is_free(r, 0.1) {
                continue;
            }
            let (z0, z1) = (r.z, r.z + r.d);
            let (tx, tz) = town_point(turned, 0.0, 0.0);
            parts
                .props
                .at(tx, tz, town_yaw(turned, 0.0), 0.0)
                .paint("#3E2C20", 0.95, 0.0)
                .r#box(a0, 0.0, z0, a1, 0.045, z1, "ny");
            let ez = if front > 0.0 { z1 } else { z0 };
            parts
                .props
                .at(tx, tz, town_yaw(turned, 0.0), 0.0)
                .paint("#B5AEA2", 0.85, 0.0)
                .r#box(
                    a0 - 0.04,
                    0.0,
                    f64::min(ez, ez + front * 0.08),
                    a1 + 0.04,
                    0.08,
                    f64::max(ez, ez + front * 0.08),
                    "ny",
                );
            let mut x = a0 + 0.35;
            while x < a1 - 0.2 {
                let k = hash(x, plot.z, 40.0);
                let back = front_wall + front * 0.3;
                let fore = front_wall + front * 0.62;
                if k < 0.45 {
                    plant(
                        parts,
                        BUSH,
                        x,
                        back,
                        0.42 + hash(x, 1.0, 41.0) * 0.18,
                        0.4 + hash(x, 2.0, 41.0) * 0.25,
                        hash(x, 3.0, 42.0) * 6.28,
                    );
                }
                plant(
                    parts,
                    FLOWERS,
                    x + 0.15,
                    if k < 0.45 { fore } else { (back + fore) / 2.0 },
                    0.85 + hash(x, 4.0, 43.0) * 0.35,
                    0.8 + hash(x, 5.0, 43.0) * 0.4,
                    hash(x, 6.0, 44.0) * 6.28,
                );
                x += 0.62;
            }
        }
        for cx in [h[0] - 0.55, h[2] + 0.55] {
            let cz = front_wall + front * 0.2;
            let r = Rect {
                x: cx - 0.5,
                z: cz - 0.5,
                w: 1.0,
                d: 1.0,
            };
            if is_free(r, 0.0) && !l.drive.is_some_and(|d| overlaps(&r, &d, 0.2)) {
                plant(parts, BUSH, cx, cz, 0.7, 0.75, hash(cx, cz, 45.0) * 6.28);
            }
        }
        if let Some(d) = l.door {
            if hash(plot.x, plot.z, 46.0) < 0.8 {
                for dx in [-0.85, 0.85] {
                    let (px, pz) = (d + dx, front_wall + front * 0.32);
                    if is_free(
                        Rect {
                            x: px - 0.2,
                            z: pz - 0.2,
                            w: 0.4,
                            d: 0.4,
                        },
                        0.0,
                    ) {
                        let (tx, tz) = town_point(turned, px, pz);
                        let s = 0.85 + hash(px, pz, 48.0) * 0.3;
                        parts.put(
                            has,
                            None,
                            prop::POT,
                            tx,
                            tz,
                            town_yaw(turned, hash(px, pz, 47.0) * 6.28),
                            s,
                            s,
                            0.0,
                        );
                    }
                }
            }
        }
        if let Some(path) = l.path {
            if hash(plot.x, plot.z, 49.0) < 0.55 {
                let (a, b) = (
                    f64::min(l.edge, front_wall) + 1.0,
                    f64::max(l.edge, front_wall) - 1.0,
                );
                let (mut z, mut i) = (a, 0);
                while z <= b {
                    let px = if i % 2 != 0 {
                        path.x - 0.22
                    } else {
                        path.x + path.w + 0.22
                    };
                    if is_free(
                        Rect {
                            x: px - 0.1,
                            z: z - 0.1,
                            w: 0.2,
                            d: 0.2,
                        },
                        0.0,
                    ) {
                        let (tx, tz) = town_point(turned, px, z);
                        parts.put(
                            has,
                            None,
                            prop::PATH_LIGHT,
                            tx,
                            tz,
                            town_yaw(turned, 0.0),
                            1.0,
                            1.0,
                            0.0,
                        );
                    }
                    z += 2.2;
                    i += 1;
                }
            }
        }
    }

    /// A road side's kerbside furniture with lot `focus` in view (see the TS's `kerbOf`).
    fn kerb_of(&mut self, row: RowKey, focus: f64) -> &KerbOut {
        let v = self.kerb_variant(row, focus);
        &self.kerb_units[&(row, key_of(v))].1
    }

    /// Plans what `kerb_of` gives (if it isn't kept) and says which unit it is: the focus's own, or the plain one.
    fn kerb_variant(&mut self, row: RowKey, focus: f64) -> f64 {
        let ids = self
            .rows
            .iter()
            .find(|(k, _)| *k == row)
            .map(|(_, l)| l.clone())
            .unwrap_or_default();
        let row_hash = hd(&ids
            .iter()
            .map(|&i| self.plots[self.fronting[i].as_ref().unwrap().l].base)
            .collect::<Vec<_>>());
        self.kerb_unit(row, &ids, NO_FOCUS, row_hash);
        if focus == NO_FOCUS {
            return NO_FOCUS;
        }
        let on_row = ids
            .iter()
            .any(|&i| self.plots[self.fronting[i].as_ref().unwrap().l].info.id == focus);
        let plain_touched = self.kerb_units[&(row, key_of(NO_FOCUS))]
            .1
            .touched
            .contains(&key_of(focus));
        if on_row || plain_touched {
            self.kerb_unit(row, &ids, focus, row_hash);
            return focus;
        }
        NO_FOCUS
    }

    fn kerb_unit(&mut self, row: RowKey, ids: &[usize], variant: f64, row_hash: i32) {
        let id = (row, key_of(variant));
        if let Some((h, out, _)) = self.kerb_units.get(&id) {
            if *h == self.blockers_hash(&out.cells, variant, row_hash) {
                return;
            }
        }
        let out = self.plan_kerb(row.0, row.1, ids, variant);
        let h = self.blockers_hash(&out.cells, variant, row_hash);
        let carry = self.row_carry(row, variant);
        self.kerb_units.insert(id, (h, out, carry));
    }

    fn plan_kerb(&self, r: usize, side: i8, row_ids: &[usize], focus: f64) -> KerbOut {
        let world = self.world;
        let road = self.road(r);
        let index = &self.index;
        let has = self.options.has;
        let mut out = KerbOut {
            chunks: Vec::new(),
            touched: HashSet::new(),
            cells: Vec::new(),
            rank: None,
        };
        if !has_sidewalks(Some(road)) {
            return out;
        }
        let ground_fn = self
            .levels
            .as_ref()
            .map(|lv| move |x: f64, z: f64| lv.at(x, z));
        let ground: Option<&dyn Fn(f64, f64) -> f64> =
            ground_fn.as_ref().map(|g| g as &dyn Fn(f64, f64) -> f64);
        let mut chunks: Vec<(i64, Parts)> = Vec::new();
        fn at(chunks: &mut Vec<(i64, Parts)>, x: f64, z: f64) -> &mut Parts {
            let id = key_of(chunk_at(x, z));
            let i = match chunks.iter().position(|(k, _)| *k == id) {
                Some(i) => i,
                None => {
                    chunks.push((id, Parts::new()));
                    chunks.len() - 1
                }
            };
            &mut chunks[i].1
        }
        let mut touched = HashSet::new();
        let mut cells = Vec::new();
        let kerb = Kerb::new(road, r, side, &self.walk_stops, &self.cuts);
        let along = |(x, z): (f64, f64)| kerb.along(x, z);
        struct Front {
            l: usize,
            kind: Kind,
            s0: f64,
            s1: f64,
            door: Option<f64>,
            drive: Option<[f64; 2]>,
        }
        let mut row: Vec<Front> = row_ids
            .iter()
            .map(|&i| {
                let li = self.fronting[i].as_ref().unwrap().l;
                let l = &self.plots[li];
                let at = |u: f64| town_point(l.turned, u, l.edge);
                let (a, b) = (along(at(l.plot.x)), along(at(l.plot.x + l.plot.w)));
                let drive = l.drive.map(|d| {
                    let (p, q) = (along(at(d.x)), along(at(d.x + d.w)));
                    if p <= q { [p, q] } else { [q, p] }
                });
                Front {
                    l: li,
                    kind: self.kind_of(l, focus),
                    s0: f64::min(a, b),
                    s1: f64::max(a, b),
                    door: l.door.map(|d| along(at(d))),
                    drive,
                }
            })
            .collect();
        row.sort_by(|a, b| a.s0.partial_cmp(&b.s0).unwrap_or(std::cmp::Ordering::Equal));
        let mut mouths = self.kerb_mouths(r, side, &kerb);
        let clear = |mouths: &[(f64, f64)], s: f64, m: f64| {
            s > 1.0
                && s < kerb.length - 1.0
                && kerb.open(s)
                && !mouths.iter().any(|(a, b)| s > a - m && s < b + m)
        };
        let mut used: Vec<f64> = Vec::new();
        let near = |used: &[f64], s: f64, m: f64| used.iter().any(|u| (u - s).abs() < m);
        let keep = world
            .pull_over_streets
            .iter()
            .flatten()
            .find(|b| b.road == r as f64)
            .map(|b| b.keep);
        let kerb_d = match keep {
            None => SIDEWALK - KERB - 0.3,
            Some(k) => f64::min(SIDEWALK - KERB - 0.3, k - KERBSIDE_REACH),
        };
        let on = |s: f64, d: f64| kerb.at(s, d);
        macro_rules! free {
            ($r:expr, $m:expr) => {
                self.free(&$r, $m, focus, Some(&mut touched), Some(&mut cells))
            };
        }
        let mut rank: Option<(f64, Option<f64>)> = None;
        if !row.is_empty() && self.ranks.iter().any(|(k, _)| *k == (r, side)) {
            let first = side > 0;
            let outward = if first { -1.0 } else { 1.0 };
            let cs = (if first {
                row[0].s0
            } else {
                row[row.len() - 1].s1
            }) + outward * RANK_OUT;
            let [cx, cz] = kerb.at(cs, -RANK_BACK);
            let shelter = Rect {
                x: cx - 1.6,
                z: cz - 1.6,
                w: 3.2,
                d: 3.2,
            };
            if clear(&mouths, cs, 1.6)
                && free!(shelter, 0.2)
                && !index.on_road(cx, cz, 1.0, Some(r))
            {
                let p = at(&mut chunks, cx, cz);
                p.put(
                    has,
                    ground,
                    prop::SHELTER,
                    cx,
                    cz,
                    kerb.yaw(cs),
                    1.0,
                    1.0,
                    0.0,
                );
                blob(&mut p.shadows, cx, cz, 1.7, 0.6, kerb.yaw(cs), 0.35, 0.02);
                rank = Some((cs, None));
                let ss = cs + outward * (RANK_HALF + RANK_GAP + 0.1);
                if clear(&mouths, ss, 0.3) && !near(&used, ss, RANK_GAP) {
                    used.push(ss);
                    let [x, z] = on(ss, kerb_d);
                    at(&mut chunks, x, z).put(
                        has,
                        ground,
                        prop::TAXI_SIGN,
                        x,
                        z,
                        kerb.yaw(ss),
                        1.0,
                        1.0,
                        0.0,
                    );
                    rank = Some((cs, Some(ss)));
                    mouths.push((ss - RANK_GAP, ss + RANK_GAP));
                }
                mouths.push((cs - RANK_HALF - RANK_GAP, cs + RANK_HALF + RANK_GAP));
            }
        }
        // Streetlights, one per plot width, staggered between the two sides.
        let mut lights: Vec<f64> = row
            .iter()
            .map(|f| f.s0 + if side > 0 { 1.2 } else { (f.s1 - f.s0) / 2.0 })
            .collect();
        if let Some(last) = row.last() {
            lights.push(last.s1 + if side > 0 { 1.2 } else { -1.2 });
        }
        for s0 in lights {
            let Some(s) = [0.0, 1.5, -1.5, 3.0, -3.0]
                .iter()
                .map(|d| s0 + d)
                .find(|&s| clear(&mouths, s, 1.2) && !near(&used, s, 1.5))
            else {
                continue;
            };
            used.push(s);
            let [x, z] = on(s, kerb_d);
            let p = at(&mut chunks, x, z);
            let yaw = kerb.yaw(s);
            p.props.at_on(x, z, yaw, WALK_Y, ground);
            p.glow.at_on(x, z, yaw, WALK_Y, ground);
            streetlight(&mut p.props, &mut p.glow);
            blob(&mut p.shadows, x, z, 0.32, 0.32, 0.0, 0.45, WALK_Y + 0.004);
            let [px, pz] = on(s, kerb_d + 0.5);
            pool(&mut p.pools, px, pz, 4.2, ground);
        }
        // Mailboxes in front of every house.
        for f in &row {
            let Some(door) = f.door else { continue };
            if f.kind != Kind::House && f.kind != Kind::Home {
                continue;
            }
            let away = if f.drive.is_some_and(|d| (d[0] + d[1]) / 2.0 > door) {
                -1.0
            } else {
                1.0
            };
            let Some(s) = [0.95 * away, -0.95 * away, 1.6 * away]
                .iter()
                .map(|d| door + d)
                .find(|&s| clear(&mouths, s, 0.25) && !near(&used, s, 0.6))
            else {
                continue;
            };
            used.push(s);
            let [x, z] = on(s, kerb_d);
            let p = at(&mut chunks, x, z);
            let pl = &self.plots[f.l].plot;
            p.props.at_on(
                x,
                z,
                kerb.yaw(s) + (hash(x, z, 9.0) - 0.5) * 0.5,
                WALK_Y,
                ground,
            );
            mailbox(&mut p.props, pick(&MAILBOX, pl.x, pl.z, 3.0));
            blob(
                &mut p.shadows,
                x,
                z,
                0.2,
                0.3,
                kerb.yaw(s),
                0.35,
                WALK_Y + 0.004,
            );
        }
        // A hydrant every other plot.
        for (i, f) in row.iter().enumerate() {
            if (i + if side > 0 { 0 } else { 1 }) % 2 != 0 {
                continue;
            }
            let Some(s) = [6.0, 8.0, 4.0, 10.0]
                .iter()
                .map(|d| f.s0 + d)
                .find(|&s| s < f.s1 && clear(&mouths, s, 0.8) && !near(&used, s, 1.2))
            else {
                continue;
            };
            used.push(s);
            let [x, z] = on(s, kerb_d);
            let p = at(&mut chunks, x, z);
            p.props
                .at_on(x, z, kerb.yaw(s) + hash(x, z, 5.0) * 0.6, WALK_Y, ground);
            hydrant(
                &mut p.props,
                if hash(x, z, 4.0) < 0.75 {
                    "#B32B24"
                } else {
                    "#D9A520"
                },
            );
            blob(&mut p.shadows, x, z, 0.22, 0.22, 0.0, 0.4, WALK_Y + 0.004);
        }
        // Bins out by some driveways, on the garden side of the sidewalk.
        for f in &row {
            let pl = &self.plots[f.l].plot;
            let Some(drive) = f.drive else { continue };
            if (f.kind != Kind::House && f.kind != Kind::Home) || hash(pl.x, pl.z, 12.0) > 0.6 {
                continue;
            }
            let outer = if (drive[0] + drive[1]) / 2.0 > (f.s0 + f.s1) / 2.0 {
                1.0
            } else {
                -1.0
            };
            let n = if hash(pl.x, pl.z, 13.0) < 0.5 { 2 } else { 1 };
            for k in 0..n {
                let s = (if outer > 0.0 {
                    drive[1] + 0.45
                } else {
                    drive[0] - 0.45
                }) + outer * k as f64 * 0.7;
                if !clear(&mouths, s, 0.35)
                    || near(&used, s, 0.5)
                    || s > f.s1 - 0.3
                    || s < f.s0 + 0.3
                {
                    continue;
                }
                used.push(s);
                let [x, z] = on(s, 0.4);
                let p = at(&mut chunks, x, z);
                p.props.at_on(
                    x,
                    z,
                    kerb.yaw(s) + PI + (hash(x, z, 6.0) - 0.5) * 0.3,
                    WALK_Y,
                    ground,
                );
                bin(
                    &mut p.props,
                    BIN[(k + (hash(pl.x, 1.0, 14.0) * 3.0).floor() as usize) % BIN.len()],
                );
                blob(&mut p.shadows, x, z, 0.36, 0.4, 0.0, 0.4, WALK_Y + 0.004);
            }
        }
        // In front of the public places: planters, benches, litter bins.
        for f in &row {
            if f.kind != Kind::Park && f.kind != Kind::Shop {
                continue;
            }
            let pl = &self.plots[f.l].plot;
            let mut k = (hash(pl.x, pl.z, 70.0) * 2.0).floor() as i64;
            let mut s0 = f.s0 + 2.2;
            while s0 < f.s1 - 2.0 {
                let bench = k % 2 == 1;
                k += 1;
                let found = [0.0, 0.6, -0.6].iter().map(|d| s0 + d).find(|&s| {
                    clear(&mouths, s, if bench { 1.3 } else { 0.8 })
                        && !near(&used, s, if bench { 1.5 } else { 1.0 })
                });
                s0 += 3.6;
                let Some(s) = found else { continue };
                used.push(s);
                let [x, z] = on(s, kerb_d);
                let yaw = kerb.yaw(s);
                if bench {
                    let p = at(&mut chunks, x, z);
                    p.put(has, ground, prop::BENCH, x, z, yaw + PI, 1.0, 1.0, 0.0);
                    blob(&mut p.shadows, x, z, 0.95, 0.3, yaw, 0.35, WALK_Y + 0.004);
                    let bs = s + if hash(x, z, 71.0) < 0.5 { -1.2 } else { 1.2 };
                    if clear(&mouths, bs, 0.3) && !near(&used, bs, 0.5) {
                        used.push(bs);
                        let [bx, bz] = on(bs, kerb_d);
                        p.put(
                            has,
                            ground,
                            prop::LITTER_BIN,
                            bx,
                            bz,
                            kerb.yaw(bs) + (hash(x, z, 72.0) - 0.5) * 0.5,
                            0.9,
                            0.9,
                            0.0,
                        );
                    }
                } else {
                    let p = at(&mut chunks, x, z);
                    let sc = 0.9 + hash(x, z, 75.0) * 0.15;
                    p.put(
                        has,
                        ground,
                        if hash(x, z, 73.0) < 0.75 {
                            prop::PLANTER
                        } else {
                            prop::FLOWER_TUB
                        },
                        x,
                        z,
                        hash(x, z, 74.0) * 6.28,
                        sc,
                        sc,
                        0.0,
                    );
                    blob(&mut p.shadows, x, z, 0.5, 0.5, 0.0, 0.4, WALK_Y + 0.004);
                }
            }
        }
        // A street-name sign on the corner at the row's ends.
        if !row.is_empty() && side > 0 {
            for s in [row[0].s0 - 0.9, row[row.len() - 1].s1 + 0.9] {
                if !clear(&mouths, s, 0.3) || near(&used, s, 0.8) {
                    continue;
                }
                used.push(s);
                let [x, z] = on(s, kerb_d);
                at(&mut chunks, x, z).put(
                    has,
                    ground,
                    prop::SIGN,
                    x,
                    z,
                    kerb.yaw(s) + PI / 4.0,
                    1.0,
                    1.0,
                    0.0,
                );
            }
        }
        // Where nobody lives along the road: a promenade on the water's side, else now and then a bench with a view.
        let empty = |s: f64| !row.iter().any(|f| s > f.s0 - 6.0 && s < f.s1 + 6.0);
        if road.lots.is_some_and(|l| l != 0 && l != side) {
            let (mut s, mut k) = (6.0, 0);
            while s < kerb.length - 6.0 {
                if empty(s) && clear(&mouths, s, 1.4) && !near(&used, s, 2.0) {
                    if k % 2 == 0 {
                        self.verge_bench(
                            &kerb,
                            r,
                            s,
                            -1.1,
                            focus,
                            &mut chunks,
                            &mut used,
                            &mut touched,
                            &mut cells,
                            ground,
                        );
                    } else {
                        let [x, z] = on(s, 0.35);
                        used.push(s);
                        let p = at(&mut chunks, x, z);
                        p.props.at_on(x, z, kerb.yaw(s) + PI, WALK_Y, ground);
                        p.glow.at_on(x, z, kerb.yaw(s) + PI, WALK_Y, ground);
                        streetlight(&mut p.props, &mut p.glow);
                        let [px, pz] = on(s, -0.6);
                        pool(&mut p.pools, px, pz, 4.2, ground);
                    }
                }
                s += 7.0;
                k += 1;
            }
        } else {
            let (mut s, mut run) = (12.0, 0i64);
            while s < kerb.length - 12.0 {
                run = if empty(s) && kerb.open(s) { run + 1 } else { 0 };
                if run >= 40
                    && hash(s, (r * 7) as f64 + side as f64, 81.0) <= 0.6
                    && self.verge_bench(
                        &kerb,
                        r,
                        s - 20.0,
                        -1.3,
                        focus,
                        &mut chunks,
                        &mut used,
                        &mut touched,
                        &mut cells,
                        ground,
                    )
                {
                    run = -40;
                }
                s += 1.0;
            }
        }
        if let Some((shelter, sign)) = rank {
            out.rank = Some(RankKerb {
                shelter,
                sign,
                others: used
                    .iter()
                    .copied()
                    .filter(|&s| Some(s) != sign && (s - shelter).abs() < RANK_SPAN)
                    .collect(),
            });
        }
        out.touched = touched;
        out.cells = cells;
        for (id, mut parts) in chunks {
            parts.drape(ground);
            let sig = parts.signature();
            out.chunks.push((id, parts, sig));
        }
        out
    }

    /// A bench with a view on the verge at `s`, `d` in from the sidewalk's edge, if there's room (`planKerb`'s `bench`).
    #[allow(clippy::too_many_arguments)]
    fn verge_bench(
        &self,
        kerb: &Kerb,
        r: usize,
        s: f64,
        d: f64,
        focus: f64,
        chunks: &mut Vec<(i64, Parts)>,
        used: &mut Vec<f64>,
        touched: &mut HashSet<i64>,
        cells: &mut Vec<Rect>,
        ground: Option<&dyn Fn(f64, f64) -> f64>,
    ) -> bool {
        let [x, z] = kerb.at(s, d);
        let on_verge = x > 1.0
            && z > 1.0
            && x < self.world.width - 1.0
            && z < self.d - 1.0
            && !self.index.on_road(x, z, 0.4, Some(r))
            && self.free(
                &Rect {
                    x: x - 1.0,
                    z: z - 1.0,
                    w: 2.0,
                    d: 2.0,
                },
                0.2,
                focus,
                Some(touched),
                Some(cells),
            );
        if !on_verge {
            return false;
        }
        used.push(s);
        let id = key_of(chunk_at(x, z));
        let i = match chunks.iter().position(|(k, _)| *k == id) {
            Some(i) => i,
            None => {
                chunks.push((id, Parts::new()));
                chunks.len() - 1
            }
        };
        let p = &mut chunks[i].1;
        p.put(
            self.options.has,
            ground,
            prop::BENCH,
            x,
            z,
            kerb.yaw(s) + PI,
            1.0,
            1.0,
            0.0,
        );
        blob(
            &mut p.shadows,
            x,
            z,
            0.95,
            0.3,
            kerb.yaw(s),
            0.35,
            WALK_Y + 0.004,
        );
        true
    }

    /// The world's fences in chunk `id` with lot `focus` in view (see the TS's `fenceKey`).
    fn fence_key(&self, id: f64, focus: f64) -> Option<FenceKey> {
        let all = self
            .fences_by_chunk
            .iter()
            .find(|(k, _)| *k == key_of(id))
            .map(|(_, l)| l)?;
        let f_ = if self.mode == Mode::Game {
            self.by_id.get(&key_of(focus)).map(|&i| &self.plots[i].info)
        } else {
            None
        };
        let on_lot = |f: &FenceEdge| {
            f_.is_some_and(|p| {
                f.x >= p.x
                    && f.z >= p.z
                    && f.x + if f.axis == Axis::H { 1.0 } else { 0.0 } <= p.x + p.w
                    && f.z + if f.axis == Axis::V { 1.0 } else { 0.0 } <= p.z + p.d
            })
        };
        let list: Vec<FenceEdge> = all
            .iter()
            .filter(|f| !on_lot(f) && (self.mode == Mode::Town || f.kind != FenceKind::Gate))
            .cloned()
            .collect();
        if list.is_empty() {
            return None;
        }
        let (cx, cz) = chunk_coords(id);
        let mut round: Vec<FenceEdge> = Vec::new();
        for dz in -1..=1 {
            for dx in -1..=1 {
                let c = key_of(chunk_id(cx + dx as f64, cz + dz as f64));
                if let Some((_, l)) = self.fences_by_chunk.iter().find(|(k, _)| *k == c) {
                    round.extend(l.iter().cloned());
                }
            }
        }
        let edge_h = |h: i32, f: &FenceEdge| {
            mix(
                mix(
                    mix(h, f.x * 2.0 + if f.axis == Axis::H { 1.0 } else { 0.0 }),
                    f.z,
                ),
                f.style.unwrap_or(0.0) * 2.0 + if f.kind == FenceKind::Gate { 1.0 } else { 0.0 },
            )
        };
        let mut h = list.iter().fold(0, edge_h);
        h = round.iter().fold(mix(h, round.len() as f64), edge_h);
        Some(FenceKey {
            id,
            list,
            round,
            hash: h,
        })
    }

    fn fence_out(&mut self, k: &FenceKey) -> &Parts {
        let id = key_of(k.id);
        if !matches!(self.fence_units.get(&id), Some((h, _)) if *h == k.hash) {
            let mut parts = Parts::new();
            let post_here = |x: f64, z: f64| self.post_owner.get(&corner(x, z)) == Some(&id);
            let wall_at = |x: f64, z: f64| has_corner(&self.wall_corner_set, x, z);
            let ground_fn = self
                .levels
                .as_ref()
                .map(|lv| move |x: f64, z: f64| lv.at(x, z));
            let ground = ground_fn.as_ref().map(|g| g as &dyn Fn(f64, f64) -> f64);
            let Parts { props, plants, .. } = &mut parts;
            write_fences(
                props,
                &k.list,
                self.options.fence_styles,
                FenceOut {
                    gates: None,
                    hedges: Some(&mut plants[HEDGE]),
                    hedge_boxes: false,
                    posts_from: Some(&k.round),
                    post_here: Some(&post_here),
                    wall_at: Some(&wall_at),
                    ground,
                },
            );
            self.fence_units.insert(id, (k.hash, parts));
        }
        &self.fence_units[&id].1
    }

    /// The street's own by chunk, planned once (see the TS's `staticParts`).
    fn static_parts(&mut self) -> &Vec<(i64, StaticPart)> {
        if self.statics.is_none() {
            let s = self.plan_statics();
            self.statics = Some(s);
        }
        self.statics.as_ref().unwrap()
    }

    fn plan_statics(&self) -> Vec<(i64, StaticPart)> {
        let mut out: Vec<(i64, StaticPart)> = Vec::new();
        fn at(out: &mut Vec<(i64, StaticPart)>, x: f64, z: f64) -> &mut StaticPart {
            let id = key_of(chunk_at(x, z));
            let i = match out.iter().position(|(k, _)| *k == id) {
                Some(i) => i,
                None => {
                    out.push((id, StaticPart::default()));
                    out.len() - 1
                }
            };
            &mut out[i].1
        }
        let base = self.base;
        let has = self.options.has;
        let inner: Option<(&dyn RoadLevels, &[RoadPlan])> = match (&self.levels, &self.deck) {
            (Some(l), _) => Some((
                l as &dyn RoadLevels,
                self.world
                    .meta
                    .as_ref()
                    .and_then(|m| m.roads.as_deref())
                    .unwrap_or(&[]),
            )),
            (None, Some(d)) => Some((d as &dyn RoadLevels, &base.all[..])),
            _ => None,
        };
        let walk_levels = rebase(inner, &base.walk, &base.walk_at);
        let surf_levels = rebase(inner, &base.surfaced, &base.surfaced_at);
        let trail_levels = rebase(inner, &base.trail, &base.trail_at);
        let road_levels = rebase(inner, &base.roads, &base.roads_at);
        // Sidewalks, kerbs, the junctions' pads, corners and markings, each piece in the chunk its middle is in.
        let mut into = RoadMeshes::new();
        into.walk = Geo::routing();
        into.shadows = Geo::routing();
        into.shadows.color("#000000", 1.0);
        if self.options.ground {
            into.median = Some(Geo::routing());
        }
        let m = road_meshes(
            &base.walk,
            None,
            0.0,
            into,
            MeshParts::Sidewalks,
            &self.junctions,
            None,
            lv(&walk_levels),
        );
        for p in m.walk.routed.iter().flatten() {
            let (x, z) = p.middle();
            let target = at(&mut out, x, z);
            if p.n[1].abs() >= UPRIGHT {
                p.replay(&mut target.parts.walk);
            } else {
                upright(p, &mut target.parts.props.geo);
            }
        }
        route(m.shadows.routed.as_deref(), &mut out, &mut |s| {
            &mut s.parts.shadows
        });
        if let Some(md) = &m.median {
            route(md.routed.as_deref(), &mut out, &mut |s| &mut s.median);
        }
        if self.options.ground {
            let mut into = RoadMeshes::new();
            into.surface = Geo::routing();
            into.marks = Some(Geo::routing());
            let surfaced = &base.surfaced;
            let worn = |ri: usize| carriageway(&surfaced[ri]) / 2.0;
            let m = road_meshes(
                surfaced,
                None,
                0.0,
                into,
                MeshParts::Surface,
                &self.junctions,
                Some(&worn),
                lv(&surf_levels),
            );
            route(m.surface.routed.as_deref(), &mut out, &mut |s| &mut s.road);
            route(
                m.marks.as_ref().and_then(|g| g.routed.as_deref()),
                &mut out,
                &mut |s| &mut s.marks,
            );
            let mut into = RoadMeshes::new();
            into.surface = Geo::routing();
            let m = road_meshes(
                &base.trail,
                None,
                0.0,
                into,
                MeshParts::Surface,
                &[],
                None,
                lv(&trail_levels),
            );
            route(m.surface.routed.as_deref(), &mut out, &mut |s| &mut s.trail);
        }
        // A fountain in the middle of every roundabout, flowers round it.
        for road in &base.roads {
            if road.island.as_deref() != Some("fountain") {
                continue;
            }
            let [cx, cz] = centroid(&road.points);
            let y = match (&self.levels, &road_levels) {
                (Some(_), Some(l)) => l.road(road, 0.0),
                _ => 0.0,
            };
            let p = &mut at(&mut out, cx, cz).parts;
            p.put(
                has,
                None,
                prop::FOUNTAIN,
                cx,
                cz,
                hash(cx, cz, 90.0) * 6.28,
                0.85,
                0.85,
                y,
            );
            for k in 0..10 {
                let a = (k as f64 / 10.0) * PI * 2.0;
                let flower = Inst::new(
                    cx + client_base::pmath::cos(a) * 2.6,
                    cz + client_base::pmath::sin(a) * 2.6,
                    0.9 + hash(cx, k as f64, 91.0) * 0.3,
                    0.85 + hash(cz, k as f64, 92.0) * 0.3,
                    a,
                );
                p.plants[FLOWERS].push(flower.lifted(y));
            }
        }
        // Trees down the middle of each avenue's median, none near its junctions.
        for road in &base.roads {
            if kind_info(road.kind).median == 0.0 || road.points.len() < 2 {
                continue;
            }
            let ls = lengths(&road.points);
            let total = ls[ls.len() - 1];
            let cut = junction_stretches(road, &self.junctions, Some(&ls));
            let mut s = MEDIAN_TREE_EVERY / 2.0;
            while s < total - 2.0 {
                if !cut
                    .iter()
                    .any(|[a, b]| s > a - MEDIAN_TREE_CLEAR && s < b + MEDIAN_TREE_CLEAR)
                {
                    let p = point_at(&road.points, s, &ls).p;
                    let scale = 0.62 + hash(p[0], p[1], 131.0) * 0.12;
                    let y = road_levels.as_ref().map_or(0.0, |l| l.road(road, s)) + WALK_Y;
                    at(&mut out, p[0], p[1]).parts.put(
                        has,
                        None,
                        MEDIAN_TREE,
                        p[0],
                        p[1],
                        hash(p[0], p[1], 132.0) * 6.28,
                        scale,
                        scale,
                        y,
                    );
                }
                s += MEDIAN_TREE_EVERY;
            }
        }
        // The concrete barrier between a motorway's two carriageways, at their height.
        let all = &base.surfaced;
        let sl = lv(&surf_levels);
        for pr in all_barriers(all) {
            for run in &pr.runs {
                let mut g = Geo::routing();
                barrier(
                    &mut g,
                    run,
                    &|q| {
                        sl.map_or(0.0, |l| {
                            (l.road(&all[pr.a], q.sa) + l.road(&all[pr.b], q.sb)) / 2.0
                        }) + ROAD_Y
                    },
                    false,
                );
                route(g.routed.as_deref(), &mut out, &mut |s| {
                    &mut s.parts.props.geo
                });
            }
        }
        for spot in sign_spots(all, sl) {
            at(&mut out, spot.x, spot.z).parts.put(
                has,
                None,
                MOTORWAY_SIGN,
                spot.x,
                spot.z,
                spot.yaw,
                1.0,
                1.0,
                spot.y,
            );
        }
        // Bridges and causeways, overpasses, a solid ramp's walls.
        let pairs = motorway_pairs(all);
        struct Into<'o>(&'o mut Vec<(i64, StaticPart)>);
        impl PainterAt for Into<'_> {
            fn painter(&mut self, x: f64, z: f64) -> &mut Painter {
                let id = key_of(chunk_at(x, z));
                let i = match self.0.iter().position(|(k, _)| *k == id) {
                    Some(i) => i,
                    None => {
                        self.0.push((id, StaticPart::default()));
                        self.0.len() - 1
                    }
                };
                &mut self.0[i].1.parts.props
            }
        }
        for (ri, road) in all.iter().enumerate() {
            let concrete = is_separated(road.kind);
            let pair = pairs.get(&ri);
            let deck_fn = |s0: f64| move |u: f64| sl.map_or(0.0, |l| l.road(road, s0 + u));
            let bed = |x: f64, z: f64| {
                self.levels
                    .as_ref()
                    .map_or(0.0, |l| l.surface.land_at(x, z))
            };
            let under = |x: f64, z: f64| self.levels.as_ref().map_or(0.0, |l| l.ground_under(x, z));
            let stops_from = |s0: f64, s1: f64| -> Vec<f64> {
                level_stops(road)
                    .into_iter()
                    .filter(|&s| s > s0 && s < s0 + 1e9)
                    .map(|s| s - s0)
                    .filter(|&u| u < s1 - s0)
                    .collect()
            };
            let deck = |out: &mut Vec<(i64, StaticPart)>, s0: f64, s1: f64, solid: bool| {
                let clear: Vec<[f64; 2]> = road
                    .crosses
                    .iter()
                    .flatten()
                    .filter_map(|c| {
                        let half =
                            ((all.get(c.road as usize).map_or(7.0, |r| r.width)) / 2.0 + 2.0) * 1.6;
                        (c.s > s0 && c.s < s1).then_some([c.s - s0 - half, c.s - s0 + half])
                    })
                    .collect();
                let d = deck_fn(s0);
                let h = sl.map(|_| DeckHeights {
                    deck: &d,
                    ground: &under,
                    stops: stops_from(s0, s1),
                });
                overpass(
                    &stretch_of(road, s0, s1),
                    road.width,
                    &mut Into(out),
                    h.as_ref(),
                    &OverpassOptions {
                        inner: pair.map(|p| p.side as f64),
                        inner_apron: pair.map(|p| p.verge / 2.0),
                        solid,
                        clear,
                    },
                );
            };
            for [s0, s1] in bridge_spans(road) {
                if concrete {
                    deck(&mut out, s0, s1, false);
                } else {
                    let d = deck_fn(s0);
                    let h = sl.map(|_| DeckHeights {
                        deck: &d,
                        ground: &bed,
                        stops: stops_from(s0, s1),
                    });
                    bridge(
                        &stretch_of(road, s0, s1),
                        road.width,
                        &mut Into(&mut out),
                        h.as_ref(),
                    );
                }
            }
            let raised = raised_spans(road);
            for &[s0, s1] in &raised {
                deck(&mut out, s0, s1, false);
            }
            if self.levels.is_none() {
                if let Some(l) = sl {
                    let mut cut = raised.clone();
                    cut.extend(bridge_spans(road));
                    for [s0, s1] in without(&lifted_stretches(road, l), &cut, 0.0) {
                        deck(&mut out, s0, s1, true);
                    }
                }
            }
        }
        out
    }

    /// The world's own cars, parked, in the menus' town, by chunk.
    fn car_parts(&mut self) -> &Vec<(i64, Parts)> {
        if self.cars.is_none() {
            let mut out: Vec<(i64, Parts)> = Vec::new();
            if let (Some(cars), Mode::Town) = (&self.world.cars, self.mode) {
                for c in cars {
                    let id = key_of(chunk_at(c.x, c.z));
                    let i = match out.iter().position(|(k, _)| *k == id) {
                        Some(i) => i,
                        None => {
                            out.push((id, Parts::new()));
                            out.len() - 1
                        }
                    };
                    let y = self.levels.as_ref().map_or(0.0, |l| l.at(c.x, c.z));
                    parked(
                        &mut out[i].1,
                        c.x,
                        c.z,
                        c.yaw,
                        &CARS[c.body as usize % CARS.len()],
                        CAR_PAINT[c.paint as usize % CAR_PAINT.len()],
                        y,
                        car_age(c.age),
                    );
                }
            }
            self.cars = Some(out);
        }
        self.cars.as_ref().unwrap()
    }

    /// A hash of the street's own in chunk `id`, or None if it has none.
    fn static_sig(&mut self, id: f64) -> Option<u32> {
        let k = key_of(id);
        let sig = match self.static_sigs.get(&k) {
            Some(s) => *s,
            None => {
                let sig = self
                    .static_parts()
                    .iter()
                    .find(|(c, _)| *c == k)
                    .map(|(_, st)| {
                        let mut sig = hash_numbers(st.parts.walk.pos(), st.parts.signature());
                        for geo in [&st.road, &st.trail, &st.marks, &st.median] {
                            sig = hash_numbers(geo.pos(), sig);
                        }
                        sig
                    });
                self.static_sigs.insert(k, sig);
                sig
            }
        };
        let cars = self
            .car_parts()
            .iter()
            .find(|(c, _)| *c == k)
            .map(|(_, p)| p.signature());
        match cars {
            Some(c) => Some(c ^ sig.unwrap_or(0x5bd1e995)),
            None => sig,
        }
    }

    /// Chunk `id` far off: its houses as boxes with their roofs, the focus lot's left out, with what it was made from.
    pub fn far_chunk(&mut self, id: f64, focus: f64) -> Option<(String, &Geo)> {
        let list = self.plots_in(id);
        let moved = self.surface().map_or(0, |s| s.version(id));
        let here = if list.iter().any(|&i| self.plots[i].info.id == focus) {
            focus
        } else {
            NO_FOCUS
        };
        let k = key_of(id);
        let fresh = !matches!(self.far_memo.get(&k), Some((v, m, f, _)) if *v == self.version && *m == moved && *f == here);
        if fresh {
            let far = self.far_of(id, &list, here);
            self.far_memo.insert(k, (self.version, moved, here, far));
        }
        self.far_memo[&k]
            .3
            .as_ref()
            .map(|(key, geo)| (key.clone(), geo))
    }

    fn far_of(&mut self, id: f64, list: &[usize], focus: f64) -> Option<(String, Geo)> {
        let houses: Vec<usize> = list
            .iter()
            .copied()
            .filter(|&i| {
                let l = &self.plots[i];
                l.info.house.is_some()
                    && l.info.id != focus
                    && (l.base == Kind::House || l.base == Kind::Shop)
            })
            .collect();
        if houses.is_empty() {
            return None;
        }
        let plots: Vec<FarPlot> = houses
            .iter()
            .map(|&i| self.far_plot(&self.plots[i]))
            .collect();
        let mut key = format!("{id}|");
        for (n, &i) in houses.iter().enumerate() {
            let l = &self.plots[i];
            let dress = self
                .dresses
                .iter()
                .find(|(p, _)| *p == l.info.id)
                .map(|(_, d)| format!(":{}", hd(d)))
                .unwrap_or_default();
            key.push_str(&format!(
                "{}{}:{:?}{dress}",
                if n > 0 { ";" } else { "" },
                l.info.id,
                plots[n]
            ));
        }
        if let Some(s) = self.surface() {
            key.push_str(&format!("|v{}", s.version(id)));
        }
        let k = key_of(id);
        if let Some((ck, cg)) = self.far.get(&k) {
            if *ck == key {
                return Some((ck.clone(), cg.clone()));
            }
        }
        let mut geo = Geo::new();
        for (n, &i) in houses.iter().enumerate() {
            let l = &self.plots[i];
            if let Some((_, dress)) = self.dresses.iter().find(|(p, _)| *p == l.info.id) {
                far_building(&mut geo, &self.lot_building(l, dress));
                continue;
            }
            let dy = self.pad_of(l);
            if dy != 0.0 {
                let mut into = Geo::new();
                self.planner.far_house(&mut into, &plots[n]);
                geo.merge(&into, dy);
            } else {
                self.planner.far_house(&mut geo, &plots[n]);
            }
        }
        self.far.insert(k, (key.clone(), geo.clone()));
        Some((key, geo))
    }

    /// Every lot's house the far LOD draws, with its chunk, pad and far plot.
    pub fn town_houses(
        &mut self,
        focus: f64,
    ) -> Vec<(f64, PlotInfo, f64, FarPlot, Option<LotDress>)> {
        let by = self.plots_by_chunk().to_vec();
        let mut out = Vec::new();
        for (chunk, list) in by {
            for i in list {
                let l = &self.plots[i];
                if l.info.house.is_none()
                    || l.info.id == focus
                    || (l.base != Kind::House && l.base != Kind::Shop)
                {
                    continue;
                }
                let dress = self
                    .dresses
                    .iter()
                    .find(|(p, _)| *p == l.info.id)
                    .map(|(_, d)| d.clone());
                out.push((
                    chunk as f64,
                    l.info.clone(),
                    self.pad_of(l),
                    self.far_plot(l),
                    dress,
                ));
            }
        }
        out
    }

    fn far_plot(&self, l: &PlotLayout) -> FarPlot {
        let garage = if l.base == Kind::House && !self.dresses.iter().any(|(p, _)| *p == l.info.id)
        {
            self.garages.get(&key_of(l.info.id)).copied().flatten()
        } else {
            None
        };
        FarPlot {
            x: l.info.x,
            z: l.info.z,
            house: l.info.house.unwrap(),
            roof: l.info.roof,
            storeys: l.info.storeys,
            cover: Some(self.cover_of(l)),
            boxes: Some(self.boxes_of(l)),
            garage,
        }
    }

    fn boxes_of(&self, l: &PlotLayout) -> Vec<Vec<WallBox>> {
        self.planner.storey_boxes(
            &self.world.rooms,
            self.world.width,
            &layout_of(self.world),
            l.info.house.unwrap(),
            l.info.storeys.unwrap_or(1.0),
        )
    }

    fn cover_of(&self, l: &PlotLayout) -> f64 {
        l.info.house.map_or(0.0, |h| {
            self.planner.exterior_cover(
                &self.world.walls,
                &layout_of(self.world),
                h,
                l.info.storeys.unwrap_or(1.0),
            )
        })
    }

    /// The named places' lots' looks as a key.
    pub fn dress_key(&self) -> &str {
        &self.dresses_key
    }

    /// How many times the land under the town has moved its roads or pads.
    pub fn surface_moves(&self) -> u32 {
        self.surface().map_or(0, |s| s.moves())
    }

    /// What chunk `id` is planned from with lot `focus` in view, without planning it.
    pub fn chunk_key(&mut self, id: f64, focus: f64) -> String {
        let memo = (key_of(id), key_of(focus));
        let moved = self.surface().map_or(0, |s| s.version(id));
        if let Some((v, m, k)) = self.keys.get(&memo) {
            if *v == self.version && *m == moved {
                return k.clone();
            }
        }
        let g = self.gather(id, focus);
        let key = g.key.clone();
        self.keys.insert(memo, (self.version, moved, key.clone()));
        self.gathered = Some((memo, self.version, g));
        key
    }

    fn gather(&mut self, id: f64, focus: f64) -> Gathered {
        let mut keys: Vec<String> = Vec::new();
        let mut plots = Vec::new();
        for li in self.plots_in(id) {
            let k = self.plot_key(li, focus);
            keys.push(format!("p{}:{}", k.key, k.hash));
            plots.push(k);
        }
        let mut kerbs = Vec::new();
        let rows: Vec<RowKey> = self.rows.iter().map(|(k, _)| *k).collect();
        for r in rows {
            let variant = self.kerb_variant(r, focus);
            let out = &self.kerb_units[&(r, key_of(variant))].1;
            let Some((_, _, sig)) = out.chunks.iter().find(|(c, ..)| *c == key_of(id)) else {
                continue;
            };
            keys.push(format!("k{sig}"));
            kerbs.push((r, variant));
        }
        let fence = self.fence_key(id, focus);
        if let Some(f) = &fence {
            keys.push(format!("e{id}:{}", f.hash));
        }
        if let Some(own) = self.static_sig(id) {
            keys.push(format!("s{own}"));
        }
        let paved = self.ground_tiles.key(
            self.world,
            id,
            if focus >= 0.0 {
                Some(focus as usize)
            } else {
                None
            },
            self.options.ground,
        );
        if !paved.is_empty() {
            keys.push(format!("g{paved}"));
        }
        let mut layers = Vec::new();
        if self.options.ground {
            let f_ = if self.mode == Mode::Game {
                self.by_id
                    .get(&key_of(focus))
                    .map(|&i| self.plots[i].info.clone())
            } else {
                None
            };
            let on_lot = |r: &PathRect| {
                f_.as_ref().is_some_and(|f| {
                    r.x >= f.x && r.z >= f.z && r.x + r.w <= f.x + f.w && r.z + r.d <= f.z + f.d
                })
            };
            let mine =
                |r: &PathRect| chunk_at(r.x + r.w / 2.0, r.z + r.d / 2.0) == id && !on_lot(r);
            for (name, all, material, y) in self.ground_rects().to_vec() {
                let list: Vec<PathRect> = all.into_iter().filter(|r| mine(r)).collect();
                if list.is_empty() {
                    continue;
                }
                let nums: Vec<f64> = list.iter().flat_map(|r| [r.x, r.z, r.w, r.d]).collect();
                keys.push(format!(
                    "{name}:{}:{}",
                    list.len(),
                    hash_numbers(&nums, FNV_OFFSET)
                ));
                layers.push((name, list, material, y));
            }
        }
        let moved = self
            .surface()
            .map_or(String::new(), |s| format!("|h{}", s.chunk_sig(id)));
        Gathered {
            key: format!("{id}|{}{moved}|{}", self.options.lived, keys.join(";")),
            plots,
            kerbs,
            fence,
            layers,
        }
    }

    /// The ground layers of chunk `id` (the game's): the road, trails, markings, medians, then garden paths and fields.
    fn ground_of(
        &mut self,
        id: f64,
        layers: &[(String, Vec<PathRect>, &'static str, f64)],
    ) -> Vec<super::GroundLayer> {
        let mut out = Vec::new();
        if !self.options.ground {
            return out;
        }
        let k = key_of(id);
        let st = self
            .static_parts()
            .iter()
            .find(|(c, _)| *c == k)
            .map(|(_, s)| {
                (
                    s.road.clone(),
                    s.trail.clone(),
                    s.marks.clone(),
                    s.median.clone(),
                )
            });
        let layer =
            |name: &str, material: &str, geo: Geo, paint: bool, toned: bool| super::GroundLayer {
                name: name.into(),
                material: material.into(),
                geo,
                paint,
                toned,
            };
        if let Some((road, trail, marks, median)) = st {
            if !road.empty() {
                out.push(layer("streets", "material.road", road, false, true));
            }
            if !trail.empty() {
                out.push(layer("trails", "material.path", trail, false, true));
            }
            if !marks.empty() {
                out.push(layer("roadMarks", "paint", marks, true, false));
            }
            if !median.empty() {
                out.push(layer("medians", MEDIAN_MATERIAL, median, false, true));
            }
        }
        out.extend(self.rect_layers(layers, false));
        out
    }

    /// Ground layers of garden paths and fields (`ground_rects`' lists), laid on the ground as drawn (`flat`: at their
    /// heights alone).
    fn rect_layers(
        &self,
        layers: &[(String, Vec<PathRect>, &'static str, f64)],
        flat: bool,
    ) -> Vec<super::GroundLayer> {
        let mut out = Vec::new();
        let terrain = self.terrain_now().filter(|_| !flat);
        let surface = self.surface().filter(|_| !flat);
        let laid_on = match (surface, &terrain) {
            (Some(s), Some(t)) => Some(PathGroundOf {
                surface: s,
                terrain: t,
            }),
            _ => None,
        };
        for (name, list, material, y) in layers {
            let mut geo = Geo::new();
            let toned = is_paths(name, "");
            if toned {
                paved_rects(
                    &mut geo,
                    list,
                    &self.paths,
                    *y,
                    laid_on.as_ref().map(|g| g as &dyn PathGround),
                );
            } else {
                for r in list {
                    geo.poly(
                        &[
                            [r.x, *y, r.z],
                            [r.x + r.w, *y, r.z],
                            [r.x + r.w, *y, r.z + r.d],
                            [r.x, *y, r.z + r.d],
                        ],
                        [0.0, 1.0, 0.0],
                        Some(&[[0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0]]),
                        None,
                        None,
                    );
                }
                if let Some(lv) = self.levels.as_ref().filter(|_| !flat) {
                    geo.drape(&|x, z| lv.at(x, z));
                }
            }
            out.push(super::GroundLayer {
                name: name.clone(),
                material: (*material).into(),
                geo,
                paint: false,
                toned,
            });
        }
        out
    }

    /// The viewed lot's own ground in its chunk (the game's): its garden paths and fields and the town's paving on it (a
    /// place's court, a yard), which the street leaves to the lot (the TS's lot draws them, `buildStreets`).
    fn lot_ground(&mut self, id: f64, focus: f64, flat: bool) -> Vec<super::GroundLayer> {
        if !self.options.ground
            || self.mode != Mode::Game
            || self
                .focus_chunk(focus)
                .is_none_or(|c| key_of(c) != key_of(id))
        {
            return Vec::new();
        }
        let Some(f) = self
            .by_id
            .get(&key_of(focus))
            .map(|&i| self.plots[i].info.clone())
        else {
            return Vec::new();
        };
        let on_lot = |r: &PathRect| {
            r.x >= f.x && r.z >= f.z && r.x + r.w <= f.x + f.w && r.z + r.d <= f.z + f.d
        };
        let layers: Vec<_> = self
            .ground_rects()
            .iter()
            .map(|(n, all, m, y)| {
                (
                    n.clone(),
                    all.iter()
                        .filter(|r| on_lot(r))
                        .cloned()
                        .collect::<Vec<_>>(),
                    *m,
                    *y,
                )
            })
            .filter(|(_, l, ..)| !l.is_empty())
            .collect();
        let mut out = self.rect_layers(&layers, flat);
        let lot = self.world.plots.get(focus as usize).map(|l| PavingRect {
            x: l.x,
            z: l.z,
            w: l.w,
            d: l.d,
        });
        if lot.is_some() {
            let terrain = self.terrain_now().filter(|_| !flat);
            out.extend(paving_layers(
                self.world,
                self.ground_tiles.paving,
                lot,
                &LayerOptions {
                    terrain: terrain.as_deref(),
                    tiles_only: true,
                    ..LayerOptions::default()
                },
            ));
        }
        out
    }

    /// The ground as the ground tiles draw it, for the surface as it is now (`Terrain`, made once a move).
    fn terrain_now(&self) -> Option<std::cell::Ref<'_, Terrain>> {
        let s = self.surface()?;
        let stale = !matches!(&*self.terrain.borrow(), Some((m, _)) if *m == s.moves());
        if stale {
            *self.terrain.borrow_mut() = Some((s.moves(), Terrain::of(s, self.world.plots.len())));
        }
        Some(std::cell::Ref::map(self.terrain.borrow(), |t| {
            &t.as_ref().unwrap().1
        }))
    }

    /// Plans chunk `id` with lot `focus` in view (`NO_FOCUS`: none; in the menus' town the player's lot is the focus).
    pub fn chunk(&mut self, id: f64, focus: f64) -> ChunkPlan {
        let memo = (key_of(id), key_of(focus));
        let g = match self.gathered.take() {
            Some((m, v, g)) if m == memo && v == self.version => g,
            _ => self.gather(id, focus),
        };
        let ground = self.ground_of(id, &g.layers);
        let lot_ground = self.lot_ground(id, focus, false);
        let mut menus_ground = if self.options.ground {
            self.rect_layers(&g.layers, true)
        } else {
            Vec::new()
        };
        menus_ground.extend((ground.iter()).filter(|l| l.name == "trails").map(|l| {
            super::GroundLayer {
                name: l.name.clone(),
                material: "material.road".into(),
                geo: l.geo.clone(),
                paint: false,
                toned: true,
            }
        }));
        let menus_lot_ground = self.lot_ground(id, focus, true);
        let mut plan = ChunkPlan {
            id,
            key: g.key.clone(),
            silhouettes: SilhouettePlan {
                parts: Vec::new(),
                homes: Vec::new(),
                lamps: Vec::new(),
            },
            specs: Vec::new(),
            walk: Geo::new(),
            props: Geo::new(),
            glow: Geo::new(),
            pools: Geo::new(),
            shadows: Geo::new(),
            lot: None,
            batches: FOLIAGE
                .iter()
                .map(|k| (k.to_string(), Vec::new()))
                .collect(),
            ground,
            lot_ground,
            menus_ground: Vec::new(),
            menus_lot_ground,
            buildings: Vec::new(),
        };
        let k = key_of(id);
        if let Some((_, st)) = self.static_parts().iter().find(|(c, _)| *c == k) {
            merge_parts(&mut plan, &st.parts, 0.0);
        }
        if let Some((_, cars)) = self.car_parts().iter().find(|(c, _)| *c == k) {
            merge_parts(&mut plan, cars, 0.0);
        }
        for pk in &g.plots {
            self.plot_out(pk);
        }
        for pk in &g.plots {
            let dy = self.pad_of(&self.plots[pk.l]);
            let p = &self.plot_units[&pk.id].1;
            if let Some(spec) = &p.spec {
                plan.specs.push(spec.clone());
            }
            if let Some(s) = &p.silhouettes {
                merge_silhouettes(&mut plan.silhouettes, s, dy);
            }
            if let Some(d) = &p.dressed {
                merge_silhouettes(
                    &mut plan.silhouettes,
                    &SilhouettePlan {
                        parts: d.parts.clone(),
                        homes: Vec::new(),
                        lamps: Vec::new(),
                    },
                    0.0,
                );
                plan.buildings.push((d.t.clone(), d.panes.clone()));
            }
            if let Some(lot) = &p.lot {
                plan.lot = Some(lot.clone());
            }
            merge_parts(&mut plan, &p.parts, dy);
        }
        for (rk, variant) in &g.kerbs {
            let unit = &self.kerb_units[&(*rk, key_of(*variant))].1;
            if let Some((_, parts, _)) = unit.chunks.iter().find(|(c, ..)| *c == k) {
                merge_parts(&mut plan, parts, 0.0);
            }
        }
        if let Some(f) = &g.fence {
            self.fence_out(f);
            merge_parts(&mut plan, &self.fence_units[&key_of(f.id)].1, 0.0);
        }
        let terrain = self.terrain_now();
        let adds = self.ground_tiles.plan(
            self.world,
            id,
            terrain.as_deref(),
            if focus >= 0.0 {
                Some(focus as usize)
            } else {
                None
            },
            self.options.ground,
        );
        drop(terrain);
        let focused = (focus >= 0.0).then_some(focus as usize);
        menus_ground.extend(
            (self.ground_tiles)
                .plan(self.world, id, None, focused, self.options.ground)
                .ground,
        );
        plan.menus_ground = menus_ground;
        if !adds.signs.is_empty() {
            let list = batch(&mut plan.batches, PARKING_SIGN);
            for s in adds.signs {
                let i = Inst::new(s[0], s[1], s[2], s[3], s[4]);
                list.push(if s.len() > 5 { i.with_y(s[5]) } else { i });
            }
        }
        plan.ground.extend(adds.ground);
        plan
    }
}

/// A grid corner's key (`x:z`).
fn corner(x: f64, z: f64) -> (i64, i64) {
    ((x * 2.0) as i64, (z * 2.0) as i64)
}
fn edge(axis: Axis, x: f64, z: f64) -> (u8, i64, i64) {
    (
        if axis == Axis::H { 0 } else { 1 },
        (x * 2.0) as i64,
        (z * 2.0) as i64,
    )
}

fn set_in<T: Clone>(list: &mut Vec<(String, T)>, key: &str, v: T) {
    match list.iter_mut().find(|(k, _)| k == key) {
        Some((_, x)) => *x = v,
        None => list.push((key.to_string(), v)),
    }
}

/// Polygons kept by a routing geometry into the chunk each one's middle is in (the TS's `RoutedGeo`).
fn route(
    list: Option<&[Routed]>,
    out: &mut Vec<(i64, StaticPart)>,
    target: &mut dyn FnMut(&mut StaticPart) -> &mut Geo,
) {
    for p in list.into_iter().flatten() {
        let (x, z) = p.middle();
        let id = key_of(chunk_at(x, z));
        let i = match out.iter().position(|(k, _)| *k == id) {
            Some(i) => i,
            None => {
                out.push((id, StaticPart::default()));
                out.len() - 1
            }
        };
        p.replay(target(&mut out[i].1));
    }
}

/// A sidewalk's face that stands up, in the plain finish, in the colour the sidewalk's texture shows it in (`WalkGeo`).
fn upright(p: &Routed, g: &mut Geo) {
    let [r, gg, b, _] = p.rgba;
    let hex = format!(
        "#{:02x}{:02x}{:02x}",
        js::round(r * 255.0) as u32,
        js::round(gg * 255.0) as u32,
        js::round(b * 255.0) as u32
    );
    g.color(
        &as_drawn(&hex, SIDEWALK_MATERIAL, None),
        encode_finish(1.0, 0.0),
    );
    g.kind = crate::geometry::Cut::Keep;
    g.mask_a = crate::geometry::LOOK::All;
    g.mask_b = crate::geometry::LOOK::All;
    g.poly(
        &p.points,
        p.n,
        None,
        p.alphas.as_deref(),
        p.tints.as_deref(),
    );
}

/// A lot's place (its rectangle), as chunk keys name it.
fn place_of(p: &PlotInfo) -> String {
    format!("{},{},{},{}", p.x, p.z, p.w, p.d)
}

/// Merges a part into a chunk being assembled, `dy` m higher.
fn merge_parts(into: &mut ChunkPlan, p: &Parts, dy: f64) {
    into.props.merge(&p.props.geo, dy);
    into.glow.merge(&p.glow.geo, dy);
    into.pools.merge(&p.pools, dy);
    into.shadows.merge(&p.shadows, dy);
    into.walk.merge(&p.walk, dy);
    for (k, list) in p.plants.iter().enumerate() {
        if list.is_empty() {
            continue;
        }
        let to = batch(&mut into.batches, FOLIAGE[k]);
        to.extend(list.iter().map(|i| i.lifted(dy)));
    }
    for (k, items) in &p.things {
        let to = batch(&mut into.batches, k);
        to.extend(items.iter().map(|i| i.lifted(dy)));
    }
}

/// Silhouette parts merged by name, `dy` m higher.
fn merge_silhouettes(into: &mut SilhouettePlan<'static>, s: &SilhouettePlan<'static>, dy: f64) {
    for part in &s.parts {
        match into.parts.iter_mut().find(|p| p.name == part.name) {
            Some(same) => {
                same.geo.merge(&part.geo, dy);
            }
            None => {
                let mut geo = Geo::new();
                geo.merge(&part.geo, dy);
                into.parts.push(HousePart {
                    geo,
                    ..part.clone()
                });
            }
        }
    }
    for (spec, panes) in &s.homes {
        if dy != 0.0 {
            let mut g = Geo::new();
            g.merge(panes, dy);
            into.homes.push((spec.clone(), g));
        } else {
            into.homes.push((spec.clone(), panes.clone()));
        }
    }
    for l in &s.lamps {
        let mut l: Lamp = *l;
        l.0[1] += dy;
        into.lamps.push(l);
    }
}

/// A silhouettes plan with no borrow left in its specs (the viewed house's `walled` is used while it is planned).
fn unbind(p: SilhouettePlan<'_>) -> SilhouettePlan<'static> {
    SilhouettePlan {
        parts: p.parts,
        homes: p.homes.into_iter().map(|(s, g)| (unbound(s), g)).collect(),
        lamps: p.lamps,
    }
}

/// A spec with no borrow left (`walled` dropped).
fn unbound(s: SilhouetteSpec<'_>) -> SilhouetteSpec<'static> {
    SilhouetteSpec {
        x0: s.x0,
        z0: s.z0,
        x1: s.x1,
        z1: s.z1,
        lot: s.lot,
        home: s.home,
        dressing_only: s.dressing_only,
        front: s.front,
        door: s.door,
        porches: s.porches,
        pieces: s.pieces,
        walled: None,
        garage: s.garage,
        roof: s.roof,
        cover: s.cover,
        storeys: s.storeys,
        boxes: s.boxes,
        lived: s.lived,
    }
}

/// A striped awning along a shop front, over the windows and the door.
fn awning(l: &PlotLayout, parts: &mut Parts) {
    let h = l.house.unwrap();
    let front_wall = if l.front > 0.0 { h[3] + T } else { h[1] - T };
    let (x0, x1) = (h[0] + 0.5, h[2] - 0.5);
    let (a, b) = *pick(&AWNINGS, l.plot.x, l.plot.z, 76.0);
    let (tx, tz) = town_point(l.turned, (x0 + x1) / 2.0, front_wall);
    let props = &mut parts.props;
    props.at(
        tx,
        tz,
        town_yaw(l.turned, if l.front > 0.0 { 0.0 } else { PI }),
        0.0,
    );
    let half = (x1 - x0) / 2.0;
    let n = f64::max(2.0, js::round((x1 - x0) / 0.5)) as usize;
    for i in 0..n {
        let (u0, u1) = (
            -half + ((x1 - x0) * i as f64) / n as f64,
            -half + ((x1 - x0) * (i + 1) as f64) / n as f64,
        );
        props.paint(if i % 2 != 0 { b } else { a }, 0.85, 0.0);
        props.poly(
            &[
                [u0, 2.55, 0.0],
                [u1, 2.55, 0.0],
                [u1, 2.2, 0.95],
                [u0, 2.2, 0.95],
            ],
            [0.0, 0.94, 0.35],
        );
        props.poly(
            &[
                [u0, 2.04, 0.95],
                [u0, 2.2, 0.95],
                [u1, 2.2, 0.95],
                [u1, 2.04, 0.95],
            ],
            [0.0, 0.0, 1.0],
        );
        props.poly(
            &[
                [u0, 2.04, 0.95],
                [u1, 2.04, 0.95],
                [u1, 2.55, 0.0],
                [u0, 2.55, 0.0],
            ],
            [0.0, -0.94, -0.35],
        );
    }
    props.paint("#3A3D41", 0.5, 0.5);
    for u in [-half, half] {
        props.r#box(u - 0.02, 2.2, 0.0, u + 0.02, 2.24, 0.95, "");
    }
    let (bx, bz) = town_point(l.turned, (x0 + x1) / 2.0, front_wall + l.front * 0.6);
    blob(
        &mut parts.shadows,
        bx,
        bz,
        half,
        0.6,
        town_yaw(l.turned, 0.0),
        0.25,
        0.02,
    );
}

/// Lays the whole street out and writes it as one plan, with the viewed lot (`view`: x, z, w, d; the menus' town: None,
/// its player's lot `WorldMeta.home`) as the focus.
pub fn plan_street(
    planner: &HousePlanner,
    world: &WorldStructure,
    view: Option<[f64; 4]>,
    options: &StreetSource,
) -> StreetPlan {
    let base = StreetBase::new(world);
    let mode = if view.is_some() {
        Mode::Game
    } else {
        Mode::Town
    };
    let mut street = TownStreet::new(planner, world, &base, options, mode, None);
    let focus = match view {
        Some([x, z, w, d]) => {
            let v = Rect { x, z, w, d };
            world
                .plots
                .iter()
                .find(|p| overlaps(&rect_of(p), &v, -0.01))
                .map_or(NO_FOCUS, |p| p.id)
        }
        None => world
            .meta
            .as_ref()
            .and_then(|m| m.home)
            .flatten()
            .unwrap_or(NO_FOCUS),
    };
    let all: Vec<ChunkPlan> = street
        .chunk_ids()
        .into_iter()
        .map(|id| street.chunk(id, focus))
        .collect();
    merge_plans(all, &street)
}

/// Chunk plans as one street plan (the batches' order: the foliage first, then the rest as they come).
pub fn merge_plans(chunks: Vec<ChunkPlan>, street: &TownStreet) -> StreetPlan {
    let mut silhouettes = SilhouettePlan {
        parts: Vec::new(),
        homes: Vec::new(),
        lamps: Vec::new(),
    };
    let (mut walk, mut props, mut glow, mut pools, mut shadows) =
        (Geo::new(), Geo::new(), Geo::new(), Geo::new(), Geo::new());
    let mut batches: Batches = FOLIAGE
        .iter()
        .map(|k| (k.to_string(), Vec::new()))
        .collect();
    let mut lot = None;
    let mut specs = Vec::new();
    for c in chunks {
        merge_silhouettes(&mut silhouettes, &c.silhouettes, 0.0);
        specs.extend(c.specs);
        walk.merge(&c.walk, 0.0);
        props.merge(&c.props, 0.0);
        glow.merge(&c.glow, 0.0);
        pools.merge(&c.pools, 0.0);
        shadows.merge(&c.shadows, 0.0);
        if lot.is_none() {
            lot = c.lot;
        }
        for (k, items) in c.batches {
            batch(&mut batches, &k).extend(items);
        }
    }
    StreetPlan {
        silhouettes,
        specs,
        walk,
        props,
        glow,
        pools,
        shadows,
        lot,
        batches: batches
            .into_iter()
            .map(|(k, l)| {
                let c = casts_shadow(&k);
                (k, l, c)
            })
            .collect(),
        footprints: street.footprints.clone(),
        stand_ins: street.stand_ins.clone(),
    }
}

/// Every plot laid out (`PlotLayout`; a plot the town gives no street side is left out). `facing_of`: one plot's, given.
fn layout(
    world: &WorldStructure,
    streets: &[Rect],
    paths: &[PathRect],
    facing_of: Option<f64>,
) -> Vec<PlotLayout> {
    let mut out = Vec::new();
    for (i, info) in world.plots.iter().enumerate() {
        let mut facing = facing_of.or_else(|| {
            world
                .meta
                .as_ref()
                .and_then(|m| m.facing.as_ref())
                .and_then(|f| f.get(i))
                .copied()
        });
        if facing.is_none() {
            for st in streets {
                if info.x + info.w <= st.x || info.x >= st.x + st.w {
                    continue;
                }
                if (info.z + info.d - st.z).abs() < 0.05 {
                    facing = Some(2.0);
                } else if (info.z - (st.z + st.d)).abs() < 0.05 {
                    facing = Some(0.0);
                }
            }
        }
        let facing = match facing {
            Some(f) => f,
            // (A town with no street at all — a lone lot, the bench states' — faces -z: its share, the porch and the
            // dressing of the lot in view, is drawn for it as for any other. A town with streets leaves a plot none
            // of them gives a side to out, as before.)
            None if streets.is_empty() => 0.0,
            None => continue,
        };
        let turned = facing % 2.0 == 1.0;
        let lr = local_rect(turned, rect_of(info));
        let plot = PlotInfo {
            x: lr.x,
            z: lr.z,
            w: lr.w,
            d: lr.d,
            ..info.clone()
        };
        let front = if facing == 2.0 || facing == 1.0 {
            1.0
        } else {
            -1.0
        };
        let inside = |r: &PathRect| {
            r.x >= info.x - 0.01
                && r.x + r.w <= info.x + info.w + 0.01
                && r.z >= info.z - 0.01
                && r.z + r.d <= info.z + info.d + 0.01
        };
        let own: Vec<Rect> = paths
            .iter()
            .filter(|r| inside(r))
            .map(|r| {
                local_rect(
                    turned,
                    Rect {
                        x: r.x,
                        z: r.z,
                        w: r.w,
                        d: r.d,
                    },
                )
            })
            .collect();
        let path = own.iter().find(|r| r.w < DRIVEWAY_MIN_WIDTH).copied();
        let drive = own.iter().find(|r| r.w >= DRIVEWAY_MIN_WIDTH).copied();
        let house = info.house.map(|h| {
            local_rect(
                turned,
                Rect {
                    x: h[0],
                    z: h[1],
                    w: h[2] - h[0],
                    d: h[3] - h[1],
                },
            )
        });
        let base = if info.public {
            if info.house.is_some() {
                Kind::Shop
            } else {
                Kind::Park
            }
        } else if info.house.is_some() {
            Kind::House
        } else {
            Kind::Empty
        };
        out.push(PlotLayout {
            edge: if front > 0.0 { plot.z + plot.d } else { plot.z },
            plot,
            info: info.clone(),
            turned,
            kind: base,
            base,
            front,
            house: house.map(|h| [h.x, h.z, h.x + h.w, h.z + h.d]),
            door: path.map(|p| p.x + p.w / 2.0),
            path,
            drive,
        });
    }
    out
}

/// A garage at the inner end of the driveway, beside the house, when it fits clear of `blocked` (as laid out).
fn garage(l: &PlotLayout, blocked: &[Rect]) -> Option<crate::cars::Garage> {
    let (drive, house) = (l.drive?, l.house?);
    let b: Vec<Rect> = blocked.iter().map(|b| local_rect(l.turned, *b)).collect();
    garage_for(
        &rect_of(&l.plot),
        &crate::cars::Garage {
            x0: house[0],
            z0: house[1],
            x1: house[2],
            z1: house[3],
        },
        &drive,
        l.front,
        &b,
    )
}

/// The outward normal (x, z) of a garage's door facing `rot`.
pub fn garage_door(rot: f64) -> [f64; 2] {
    [[0.0, 1.0], [1.0, 0.0], [0.0, -1.0], [-1.0, 0.0]][(((rot % 4.0) + 4.0) % 4.0) as usize]
}

fn door_rot([x, z]: [f64; 2]) -> f64 {
    if z > 0.0 {
        0.0
    } else if x > 0.0 {
        1.0
    } else if z < 0.0 {
        2.0
    } else {
        3.0
    }
}

/// The garage plot `plot_id` could have at the inner end of its driveway (see the TS's `drivewayGarage`).
pub fn driveway_garage(
    world: &WorldStructure,
    plot_id: f64,
    blocked: &[Rect],
) -> Option<([f64; 4], f64, Rect)> {
    let i = world.plots.iter().position(|p| p.id == plot_id)?;
    let streets: Vec<Rect> = world
        .meta
        .as_ref()
        .and_then(|m| m.streets.as_ref())
        .into_iter()
        .flatten()
        .filter(|s| s.w >= s.d)
        .map(|s| Rect {
            x: s.x,
            z: s.z,
            w: s.w,
            d: s.d,
        })
        .collect();
    let one = WorldStructure {
        plots: vec![world.plots[i].clone()],
        ..world.clone()
    };
    let paths = world
        .meta
        .as_ref()
        .and_then(|m| m.paths.clone())
        .unwrap_or_default();
    let l = layout(
        &one,
        &streets,
        &paths,
        world
            .meta
            .as_ref()
            .and_then(|m| m.facing.as_ref())
            .and_then(|f| f.get(i))
            .copied(),
    )
    .into_iter()
    .next()?;
    let (drive, house) = (l.drive?, l.house?);
    let b: Vec<Rect> = blocked.iter().map(|b| local_rect(l.turned, *b)).collect();
    let g = garage_at(
        &rect_of(&l.plot),
        &crate::cars::Garage {
            x0: house[0],
            z0: house[1],
            x1: house[2],
            z1: house[3],
        },
        &drive,
        l.front,
        &b,
    )?;
    Some((
        town_box(l.turned, [g.x0, g.z0, g.x1, g.z1]),
        door_rot(if l.turned {
            [-l.front, 0.0]
        } else {
            [0.0, l.front]
        }),
        town_rect(l.turned, drive),
    ))
}
