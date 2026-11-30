//! Town draft shapes and plot rectangles: a port of web/src/game/town.ts:42-306,378-396,540-548,613-623,748-753 (W0-035).

use crate::housegen_types::{GardenSize, HouseGenConfig, ObjectInfos};
use crate::open_draft::OpenWorldDraft;
use crate::roads_basics::Pt;
use client_base::household_types::HouseholdDraft;
use client_base::js::Record;
use client_base::protocol_town::{
    CentreInfo, LandscapeParams, LotLook, PavedPiece, RoadPlan, TownArea, TownPlace, WorldLook,
    WorldOptions, WorldSize, WorldZone,
};
use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// `Option<Option<T>>` for a field that may be missing, `null` or a value.
fn nullable<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<T>>, D::Error> {
    Option::<T>::deserialize(d).map(Some)
}

pub type Wall = [f64; 4];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    X,
    Z,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Door {
    pub x: f64,
    pub z: f64,
    pub axis: Axis,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Placement {
    pub def: String,
    pub x: f64,
    pub z: f64,
    pub rot: f64,
    /// Degrees past `rot` (0..90), for things that turn freely (sim-core `check_turn`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn: Option<f64>,
    /// Off the middle of its footprint in hundredths of a tile ([x, z], up to ±50), for things that turn freely.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<[f64; 2]>,
    /// The plot that keeps it though it stands elsewhere (the town file's `objects[].plot`: a flat's letterbox by the street door).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot: Option<f64>,
}

/// A width and a depth (m): a lot's.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dims {
    pub width: f64,
    pub depth: f64,
}

/// A storey above or below the ground floor of a generated house, laid out like the ground.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Storey {
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<Vec<Door>>,
    pub objects: Vec<Placement>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rooms: Option<Vec<PlannedRoom>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HouseTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    pub bedrooms: f64,
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    /// Windows in walls, placed like doors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<Vec<Door>>,
    pub objects: Vec<Placement>,
    pub spawns: Vec<[f64; 2]>,
    /// The storey above (generated two-storey houses), laid out like the ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper: Option<Storey>,
    /// The basement (some generated houses), laid out like the ground under it: no windows, stairs standing in it come up inside the house.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basement: Option<Storey>,
    /// Generated houses: the rooms as planned (for checking them; the game finds rooms from the walls).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rooms: Option<Vec<PlannedRoom>>,
    /// Generated houses: what kind of house it is (its class's label in housegen.json: cottage, villa...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// Generated houses with a garden size: the lot cut to fit the house, the layout in its frame (see `housegen.ts` `fitLot`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<Dims>,
}

/// A room of a generated house: what it's for and the rectangle it takes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannedRoom {
    pub kind: String,
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

/// `PublicTemplate.kind`: `park` (default), `shop` (labels, and which ones a town gets), `outdoor`: a place out in the
/// countryside of a big world, reached by a trail (`macro.ts`), or `place`: the building of one of
/// the town's named places (a town hall, a school, a shop on the high street: `placeLots.ts`), on a
/// lot of its own size, never drawn among the places a town's lot mix wants (`wantedLots`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PublicKind {
    Park,
    Shop,
    Outdoor,
    Place,
}

/// Outdoor places: the land they go on (by the water, up a hill, in the woods, in a meadow).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PublicSite {
    Water,
    Hill,
    Woods,
    Meadow,
}

/// The storey above a public place (a hotel's rooms, a school's classrooms), laid out like the ground: stamped on the town's next rows, as a house's is (`layoutTown`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicUpper {
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<Vec<Door>>,
    pub objects: Vec<Placement>,
}

/// A public place (`parks` in `content/houses.json`): a park or square laid out in the open, or a
/// shop, a small shell with walls, doors and windows like a house's. Everyone in town may use what
/// is there. The first one is the town park every town has.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PublicTemplate {
    pub id: String,
    pub name: String,
    pub description: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<PublicKind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<PublicSite>,
    /// The lot it is drawn for, if not `Templates.plot` (outdoor places: their own, smaller).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<Dims>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walls: Option<Vec<Wall>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doors: Option<Vec<Door>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<Vec<Door>>,
    pub objects: Vec<Placement>,
    /// Paved ground (plot coordinates, any size): walks, squares, terraces. Only drawn.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paths: Option<Vec<Rect>>,
    /// Where visitors arrive (plot coordinates); default: the middle of the street front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entry: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper: Option<PublicUpper>,
}

/// `farm`: a large lot's house with fields and a farmyard (farm worlds only; not offered to resize
/// to). `terrace`: a narrow lot in a main town's terrace row or semi-detached pair, its house a
/// terraced house (`housegen.ts` `HouseClass.row`, `LotPlacer.placeRow`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LotSize {
    Small,
    Medium,
    Large,
    Farm,
    Terrace,
}

impl LotSize {
    /// The key it has in `Templates.lotSizes`.
    pub fn name(self) -> &'static str {
        match self {
            LotSize::Small => "small",
            LotSize::Medium => "medium",
            LotSize::Large => "large",
            LotSize::Farm => "farm",
            LotSize::Terrace => "terrace",
        }
    }
}

/// The lot size a lot's house is made for (a farmhouse is a large lot's house).
pub fn house_lot(size: Option<LotSize>) -> LotSize {
    match size {
        Some(LotSize::Farm) => LotSize::Large,
        other => other.unwrap_or(LotSize::Medium),
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Templates {
    /// The lot every layout is drawn for (a medium lot).
    pub plot: Dims,
    /// Lot sizes (missing in older files: every lot is `plot`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot_sizes: Option<Record<Dims>>,
    pub houses: Vec<HouseTemplate>,
    pub parks: Vec<PublicTemplate>,
    /// How houses are generated (`content/housegen.json`; absent: only the fixed layouts above).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#gen: Option<HouseGenConfig>,
    /// Object types from the game's content (for furnishing generated houses).
    #[serde(skip)]
    pub info: Option<ObjectInfos>,
    /// Tiles one lamp lights at night (content `roomRules.lampTiles`): generated rooms get lights enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lamp_tiles: Option<f64>,
    /// Tiles one window lights by day (content `roomRules.windowTiles`): generated rooms get daylight enough.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window_tiles: Option<f64>,
    /// The buildings of flats made from these (`flats.ts`'s module maps): a clone starts with none.
    #[serde(skip)]
    pub flats: crate::flats::FlatsCache,
}

impl std::fmt::Debug for Templates {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Templates")
            .field("plot", &self.plot)
            .field("lot_sizes", &self.lot_sizes)
            .field("houses", &self.houses)
            .field("parks", &self.parks)
            .field("gen", &self.r#gen)
            .field("info", &self.info.as_ref().map(|_| "<fn>"))
            .field("lamp_tiles", &self.lamp_tiles)
            .field("window_tiles", &self.window_tiles)
            .finish()
    }
}

/// `info` is a function: equal when both are absent or the same `Arc`.
impl PartialEq for Templates {
    fn eq(&self, o: &Self) -> bool {
        let same_info = match (&self.info, &o.info) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        same_info
            && self.plot == o.plot
            && self.lot_sizes == o.lot_sizes
            && self.houses == o.houses
            && self.parks == o.parks
            && self.r#gen == o.r#gen
            && self.lamp_tiles == o.lamp_tiles
            && self.window_tiles == o.window_tiles
    }
}

/// Town sizes of drafts from older code (worlds have a place and options now).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OldTownSize {
    Small,
    Medium,
    Large,
}

/// `PlotSlot.kind`: `park`, `shop` and `outdoor` are public places (see `PublicTemplate`); a named place's lot is a `shop` (`placeLots.ts`).
/// `flats`: a flats building (`flats.ts`), its template a flats template's id, each of its flats a home of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SlotKind {
    House,
    Park,
    Shop,
    Outdoor,
    Flats,
}

/// `PlotSlot.farm.barn`: the barn in a farm's yard (its walls, wide door and window).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Barn {
    pub walls: Vec<Wall>,
    pub doors: Vec<Door>,
    pub windows: Vec<Door>,
}

/// A farm lot's fields and farmyard, and the barn in its yard, in plot coordinates like the house layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Farm {
    pub objects: Vec<Placement>,
    pub fields: Vec<Rect>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub barn: Option<Barn>,
}

/// Quarter turns a plot is laid onto the town with, as things are turned (`Placement.rot`: rot 0
/// faces +z, rot 1 +x): where its street is. 0: to the north (smaller z), 1: to the west (smaller
/// x), 2: to the south, 3: to the east. A plot turned 1 or 3 lies across, its depth along x.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u8", into = "u8")]
pub enum Facing {
    North = 0,
    West = 1,
    South = 2,
    East = 3,
}

impl TryFrom<u8> for Facing {
    type Error = String;
    fn try_from(n: u8) -> Result<Self, String> {
        match n {
            0 => Ok(Facing::North),
            1 => Ok(Facing::West),
            2 => Ok(Facing::South),
            3 => Ok(Facing::East),
            _ => Err(format!("facing {n} is not 0..3")),
        }
    }
}

impl From<Facing> for u8 {
    fn from(f: Facing) -> u8 {
        f as u8
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlotSlot {
    pub index: f64,
    pub kind: SlotKind,
    /// The area of a big world it is in (`OpenWorldDraft.areas`; missing: the town, area 0).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    pub template: String,
    /// Address or place name.
    pub name: String,
    pub x: f64,
    pub z: f64,
    /// How it is turned onto the town to face its street (see `Facing`).
    pub facing: Facing,
    /// The size of its house (and of its lot, unless `w` and `d` say otherwise). Missing in drafts from older code: medium.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<LotSize>,
    /// Its lot's own width and depth: a generated house's lot cut to fit it (and a farm's round that). Missing: `lot`'s.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<f64>,
    /// How much garden a generated house's lot has round it (see `housegen.ts` `fitLot`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garden: Option<GardenSize>,
    /// The middle of its front along its road (x, or z for a plot turned a quarter), where its lot is cut again round it (`withGarden`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub farm: Option<Farm>,
    /// A named place's lot (`placeLots.ts`) or a flats building: how it looks from outside (the town file's `meta.lotLooks`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dress: Option<LotLook>,
    /// What stands over a named place's ground floor: flats over a shop, an office's own floors (`flats.ts` `upperFor`'s id).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper: Option<String>,
}

/// `{ x, z, w, d }` with an optional look: a rectangle of the town or of a plot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rect {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
    /// A path's: what it is laid in (a `PathLook`, `pathLooks.ts`; none: hexagonal pavers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub look: Option<String>,
}

/// A neighbour household and the slot it lives in (`flat`: which of the flats of the building or over the place there, by its index in its template's `units`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftHousehold {
    pub household: HouseholdDraft,
    pub slot: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flat: Option<f64>,
}

/// A home nobody moved in: a slot, and a flat of it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shell {
    pub slot: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flat: Option<f64>,
}

/// A lot with no room anywhere (`place`: a named place's, `macro.ts` `namedLots`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Dropped {
    pub name: String,
    pub kind: SlotKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<LotSize>,
    /// Always `true` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<bool>,
}

/// Among a place's mountains, the hamlets left out for want of a site a country road could reach (`macro.ts`), and the homes they would have brought.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VillagesLeft {
    pub left: f64,
    pub homes: f64,
}

/// Lots, roads out and courts given up so the world's built land keeps within its slope limits (`landFollow.ts` `settleLand`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SlopesGivenUp {
    pub lots: f64,
    pub roads: f64,
    pub courts: f64,
}

/// What the layout couldn't do: lots that found no room along the roads (left out of the town),
/// and (a big world) the country roads it found no way for (`roads`: which, and between what).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub dropped: Vec<Dropped>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub villages: Option<VillagesLeft>,
    /// On a shaped land cut into pieces by its water, the pieces big enough for a village that got none (no bridge reaches them, or no site on them a bridge could): a line about each (`macro.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pieces: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slopes: Option<SlopesGivenUp>,
    /// Why the world has no motorway (`macro.ts`, `motorway.ts`): none of its courses fits, or nowhere for its junction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub motorway: Option<String>,
}

/// A town draft. Its serde form is the town jobs' wire only (`client_game::jobs`), not the TS's JSON; the fields are in the declared order the world pins hash them in.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct NeighbourhoodDraft {
    pub name: String,
    /// Drafts from older code; worlds say what kind they are in `world`.
    pub size: Option<OldTownSize>,
    pub width: f64,
    pub depth: f64,
    pub slots: Vec<PlotSlot>,
    /// The town's roads (`roads.ts`), each plot facing one.
    pub roads: Vec<RoadPlan>,
    /// Greens the roads go round (polygons).
    pub greens: Vec<Vec<Pt>>,
    /// Neighbour households and the slot each lives in.
    pub households: Vec<DraftHousehold>,
    /// The homes nobody moved into once the town was filled, but those kept for sale (`people.ts` `fillTown`): each
    /// stamped as a shell (walls, doors, windows, its kitchen and bathroom, no loose furniture: `housegen.ts` `Furnishing`), for the
    /// player to buy and furnish. A slot, and a flat of it.
    pub shells: Option<Vec<Shell>>,
    /// The most residents the town grows to by births and newcomers, as `people.ts` `fillTown` filled it (its town file's `residentsMost`); missing: `defaultResidentsMost`.
    pub residents_most: Option<f64>,
    /// Landscape seed (hills, woods, lawn detail). Kept while the draft is edited, so the 3D preview
    /// in the menus and the game itself show the same valley. Missing in drafts from older code.
    /// In a world it is also the seed its layout was made from.
    pub seed: Option<f64>,
    /// The world the town is in (missing in drafts from older code: the classic valley).
    pub world: Option<WorldInfo>,
    /// The world's hamlets, land and parking (`macro.ts`); missing in drafts from older code.
    pub open: Option<OpenWorldDraft>,
    pub diagnostics: Option<Diagnostics>,
}

/// What kind of world a town is in, one line about it, and how its land looks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldInfo {
    /// Its place (`world.ts` `WorldKind`); a classic world's kind, or an older draft's (`LEGACY_KINDS`).
    pub kind: String,
    /// How big the world is (always `big`; missing in drafts from older code).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<WorldSize>,
    pub tagline: String,
    pub landscape: LandscapeParams,
    /// What the player chose besides the place (missing in a classic world and in drafts from older code).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub options: Option<WorldOptions>,
    /// The seed its town was laid from, where it is not the land's (`macro.ts` `LayOptions.townSeed`; `WorldLook.townSeed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub town_seed: Option<f64>,
    /// Its town was laid on a land the player shaped (`WorldLook.shaped`); always `true` when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaped: Option<bool>,
}

/// `TownMeta.kind`: always `town`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TownKind {
    Town,
}

/// Presentation data the renderer reads back from the world (it survives save/load).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TownMeta {
    pub kind: TownKind,
    pub name: String,
    /// Older towns' straight streets (newer ones have `roads`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub streets: Option<Vec<Rect>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roads: Option<Vec<RoadPlan>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub greens: Option<Vec<Vec<Pt>>>,
    pub paths: Vec<Rect>,
    /// Each plot's `Facing`, by plot index (missing in older saves: worked out from the streets).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub facing: Option<Vec<Facing>>,
    pub seed: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub world: Option<WorldLook>,
    /// The menus' preview only (`previewWorld`): the plot drawn as the player's house. `Some(None)`: `null`.
    #[serde(
        default,
        deserialize_with = "nullable",
        skip_serializing_if = "Option::is_none"
    )]
    pub home: Option<Option<f64>>,
    /// See `WorldMeta.gardenFences`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garden_fences: Option<bool>,
    /// Big worlds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zones: Option<Vec<WorldZone>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pads: Option<BTreeMap<u32, f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub areas: Option<Vec<TownArea>>,
    /// The living town: the places, the main towns' centres and the lots' paved ground.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub places: Option<Vec<TownPlace>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paving: Option<Vec<PavedPiece>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub centre: Option<Vec<CentreInfo>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot_looks: Option<BTreeMap<u32, LotLook>>,
}

/// What `slotDims` reads of a plot (`Pick<PlotSlot, 'lot' | 'w' | 'd'>`): a slot or an unplaced lot.
pub trait SlotSize {
    fn lot(&self) -> Option<LotSize>;
    fn w(&self) -> Option<f64>;
    fn d(&self) -> Option<f64>;
}

impl SlotSize for PlotSlot {
    fn lot(&self) -> Option<LotSize> {
        self.lot
    }
    fn w(&self) -> Option<f64> {
        self.w
    }
    fn d(&self) -> Option<f64> {
        self.d
    }
}

impl SlotSize for Unplaced {
    fn lot(&self) -> Option<LotSize> {
        self.lot
    }
    fn w(&self) -> Option<f64> {
        self.w
    }
    fn d(&self) -> Option<f64> {
        self.d
    }
}

/// Width and depth of a lot of this size.
pub fn lot_dims(t: &Templates, size: Option<LotSize>) -> Dims {
    let key = size.unwrap_or(LotSize::Medium).name();
    t.lot_sizes
        .as_ref()
        .and_then(|r| r.get(key))
        .copied()
        .unwrap_or(t.plot)
}

/// Width and depth of a plot's lot: its own (cut to fit its house), else its size's.
pub fn slot_dims(t: &Templates, s: &impl SlotSize) -> Dims {
    match (s.w(), s.d()) {
        (Some(w), Some(d)) if w != 0.0 && !w.is_nan() && d != 0.0 && !d.is_nan() => {
            Dims { width: w, depth: d }
        }
        _ => lot_dims(t, s.lot()),
    }
}

/// Plot `s` on the town: a lot turned a quarter lies across.
pub fn plot_rect(t: &Templates, s: &PlotSlot) -> Rect {
    let Dims { width, depth } = slot_dims(t, s);
    if (s.facing as u8) % 2 == 1 {
        Rect {
            x: s.x,
            z: s.z,
            w: depth,
            d: width,
            look: None,
        }
    } else {
        Rect {
            x: s.x,
            z: s.z,
            w: width,
            d: depth,
            look: None,
        }
    }
}

/// The tiles a polygon's bounding box covers (town tiles, whole ones).
pub fn bounds_of(poly: &[Pt]) -> Rect {
    let min = |i: usize| poly.iter().fold(f64::INFINITY, |a, p| a.min(p[i]));
    let max = |i: usize| poly.iter().fold(f64::NEG_INFINITY, |a, p| a.max(p[i]));
    let (x0, z0) = (min(0).floor(), min(1).floor());
    Rect {
        x: x0,
        z: z0,
        w: max(0).ceil() - x0,
        d: max(1).ceil() - z0,
        look: None,
    }
}

/// A place along a road a lot could front onto: the road, where along it, which side (`n`: from the road towards the lot).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Frontage {
    pub road: f64,
    pub s: f64,
    /// 1 or -1.
    pub side: i8,
    pub p: Pt,
    pub n: Pt,
    /// How far from the town's middle (with a little noise: the town's edge is ragged).
    pub far: f64,
}

/// A lot before it is placed: what goes on it (`Omit<PlotSlot, 'index' | 'x' | 'z' | 'facing'>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Unplaced {
    pub kind: SlotKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
    pub template: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lot: Option<LotSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub w: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub d: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garden: Option<GardenSize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anchor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub farm: Option<Farm>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dress: Option<LotLook>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn templates() -> Templates {
        serde_json::from_str(
            r#"{"plot":{"width":20,"depth":30},"lotSizes":{"small":{"width":14,"depth":22}},
            "houses":[],"parks":[{"id":"p","name":"Park","description":"d","kind":"park","objects":[]}]}"#,
        )
        .unwrap()
    }

    fn slot(facing: u8, lot: Option<LotSize>, w: Option<f64>, d: Option<f64>) -> PlotSlot {
        PlotSlot {
            index: 0.0,
            kind: SlotKind::House,
            area: None,
            template: "t".into(),
            name: "n".into(),
            x: 5.0,
            z: 6.0,
            facing: Facing::try_from(facing).unwrap(),
            lot,
            w,
            d,
            garden: None,
            anchor: None,
            farm: None,
            dress: None,
            upper: None,
        }
    }

    #[test]
    fn dims_and_plot_rect() {
        let t = templates();
        assert_eq!(
            lot_dims(&t, None),
            Dims {
                width: 20.0,
                depth: 30.0
            }
        );
        assert_eq!(
            lot_dims(&t, Some(LotSize::Small)),
            Dims {
                width: 14.0,
                depth: 22.0
            }
        );
        assert_eq!(lot_dims(&t, Some(LotSize::Large)), t.plot);
        let own = slot(0, Some(LotSize::Small), Some(10.0), Some(12.0));
        assert_eq!(
            slot_dims(&t, &own),
            Dims {
                width: 10.0,
                depth: 12.0
            }
        );
        let r = plot_rect(&t, &slot(1, Some(LotSize::Small), None, None));
        assert_eq!((r.x, r.z, r.w, r.d), (5.0, 6.0, 22.0, 14.0));
        let r = plot_rect(&t, &slot(2, None, None, None));
        assert_eq!((r.w, r.d), (20.0, 30.0));
    }

    #[test]
    fn bounds_cover_whole_tiles() {
        let b = bounds_of(&[[1.5, 2.2], [4.1, -0.5], [3.0, 6.0]]);
        assert_eq!((b.x, b.z, b.w, b.d), (1.0, -1.0, 4.0, 7.0));
    }

    #[test]
    fn round_trip() {
        let t = templates();
        let text = serde_json::to_string(&t).unwrap();
        assert_eq!(serde_json::from_str::<Templates>(&text).unwrap(), t);
        let s = slot(3, Some(LotSize::Terrace), None, Some(9.0));
        let text = serde_json::to_string(&s).unwrap();
        assert!(text.contains("\"facing\":3") && text.contains("\"lot\":\"terrace\""));
        assert_eq!(serde_json::from_str::<PlotSlot>(&text).unwrap(), s);
        let meta: TownMeta = serde_json::from_str(r#"{"kind":"town","name":"A","paths":[{"x":1,"z":2,"w":3,"d":4}],"facing":[0,2],"seed":7,"home":null}"#).unwrap();
        assert_eq!(meta.home, Some(None));
        let again = serde_json::to_string(&meta).unwrap();
        assert_eq!(serde_json::from_str::<TownMeta>(&again).unwrap(), meta);
    }
}
