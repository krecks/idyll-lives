//! Wire types: roads, world options, land file, places, plots: a port of web/src/core/protocol.ts:462-870 (W0-004).

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

/// `Option<Option<T>>` for a field that may be missing, `null` or a value (`home?: number | null`).
fn nullable<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

/// How a road ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoadEnd {
    Out,
    Dead,
    Join,
    Loop,
    Merge,
}

/// `street` (default) · `lane` (narrow) · `country` (between areas) · `trail` (2 m, on foot only) · `avenue` (two lanes each
/// way about a median) · `motorway` (one carriageway, one-way: a motorway is two) · `ramp` (one lane, one-way, onto
/// the motorway or off it). Their widths and what each has: `roadKinds.ts` `ROAD_KIND`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoadKind {
    Street,
    Lane,
    Country,
    Trail,
    Avenue,
    Motorway,
    Ramp,
}

/// The roads a road passes over or under: the other road's index, and the arc length (m) along this one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadCrossing {
    pub road: f64,
    pub s: f64,
}

/// A town's road (`game/roads.ts`): its middle, a point about every metre (town tiles); its width with the sidewalks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoadPlan {
    pub points: Vec<[f64; 2]>,
    pub width: f64,
    pub ends: [RoadEnd; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The side its lots are on, if only one (+1: its left, looking along it; -1: its right): the other looks out over the water.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lots: Option<i8>,
    /// What stands in the middle of a ring this small (a roundabout): `fountain`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub island: Option<String>,
    /// What kind of way it is (default `street`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<RoadKind>,
    /// The area (`OpenWorldTownFields.areas` index) it belongs to; absent for ways between areas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    /// A bridge or a causeway: the arc lengths (m) along it where its deck over the water begins and ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridge: Option<[f64; 2]>,
    /// Bridges the land's brushes made where water came across it, each as `bridge`, along the road as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bridges: Option<Vec<[f64; 2]>>,
    /// A one-way road: cars go only along it (+1, the way its points run) or only against it (-1); absent: both ways.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oneway: Option<i8>,
    /// Where it stands raised over the land on an overpass (not over water: `bridge`): arc lengths (m) along it, each start and end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raised: Option<Vec<[f64; 2]>>,
    /// The roads it passes over or under without meeting them (the motorway's crossings).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crosses: Option<Vec<RoadCrossing>>,
}

/// How big a world's main town is: a hamlet, a village, a town or a city.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TownSize {
    Hamlet,
    Village,
    Town,
    City,
}

/// How much land a new world has, both ways (`game/world.ts` `LAND_SIZE`): small, medium or large.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LandSize {
    Small,
    Medium,
    Large,
}

/// How many villages round the main town.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Villages {
    None,
    Few,
    Many,
}

/// How hilly the land is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Hills {
    Flat,
    Rolling,
    Hilly,
    Mountains,
}

/// How wooded the land is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Woods {
    Open,
    Some,
    Wooded,
}

/// What the player chose for a world besides its place (`game/world.ts` `WorldKind`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldOptions {
    pub town: TownSize,
    pub villages: Villages,
    pub hills: Hills,
    pub woods: Woods,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<LandSize>,
}

/// How big a world is: every world is a Big one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorldSize {
    Big,
}

/// Run-length mask over the ground grid, row-major from tile (0, 0): `[run, value(0|1), run, value, ...]`.
pub type Rle = Vec<f64>;

/// A hamlet or a stretch of countryside.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TownAreaKind {
    Hamlet,
    Countryside,
}

/// A hamlet (area 0: the main town) or a stretch of countryside.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TownArea {
    pub name: String,
    pub kind: TownAreaKind,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// The typed form of a `TownExit`: `{ x, z, kind: 'road' }`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TownExitRoad {
    pub x: f64,
    pub z: f64,
    /// Always `road`.
    pub kind: String,
}

/// Where people leave town: a road out (`[x, z]`, or typed `kind: 'road'`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum TownExit {
    At([f64; 2]),
    Road(TownExitRoad),
}

/// What the land is (an orchard: fruit trees in rows beside a farmstead).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ZoneKind {
    Woods,
    Meadow,
    Water,
    Hill,
    Fields,
    Orchard,
}

/// Land the renderer draws and the generator keeps building off.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldZone {
    pub kind: ZoneKind,
    pub poly: Vec<[f64; 2]>,
}

/// The town file's `terrain` masks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Terrain {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<Rle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blocked: Option<Rle>,
}

/// The town file's open-world fields (all optional; absent: today's behaviour).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenWorldTownFields {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<WorldSize>,
    /// The roads for the sim (the same objects as `meta.roads`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<Vec<RoadPlan>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<TownArea>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exits: Option<Vec<TownExit>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub terrain: Option<Terrain>,
    /// Public parking: marked bays, each where a car parked in it stands (the simulation parks at exactly this pose).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parking: Option<Vec<ParkingBay>>,
    /// The car parks the bays are grouped into (`ParkingBay.park`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub car_parks: Option<Vec<CarPark>>,
}

/// An `{ x, z, w, d }` rectangle (town tiles): an older street, a field.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// A garden path or drive; `look`: what it is laid in (`game/pathLooks.ts`; none: hexagonal pavers).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PathRect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
}

/// A main town's centre: its area, the high street (`poly`) and the square itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CentreInfo {
    pub area: f64,
    pub poly: Vec<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub square: Option<Vec<[f64; 2]>>,
}

/// How high the land stands over the level the towns are built at, a grid of `cell` m squares (`cols` x `rows`, row-major from the world's corner), in decimetres (0 on the water).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Relief {
    pub cell: f64,
    pub cols: f64,
    pub rows: f64,
    pub h: Vec<f64>,
}

/// The town file's meta (`WorldMeta`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Older towns' streets: straight, along x (newer ones have `roads`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streets: Option<Vec<Rect>>,
    /// The town's roads (missing in older saves: their `streets`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<Vec<RoadPlan>>,
    /// Village greens and the like: grass the roads go round (polygons, town tiles).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greens: Option<Vec<Vec<[f64; 2]>>>,
    /// Garden paths and drives.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<PathRect>>,
    /// Where each plot's street is (by plot index): 0 north, 1 west, 2 south, 3 east. Missing in older saves.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seed: Option<f64>,
    /// What kind of world the town is in and how its land looks (missing: the classic valley).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<WorldLook>,
    /// The menus' town preview only: the plot drawn as the player's house, as the game shows it. `Some(None)`: `null`.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub home: Option<Option<f64>>,
    /// The town put its garden fences, hedges and farm field fences up as real fences: the street draws none of its own.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garden_fences: Option<bool>,
    /// Big worlds: woods, meadows, water, hills and fields across the world.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zones: Option<Vec<WorldZone>>,
    /// Big worlds: the height (m) each outdoor plot off the flat town land is levelled to, by plot index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<BTreeMap<u32, f64>>,
    /// The areas (hamlets) as the generator laid them out, for the map and the camera.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<TownArea>>,
    /// Living town: the places the town tags name (each a lot's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<TownPlace>>,
    /// Living town: each main town's centre, the square and the high street.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<Vec<CentreInfo>>,
    /// Real town: paved ground the town lays besides its roads, paths and car parks (courts, yards).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paving: Option<Vec<PavedPiece>>,
    /// Living town: how the lots of the town's named places and flats buildings look from outside, by plot index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot_looks: Option<BTreeMap<u32, LotLook>>,
    /// Big worlds: how high the land stands over the level the towns are built at.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relief: Option<Relief>,
    /// The land as a height field (`game/land.ts`), once there is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<LandFile>,
}

/// The land as the town file and saves carry it (`game/land.ts` `encodeLand`): heights and water levels every `cell` m over `cols` x `rows` samples from the world's corner, cut into tiles of `tile` x `tile` samples.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LandFile {
    /// Always 1.
    pub v: f64,
    /// Always 2.
    pub cell: f64,
    pub cols: f64,
    pub rows: f64,
    /// Always 64.
    pub tile: f64,
    /// The heights (cm) by tile: base64 of zigzag varints of every sample less the one left of it.
    pub h: Vec<String>,
    /// The water levels (cm; `NONE` where dry) by tile, coded as `h`; '' for a tile with no water.
    pub wl: Vec<String>,
    /// Which way a drawn river runs by tile, coded as `h`; '' for a tile with none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flow: Option<Vec<String>>,
    /// The cover every 4 m (row-major), run-length `[run, value, ...]`: 0 open, 1 woods, 2 meadow, 3 fields.
    pub cover: Vec<f64>,
    /// How the field was first filled: `drawn` or `follow`.
    pub seeded: String,
}

/// What a building is, for how it looks closed (a lot's `LotLook`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BuildingUse {
    Flats,
    Terrace,
    House,
    Shop,
    Cafe,
    Restaurant,
    Office,
    School,
    Church,
    Hall,
    Workshop,
    Farm,
}

/// The kind of a `TownPlace`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaceKind {
    Shop,
    Cafe,
    Restaurant,
    Office,
    School,
    Church,
    Park,
    Outdoor,
    Workshop,
    Farm,
}

/// Opening hours: minutes of the day [open, close) and the days (bit 0 = Monday).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Hours {
    pub open: f64,
    pub close: f64,
    pub days: f64,
}

/// Somewhere the town tags name: a public lot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TownPlace {
    pub name: String,
    pub kind: PlaceKind,
    /// Where its tag stands (town metres).
    pub x: f64,
    pub z: f64,
    /// Its lot: the plot index.
    pub plot: f64,
    /// Opening hours. Absent: always open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
    /// Career categories whose workers are shown as working here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub work: Option<Vec<String>>,
    pub area: f64,
}

/// A lot's roof.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoofShape {
    Gable,
    Hip,
    Flat,
    Mansard,
}

/// How a named place's or a building of flats' lot looks from outside, closed: its use, its storeys, its roof, and its wall and roof colour pair (an index into the renderer's palette, taken modulo its length).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LotLook {
    #[serde(rename = "use")]
    pub use_: BuildingUse,
    pub storeys: f64,
    pub roof: RoofShape,
    pub look: f64,
}

/// A marked parking bay: its middle (m), the way a car parked in it faces (rad), its area and its car park (absent: a bay on its own by the verge).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ParkingBay {
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub area: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub park: Option<f64>,
}

/// A car park: a row of nose-in bays off a straight stretch of street on one apron. Its asphalt, where its P sign stands (x, z and the way it faces, rad), the plot of the place it is by (`serves`), or that it is the square's (`square`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarPark {
    pub area: f64,
    pub poly: Vec<[f64; 2]>,
    pub sign: [f64; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub serves: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub square: Option<bool>,
}

/// What a `PavedPiece` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PavedKind {
    Centre,
    Square,
    Court,
    Yard,
}

/// Paved ground the town lays besides its roads and paths: a polygon in town metres, counter-clockwise seen from above; `plot`: the lot it is part of.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PavedPiece {
    pub kind: PavedKind,
    pub poly: Vec<[f64; 2]>,
    pub plot: Option<f64>,
}

/// What a lot is (`PlotInfo.kind`; a flat in the file is `flat`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PlotKind {
    Home,
    Farm,
    Public,
    Shop,
    Countryside,
    Flats,
}

/// A flat: a plot of its own inside a building's lot (`of`), on one storey (`storey`). Its id follows the last ground lot's; `door` is the landing tile before its own door.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlatInfo {
    pub id: f64,
    pub of: f64,
    pub storey: f64,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub name: String,
    pub door: [f64; 2],
}

/// Which z side the sea is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WaterSide {
    Zmin,
    Zmax,
}

/// The sea past one side of the town, or a lake beside it (town metres).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum LandscapeWater {
    /// The sea: the z side, its shore this far out.
    #[serde(rename_all = "camelCase")]
    Sea { side: WaterSide, shore: f64 },
    /// A lake.
    #[serde(rename_all = "camelCase")]
    Lake { x: f64, z: f64, rx: f64, rz: f64 },
}

/// Farmland round the town: a patchwork of fields (cell size m, grid turned by `angle` rad).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldGrid {
    pub size: f64,
    pub angle: f64,
}

/// The world a town stands in (`game/world.ts`): its kind, its land, and farm fields in town.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldLook {
    pub kind: String,
    /// How big the world is (always `big` now).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<WorldSize>,
    pub landscape: LandscapeParams,
    /// What the player chose for the world besides its place (missing in older saves).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<WorldOptions>,
    /// Tilled fields on farm lots (town tiles): drawn as soil, fenced in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<Vec<Rect>>,
    /// The seed its town was laid from, where it differs from the land's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub town_seed: Option<f64>,
    /// The seed its people were drawn from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub people_seed: Option<f64>,
    /// Its land was shaped by hand: the world code no longer makes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaped: Option<bool>,
    /// Its town was edited by hand: the world code no longer makes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<bool>,
}

/// How the land round a town looks (see `render/shared/nature.ts`). `DEFAULT_LANDSCAPE` is the classic valley.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LandscapeParams {
    /// Height of the hills (m) and how far they take to rise from the town's edge (m).
    pub hills: f64,
    pub rise: f64,
    /// The valley's rim: how high it climbs (m) and how far from the town it starts (m).
    pub rim: f64,
    pub rim_from: f64,
    /// More (above 0) or fewer (below) trees in the woods, and how close they come (m past the flat apron).
    pub forest: f64,
    pub treeline: f64,
    /// Conifers and birches among the trees, 0..1 (0.5: the classic mix).
    pub conifers: f64,
    pub birches: f64,
    /// Grass: lush, lawn, meadow and hillside green (hex).
    pub grass: [String; 4],
    /// The sea past one side of the town, or a lake beside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water: Option<LandscapeWater>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fields: Option<FieldGrid>,
    /// A range of mountains round the valley, its peaks this high (m).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mountains: Option<f64>,
    /// The steepest the land rises from anything built (rise per m); missing: as steep as the hills make it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slope: Option<f64>,
    /// Trees out on open land, times the usual (default 1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scatter: Option<f64>,
    /// The share of the trees that are bushes (default: the usual share).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scrub: Option<f64>,
    /// How far the sand reaches from the shoreline (m; default 8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beach: Option<f64>,
}

/// The classic valley every town had before worlds had kinds.
pub fn default_landscape() -> LandscapeParams {
    LandscapeParams {
        hills: 14.0,
        rise: 45.0,
        rim: 30.0,
        rim_from: 60.0,
        forest: 0.0,
        treeline: 2.0,
        conifers: 0.5,
        birches: 0.5,
        grass: [
            "#6F9A3E".into(),
            "#86A84A".into(),
            "#A2AE5A".into(),
            "#638A3E".into(),
        ],
        water: None,
        fields: None,
        mountains: None,
        slope: None,
        scatter: None,
        scrub: None,
        beach: None,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HouseholdInfo {
    pub id: f64,
    pub name: String,
    /// Its home: a lot, or a flat (at or past `plots.length`: `flat_of`, `lot_of`).
    pub plot: Option<f64>,
    pub player: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotInfo {
    pub id: f64,
    pub name: String,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    pub public: bool,
    pub entry: Option<[f64; 2]>,
    /// Wall bounding box `[x0, z0, x1, z1]`, for house silhouettes.
    pub house: Option<[f64; 4]>,
    /// The roof the player chose: `[style, colour]` (indices into the content's roof styles and colours).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roof: Option<[f64; 2]>,
    /// Storeys the house on it has (absent: one).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub storeys: Option<f64>,
    /// The hours the place on it keeps (sim-core `world::PlotHours`): a `close` at or before `open` runs past midnight. Absent: always open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hours: Option<Hours>,
    /// What the lot is (the town file's `plots[].kind`). Absent: a town file without kinds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PlotKind>,
}

/// What `lot_of` and `flat_of` read: the ground lots and the flats.
#[derive(Clone, Copy, Debug)]
pub struct LotsAndFlats<'a> {
    pub plots: &'a [PlotInfo],
    pub flats: Option<&'a [FlatInfo]>,
}

/// The flat plot id `plot` is (a household's or a resident's may be one), or `None` for a ground lot.
pub fn flat_of<'a>(world: &LotsAndFlats<'a>, plot: f64) -> Option<&'a FlatInfo> {
    let n = world.plots.len() as f64;
    if plot < n {
        return None;
    }
    let flats = world.flats.unwrap_or(&[]);
    let i = plot - n;
    let at = if i >= 0.0 && i.fract() == 0.0 {
        flats.get(i as usize)
    } else {
        None
    };
    match at {
        Some(f) if f.id == plot => Some(f),
        _ => flats.iter().find(|f| f.id == plot),
    }
}

/// The ground lot plot id `plot` stands on: a flat's building, else the lot itself.
pub fn lot_of(world: &LotsAndFlats, plot: f64) -> f64 {
    flat_of(world, plot).map_or(plot, |f| f.of)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip<T: Serialize + for<'a> Deserialize<'a> + PartialEq + std::fmt::Debug>(
        json: &str,
    ) -> T {
        let value: T = serde_json::from_str(json).unwrap();
        let back = serde_json::to_string(&value).unwrap();
        let again: T = serde_json::from_str(&back).unwrap();
        assert_eq!(value, again);
        value
    }

    #[test]
    fn road_and_options_round_trip() {
        let r: RoadPlan = round_trip(
            r#"{"points":[[0,0],[1,0]],"width":8,"ends":["out","dead"],"lots":-1,"kind":"avenue","crosses":[{"road":2,"s":3.5}]}"#,
        );
        assert_eq!(r.kind, Some(RoadKind::Avenue));
        let _: WorldOptions = round_trip(
            r#"{"town":"city","villages":"few","hills":"flat","woods":"open","size":"large"}"#,
        );
        let e: Vec<TownExit> = round_trip(r#"[[1,2],{"x":1,"z":2,"kind":"road"}]"#);
        assert!(matches!(e[1], TownExit::Road(_)));
    }

    #[test]
    fn meta_round_trips() {
        let m: WorldMeta = round_trip(
            r#"{"home":null,"pads":{"3":1.5},"lotLooks":{"2":{"use":"shop","storeys":2,"roof":"hip","look":1}},"world":{"kind":"x","landscape":{"hills":14,"rise":45,"rim":30,"rimFrom":60,"forest":0,"treeline":2,"conifers":0.5,"birches":0.5,"grass":["a","b","c","d"],"water":{"kind":"sea","side":"zmin","shore":9}}}}"#,
        );
        assert_eq!(m.home, Some(None));
        let _: PlotInfo = round_trip(
            r#"{"id":1,"name":"a","x":0,"z":0,"w":1,"d":1,"public":false,"entry":null,"house":[0,0,1,1]}"#,
        );
    }

    #[test]
    fn default_landscape_values() {
        let l = default_landscape();
        assert_eq!(
            (l.hills, l.rise, l.rim, l.rim_from, l.forest, l.treeline),
            (14.0, 45.0, 30.0, 60.0, 0.0, 2.0)
        );
        assert_eq!((l.conifers, l.birches), (0.5, 0.5));
        assert_eq!(l.grass, ["#6F9A3E", "#86A84A", "#A2AE5A", "#638A3E"]);
    }

    #[test]
    fn flat_and_lot() {
        let plot = |id: f64| PlotInfo {
            id,
            name: String::new(),
            x: 0.0,
            z: 0.0,
            w: 1.0,
            d: 1.0,
            public: false,
            entry: None,
            house: None,
            roof: None,
            storeys: None,
            hours: None,
            kind: None,
        };
        let flat = |id: f64, of: f64| FlatInfo {
            id,
            of,
            storey: 1.0,
            x: 0.0,
            z: 0.0,
            w: 1.0,
            d: 1.0,
            name: String::new(),
            door: [0.0, 0.0],
        };
        let plots = [plot(0.0), plot(1.0)];
        let flats = [flat(2.0, 1.0), flat(4.0, 0.0)];
        let w = LotsAndFlats {
            plots: &plots,
            flats: Some(&flats),
        };
        assert!(flat_of(&w, 1.0).is_none());
        assert_eq!(flat_of(&w, 2.0).unwrap().of, 1.0);
        assert_eq!(flat_of(&w, 4.0).unwrap().of, 0.0);
        assert_eq!(lot_of(&w, 4.0), 0.0);
        assert_eq!(lot_of(&w, 1.0), 1.0);
        assert!(
            flat_of(
                &LotsAndFlats {
                    plots: &plots,
                    flats: None
                },
                5.0
            )
            .is_none()
        );
    }
}
