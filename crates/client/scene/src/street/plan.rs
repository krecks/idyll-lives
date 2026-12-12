//! The whole town's street (`TownStreet`): laid out once, planned per 64 m chunk for a focus lot. Each part (a plot's
//! share, a road side's kerb, a chunk's fences, the street's own) is planned on its own and kept, planned again only
//! when what it stands among changes.
//!
//! What the street is laid out from that its indexes borrow (the roads as they are drawn, the town's paving) is a
//! `StreetBase` the caller makes first; worlds are borrowed (`&'a`) and compared by value; a part planned with a borrowed
//! closure (the viewed house's `walled`) keeps the answer, not the closure. Keys are strings of hashes of the inputs'
//! `Debug` text.

mod chunks;
mod far;
mod helpers;
mod kerb;
mod keys;
mod lookup;
mod plots;
mod rows;
mod statics;
mod town_plan;
mod world;

use helpers::{
    awning, corner, edge, merge_parts, merge_silhouettes, place_of, route, set_in, unbind, upright,
};
pub use town_plan::{driveway_garage, garage_door, merge_plans, plan_street};
use town_plan::{garage, layout, plot_sides, streets_of};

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
/// A 32-bit hash of `x`'s `Debug` text.
fn hd<T: std::fmt::Debug + ?Sized>(x: &T) -> i32 {
    hash_string(&format!("{x:?}"), FNV_OFFSET) as i32
}
fn key_of(id: f64) -> i64 {
    id as i64
}

/// A plot as its dressing is laid out.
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

/// The lots' looks by plot id.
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
/// them (each list with where its roads are in `all`), and the town's paving.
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

/// Where each of `walk_stops(all)`'s roads is in `all`: the streets and lanes as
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

/// Levels asked by roads of another list than theirs (`roads`, where each is in the levels' own list: `at`): the
/// same roads found in both, the rest asked as roads not among its own.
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

/// Rows of the street (road sides) in insertion order.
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
        let streets = streets_of(world);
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
        let sides = plot_sides(&plots);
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

    /// Takes over from `previous` what this one would plan just as it did.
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

    /// Road `r`'s kerb on `side`; None for a road with no sidewalks (the motorway's). The kerb knows its road by its
    /// place in `walk_stops`, not in `base.roads`: the motorway's roads are in the one, not the other, so a road's two
    /// places differ once one comes before it, and the last ones in `base.roads` lie past the end of `walk_stops`.
    fn kerb(&self, r: usize, side: i8) -> Option<Kerb<'_>> {
        let at = self.base.roads_at[r];
        let walk = self.base.walk_at.iter().position(|&w| w == at)?;
        Some(Kerb::new(
            self.road(r),
            walk,
            side,
            &self.walk_stops,
            &self.cuts,
        ))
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
            // (Not one solved for other roads.)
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
}
