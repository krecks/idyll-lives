//! House generator config shapes and the weighted draw: a port of web/src/game/housegen.ts:44-190,485-500 (W0-034).

use client_base::content_index::Content;
use client_base::content_types_a::{InteractionDef, Makes, ObjectDef, Pose, SurfaceKind, WorkOn};
use client_base::js::{self, Record};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

use crate::surfaces::Shape;

/// Covering ids (content `floorCoverings`) by weight (`floorings.ts`).
pub type FloorWeights = Record<f64>;

/// The floors a home has laid (`floorings.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlooringSpec {
    /// By room kind (`hall`: the landing upstairs); a kind not listed keeps the automatic floor.
    pub rooms: Record<FloorWeights>,
    /// A basement's rooms, by kind, before `rooms`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub below: Option<Record<FloorWeights>>,
    /// By house class (its label), by room kind: in place of `rooms`' weights.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub classes: Option<Record<Record<FloorWeights>>>,
    /// How often a bedroom after the first has a covering of its own (0..1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub own_bedroom: Option<f64>,
}

/// What each house's front path and drive are made of (`pathLooks.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PavingSpec {
    /// By class label (`default`: any other), the front path's looks by weight.
    pub path: Record<Record<f64>>,
    /// The same for the drive.
    pub drive: Record<Record<f64>>,
    /// How often the drive is laid as the path is, where it may be (0..1).
    #[serde(rename = "match", default, skip_serializing_if = "Option::is_none")]
    pub match_: Option<f64>,
}

/// A number, or a number per lot size (`chance` of an extra room or a basement).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Chance {
    One(f64),
    PerLot(Record<f64>),
}

/// The margins round a house on its lot.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Margins {
    pub front: [f64; 2],
    pub back: f64,
    pub side: f64,
}

/// `daylight`: the share of each room's floor its windows should light by day (`windowTiles` each).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Windows {
    pub spacing: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daylight: Option<f64>,
}

/// The garden's objects. `washing_line`: put in the garden of a home that washes with nowhere to dry the washing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GardenObjects {
    pub objects: Vec<String>,
    pub count: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sets: Option<Vec<TableSet>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub washing_line: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub area: Option<f64>,
}

/// The names residents get.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Names {
    pub first: Vec<String>,
    pub second: Record<Vec<String>>,
}

/// `content/housegen.json`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HouseGenConfig {
    pub classes: Record<HouseClass>,
    /// The floors a home has laid, by room kind (`floorings.ts`; absent: automatic floors everywhere).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floorings: Option<FlooringSpec>,
    /// What each house's front path and drive are made of, by its class (`pathLooks.ts`; absent: hexagonal pavers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paving: Option<PavingSpec>,
    /// Class weights per lot size.
    pub lots: Record<Record<f64>>,
    pub margins: Margins,
    /// How much garden a lot cut to fit its house gets (`fitLot`), by `GardenSize` name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gardens: Option<Record<GardenSpec>>,
    pub rooms: Record<RoomSpec>,
    /// Rooms besides bedrooms, kitchen, bathroom and living room, where the house has more floor than its rooms may take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extras: Option<Vec<ExtraRoom>>,
    pub open_plan: f64,
    pub windows: Windows,
    pub stairs: String,
    pub garden: GardenObjects,
    /// Ceiling lights for rooms whose own `ceiling` slots have none (the upstairs hall, the basement's).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lights: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basement: Option<BasementSpec>,
    /// How a house is furnished for the people living in it (see `Residents`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub residents: Option<ResidentsSpec>,
    /// What a home nobody has moved into keeps when it is a shell (see `Furnishing`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<ShellSpec>,
    /// The real storeys above a named place's ground floor, by what the place is (`placeFloor`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floors: Option<Record<FloorsSpec>>,
    /// Buildings of flats (`flats.ts`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub flats: Option<FlatsSpec>,
    pub names: Names,
}

/// Who lives in a house: `couples` (a bed for two), `adults` on their own and `children` (a bed
/// each), `babies` (a crib, which the simulation brings); `stages`, the children's life stages
/// (content `life.stages` ids, one each: their beds and toys are for them; absent: any child's).
/// The layout never depends on it, only the furniture: undefined is an empty house.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Residents {
    pub couples: f64,
    pub adults: f64,
    pub children: f64,
    pub babies: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stages: Option<Vec<String>>,
}

/// What a home is furnished for: the people living in it (`Residents`), or `'shell'`, a home past
/// the town's fill that nobody has moved into: its walls, doors and windows, each kitchen's counter
/// run, the fittings of the rooms `shell.fitted` names (a bathroom's toilet, shower and basin) and
/// its ceiling lights, but nothing loose (no beds, no sofas, nothing in the garden). Undefined: an
/// empty home, furnished as its rooms' own recipes have it (`Option<Furnishing>` is `None`).
#[derive(Clone, Debug, PartialEq)]
pub enum Furnishing {
    Residents(Residents),
    Shell,
}

/// A shell's fittings: the rooms that keep the furniture their recipes must have (`RoomSpec.furniture` with no `chance`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShellSpec {
    pub fitted: Vec<Kind>,
}

/// The storeys above a named place of one kind (`placeFloor`): the rooms off the hall over its
/// stairs, in order (`rooms`, as many as the floor takes, the list repeated), each furnished from
/// its recipe in `rooms`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FloorsSpec {
    pub rooms: Vec<Kind>,
}

/// Buildings of flats (`flats.ts`): the stair hall's width (`hall`; `narrowHall` with flats on one
/// side of it, and over a place), the lot round the building (`side` m beside it, a `front` strip,
/// `frontBays` deep with parking bays, a `yard` behind, m, a range, with `yardThings` in it), each
/// flat's `letterbox` by the street door, and the second word of a building's name (`names`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FlatsSpec {
    pub hall: f64,
    pub narrow_hall: f64,
    pub side: f64,
    pub front: f64,
    pub front_bays: f64,
    pub yard: [f64; 2],
    pub letterbox: String,
    pub yard_things: Vec<String>,
    pub names: Vec<String>,
}

/// How much garden a house's lot has round it (see `fitLot`; `tight`: a dense street's, no driveway, never offered to choose).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GardenSize {
    Tight,
    Snug,
    Roomy,
    Big,
}

pub const GARDEN_SIZES: [GardenSize; 3] = [GardenSize::Snug, GardenSize::Roomy, GardenSize::Big];

/// A lot cut to fit its house: `back`, the garden behind it as a share of the house's depth (a
/// range, and at least and at most `backMin`..`backMax` m); `side`, the garden beside it (m, a
/// range); `drive`, the least on the driveway's side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GardenSpec {
    pub back: [f64; 2],
    pub back_min: f64,
    pub back_max: f64,
    pub side: [f64; 2],
    pub drive: f64,
}

/// A key for `residents` (empty: undefined; `shell` for a shell).
pub fn residents_key(r: Option<&Furnishing>) -> String {
    match r {
        Some(Furnishing::Shell) => "shell".to_string(),
        Some(Furnishing::Residents(r)) => {
            let n = js::number_to_string;
            let mut s = format!(
                "{}.{}.{}.{}",
                n(r.couples),
                n(r.adults),
                n(r.children),
                n(r.babies)
            );
            if let Some(st) = r.stages.as_ref().filter(|s| !s.is_empty()) {
                let mut sorted = st.clone();
                sorted.sort_by(|a, b| a.encode_utf16().cmp(b.encode_utf16()));
                s.push('.');
                s.push_str(&sorted.join("+"));
            }
            s
        }
        None => String::new(),
    }
}

/// The beds bedrooms get (`couple`, `single` for a room two share, `child`, `bunk` for two children short of floor).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Beds {
    pub couple: Vec<String>,
    pub single: Vec<String>,
    pub child: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bunk: Option<Vec<String>>,
}

/// What only a home with children has: content categories and groups.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct KidsOnly {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub categories: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub groups: Option<Vec<String>>,
}

/// Furnishing for the residents: the beds bedrooms get (`beds`), what goes into a child's room besides
/// (`childRoom`), what a bedroom nobody sleeps in becomes (`spareRoom`, by weight: `guest`, a
/// bedroom with a single bed, else a room kind), and what only a home with children has (`kidsOnly`:
/// content categories and groups; a playroom without children becomes a spare room too).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ResidentsSpec {
    pub beds: Beds,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub child_room: Option<Vec<Slot>>,
    pub spare_room: Record<f64>,
    pub kids_only: KidsOnly,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Storeys {
    pub one: f64,
    pub two: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HouseClass {
    pub label: String,
    pub bedrooms: [f64; 2],
    /// Chance of a living room.
    pub living: f64,
    /// Chance of a second bathroom.
    pub extra_bathroom: f64,
    pub storeys: Storeys,
    pub width: [f64; 2],
    pub depth: [f64; 2],
    /// A house in a row (a terrace's or a semi-detached pair's): its lot cut to it with `ROW_GAP` m
    /// beside it on one side (its +x) and none on the other, no room for a driveway, and the front
    /// yard `margins.front`'s least, so the fronts of a row line up. Next door's house, its own wall
    /// on its lot's edge, stands `ROW_GAP` m off.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row: Option<bool>,
}

/// The gap between two houses in a row (m): see `HouseClass.row`.
pub const ROW_GAP: f64 = 1.0;

/// Rooms with a recipe in the config (`bedroom`, `kitchen`, `bathroom`, `living` and extras; halls have none).
pub type Kind = String;
/// `Kind` or `'hall'`.
pub type RoomKind = String;

/// Which storey an extra room goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExtraFloor {
    Ground,
    Upper,
}

/// A room a house may get on top of the ones it must have: only while its floor is bigger than
/// its rooms may take (`maxSide`), if `chance` (a number, or per lot size) says so, with at least
/// `minBedrooms`. `floor: "upper"` puts it upstairs in a two-storey house; `label` names it in the
/// house's description.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExtraRoom {
    pub kind: Kind,
    pub chance: Chance,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_bedrooms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub floor: Option<ExtraFloor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// One kind of room a basement may get.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BasementRoom {
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Basements: a share of houses (`chance`, a number or per lot size) get one, with `count` rooms
/// of the kinds in `rooms` (picked by `weight`, none the house has already; `label` names them in
/// the house's description), off a hall at the foot of the stairs down.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BasementSpec {
    pub chance: Chance,
    pub count: [f64; 2],
    pub rooms: Vec<BasementRoom>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomSpec {
    pub weight: f64,
    pub min_side: f64,
    /// Per lot size, a narrowest width instead of `minSide` (a large house's kitchen, room for an island).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_side_on: Option<Record<f64>>,
    /// The most a room may measure (tiles: its short side, its long side); bigger floors get more rooms.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_side: Option<[f64; 2]>,
    /// Kitchens: a counter run along one wall, placed before the furniture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<CounterRun>,
    pub furniture: Vec<Slot>,
    /// Tables with chairs round them (or desks with a chair), after the furniture that must come.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dining: Option<Vec<TableSet>>,
    /// Small things on the tops of what's in the room (content `layer: "surface"`), after the furniture.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub surfaces: Option<Vec<TopSlot>>,
    /// Things that take no floor space (content `layer`), after the furniture: on the walls (their
    /// back on a wall or a window), from the ceiling and rugs on the floor. Only things nobody uses
    /// (pictures, lamps, rugs), so nothing needs to reach them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<Vec<Slot>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rug: Option<Vec<Slot>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Slot {
    pub one: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opposite: Option<String>,
    /// On the same wall as another piece if there's room (`"run"`: the kitchen's counter run; a fridge at its end).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beside: Option<String>,
    /// Things on walls: on the wall behind one of these if the room has one (a mirror over the basin).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub over: Option<Vec<String>>,
}

/// Counter pieces side by side along a wall: each of `with` (one id per slot) among plain `segments`, `length` tiles in all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CounterRun {
    pub segments: Vec<String>,
    #[serde(rename = "with")]
    pub with_: Vec<Slot>,
    pub length: [f64; 2],
    /// Rows of room it leaves in front of it where a wall allows (an island and its stools).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<f64>,
}

/// A table and chairs facing it, all the same chair (`seats`: how many, as many as fit up to the
/// most; fewer than the least and the set isn't placed). It stands free in the room, unless
/// `wall` (desks): then against a wall with its chairs along its front.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TableSet {
    pub tables: Vec<String>,
    pub chairs: Vec<String>,
    pub seats: [f64; 2],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wall: Option<bool>,
    /// Chairs (stools at an island) along one long side only (the back of a table someone uses); a square one, two sides across from each other.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_side: Option<bool>,
    /// Only in a house with (`ifRoom`) or without (`unlessRoom`) a room of this kind.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub if_room: Option<Kind>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unless_room: Option<Kind>,
}

/// Things to put on tops of the given kinds (`minSide`: only tops at least this wide and deep, m).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TopSlot {
    pub on: Vec<SurfaceKind>,
    /// Only on these objects (an island's top).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub of: Option<Vec<String>>,
    pub one: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub count: Option<[f64; 2]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chance: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_side: Option<f64>,
}

/// What the generator needs to know of an object type (from the game's content). Extends `Shape`
/// (`shape`); its own `footprint` is required where the shape's is optional.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ObjectInfo {
    pub shape: Shape,
    /// `[w, d]` (along x and z, facing +z).
    pub footprint: [f64; 2],
    /// The disc it takes on a top (m), its default and limits applied (`Content.radius`).
    pub radius: f64,
    /// Whether it has interactions or cooking stations: someone must be able to get to it.
    pub used: bool,
    /// Whether it gives light (content `light`): it counts for its room's light at night.
    pub lamp: bool,
    /// Tiles it lights at night (content `light.tiles`; undefined: `roomRules.lampTiles`).
    pub light_tiles: Option<f64>,
    /// As tall as the wall: nothing hangs on the wall or from the ceiling over it (content `fillsWall`).
    pub fills_wall: Option<bool>,
    /// Belongs over a window (content `overWindow`): only such things hang on one.
    pub over_window: Option<bool>,
    /// Built to stand back to a wall (content `againstWall`): only with plain wall all along its back.
    pub against_wall: Option<bool>,
    /// Hangs from the ceiling at head height (content `headHeight`): nobody walks under it (its tiles are taken from the floor's way through).
    pub head_height: Option<bool>,
    /// Hangs from the ceiling low enough to walk into (content `hangsLow`).
    pub hangs_low: Option<bool>,
    /// Tiles beside its own it reaches over at head height (content `overhang`: an arc lamp's shade over the next tile).
    pub overhang: Option<Vec<[f64; 2]>>,
    /// A staircase.
    pub stairs: Option<bool>,
    /// Sat or lain on (an interaction with pose `sit` or `lie`): a sofa, a chair, a bed.
    pub seated: Option<bool>,
    /// A hob or a grill (stations `stove`, `grill`) or a sink (`dishes`, where hands are washed): no small things on its top.
    pub keep_clear: bool,
    /// Content category and group (`residents.kidsOnly`: things only for a home with children).
    pub category: Option<String>,
    pub group: Option<String>,
    /// The life stages (content `stages` ids) that may use it, by any of its uses (undefined: anyone): the race car bed and the toy box are a child's.
    pub used_by: Option<Vec<String>>,
    /// How far a tree's crown reaches out from its middle (m, content `crown`): no wall closer (`crownClear`).
    pub crown: Option<f64>,
    /// What it costs (content `price`; the TS's info is the object spread, `flats.ts` `priceIn` reads it).
    pub price: Option<f64>,
    /// A use of it leaves a washed load (`makes: "washed"`) / works on one (`workOn: "washed"`): `washesWithoutDrying`.
    pub makes_washed: bool,
    pub works_on_washed: bool,
    /// `shape` with only what the surface rules read of its uses (one `sit` use if it has one): cheap to hand out by
    /// value through `Shapes::object`, which the house generator asks thousands of times a house.
    pub lean: Shape,
}

/// The generator's view of the game's content (`objectInfos`): every object type's `ObjectInfo`, made once.
#[derive(Debug, Default, PartialEq)]
pub struct ObjectInfoMap {
    map: HashMap<String, ObjectInfo>,
}

impl ObjectInfoMap {
    /// An object type's details, or None if it doesn't exist.
    pub fn get(&self, def: &str) -> Option<&ObjectInfo> {
        self.map.get(def)
    }
}

/// An object type's details by id (`ObjectInfos` in the TS, a function there).
pub type ObjectInfos = std::sync::Arc<ObjectInfoMap>;

/// The generator's view of the game's content (`objectInfos`).
pub fn object_infos(content: &Content) -> ObjectInfos {
    let map = content
        .object_list
        .iter()
        .map(|o| (o.id.clone(), object_info(content, o)))
        .collect();
    std::sync::Arc::new(ObjectInfoMap { map })
}

fn object_info(content: &Content, o: &ObjectDef) -> ObjectInfo {
    let footprint = o.footprint.map_or([1.0, 1.0], |(w, d)| [w, d]);
    let radius = content.radius(Some(o));
    let shape = Shape {
        footprint: Some((footprint[0], footprint[1])),
        ..Shape::from(o)
    };
    let sit = o
        .interactions
        .iter()
        .find(|i| i.pose == Some(Pose::Sit))
        .map(|_| InteractionDef {
            pose: Some(Pose::Sit),
            ..Default::default()
        });
    let lean = Shape {
        radius: Some(radius),
        interactions: Some(sit.into_iter().collect()),
        ..shape.clone()
    };
    let stations = o.stations.as_deref().unwrap_or(&[]);
    let sink = stations.iter().any(|s| s == "dishes")
        && o.interactions.iter().any(|i| {
            i.tags
                .as_ref()
                .is_some_and(|t| t.iter().any(|t| t == "handwash"))
        });
    ObjectInfo {
        footprint,
        radius,
        used: !o.interactions.is_empty() || !stations.is_empty(),
        lamp: o.light.is_some(),
        light_tiles: o.light.as_ref().and_then(|l| l.tiles),
        fills_wall: o.fills_wall,
        over_window: o.over_window,
        against_wall: o.against_wall,
        head_height: o.head_height,
        hangs_low: o.hangs_low,
        overhang: o
            .overhang
            .as_ref()
            .map(|v| v.iter().map(|&(a, b)| [a, b]).collect()),
        stairs: o.stairs,
        seated: Some(
            o.interactions
                .iter()
                .any(|i| matches!(i.pose, Some(Pose::Sit) | Some(Pose::Lie))),
        ),
        keep_clear: sink || stations.iter().any(|s| s == "stove" || s == "grill"),
        category: o.category.clone(),
        group: o.group.clone(),
        used_by: used_by(o),
        crown: o.crown,
        price: o.price,
        makes_washed: o
            .interactions
            .iter()
            .any(|i| i.makes == Some(Makes::Washed)),
        works_on_washed: o
            .interactions
            .iter()
            .any(|i| i.work_on == Some(WorkOn::Washed)),
        lean,
        shape,
    }
}

/// The life stages that may use `o` (`ObjectInfo.usedBy`): its uses' `stages`, else the object's; None if one is anyone's.
fn used_by(o: &ObjectDef) -> Option<Vec<String>> {
    let each: Vec<Option<&Vec<String>>> = o
        .interactions
        .iter()
        .filter(|i| !i.baby.unwrap_or(false))
        .map(|i| i.stages.as_ref().or(o.stages.as_ref()))
        .collect();
    if each.is_empty() {
        return o.stages.clone();
    }
    if each.iter().any(|s| s.is_none()) {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for s in each.into_iter().flatten().flatten() {
        if !out.contains(s) {
            out.push(s.clone());
        }
    }
    Some(out)
}

/// One of the keys of `weights`, as likely as its weight (None: none weighs anything).
pub fn weighted(rng: &mut impl FnMut() -> f64, weights: &Record<f64>) -> Option<String> {
    let entries: Vec<(&str, f64)> = weights
        .entries()
        .filter(|(_, w)| **w > 0.0)
        .map(|(k, w)| (k, *w))
        .collect();
    let total = entries.iter().fold(0.0, |n, (_, w)| n + w);
    let mut r = rng() * total;
    for (k, w) in &entries {
        r -= w;
        if r <= 0.0 {
            return Some((*k).to_string());
        }
    }
    entries.last().map(|(k, _)| (*k).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::testing;

    fn weights(json: &str) -> Record<f64> {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn housegen_json_deserialises() {
        let c: HouseGenConfig =
            serde_json::from_str(&testing::public_file("content/housegen.json")).unwrap();
        assert_eq!(c.classes.len(), 7);
        assert_eq!(c.lots.get("small").unwrap().get("cottage"), Some(&3.0));
        assert!(c.floorings.is_some() && c.paving.is_some() && c.basement.is_some());
        assert_eq!(
            c.basement.as_ref().unwrap().chance,
            Chance::PerLot(weights(r#"{"small":0,"medium":0.45,"large":0.7}"#))
        );
        assert_eq!(c.windows.daylight, Some(0.5));
    }

    #[test]
    fn weighted_walks_entries_in_order() {
        let w = weights(r#"{"b":2,"a":0,"c":1}"#);
        // total 3: r = rng*3, "b" takes up to 2.
        assert_eq!(weighted(&mut || 0.0, &w).as_deref(), Some("b"));
        assert_eq!(weighted(&mut || 0.66, &w).as_deref(), Some("b"));
        assert_eq!(weighted(&mut || 0.67, &w).as_deref(), Some("c"));
        assert_eq!(weighted(&mut || 0.999, &w).as_deref(), Some("c"));
        assert_eq!(weighted(&mut || 0.5, &weights(r#"{"a":0}"#)), None);
    }

    #[test]
    fn weighted_golden() {
        // From `bun -e` on game/housegen.ts: the small lots' weights and a map with a zero weight.
        let c: HouseGenConfig =
            serde_json::from_str(&testing::public_file("content/housegen.json")).unwrap();
        let small = c.lots.get("small").unwrap();
        let odd = weights(r#"{"b":3,"a":2,"z":0,"c":1}"#);
        for (seed, want) in [
            (
                1.0,
                [
                    "bungalow",
                    "b",
                    "bungalow",
                    "c",
                    "townhouse",
                    "b",
                    "bungalow",
                    "a",
                    "cottage",
                    "c",
                    "bungalow",
                    "b",
                ],
            ),
            (
                7.0,
                [
                    "cottage",
                    "b",
                    "townhouse",
                    "a",
                    "bungalow",
                    "b",
                    "bungalow",
                    "b",
                    "bungalow",
                    "a",
                    "cottage",
                    "b",
                ],
            ),
            (
                4242.0,
                [
                    "bungalow",
                    "b",
                    "townhouse",
                    "a",
                    "bungalow",
                    "b",
                    "cottage",
                    "b",
                    "cottage",
                    "a",
                    "townhouse",
                    "a",
                ],
            ),
        ] {
            let mut r = client_base::noise::mulberry32(seed);
            let mut rng = || r.next();
            let got: Vec<String> = (0..6)
                .flat_map(|_| {
                    [
                        weighted(&mut rng, small).unwrap(),
                        weighted(&mut rng, &odd).unwrap(),
                    ]
                })
                .collect();
            assert_eq!(got, want, "seed {seed}");
        }
    }

    #[test]
    fn residents_key_forms() {
        assert_eq!(residents_key(None), "");
        assert_eq!(residents_key(Some(&Furnishing::Shell)), "shell");
        let mut r = Residents {
            couples: 1.0,
            adults: 0.0,
            children: 2.0,
            babies: 0.0,
            stages: None,
        };
        assert_eq!(
            residents_key(Some(&Furnishing::Residents(r.clone()))),
            "1.0.2.0"
        );
        r.stages = Some(vec!["teen".into(), "child".into()]);
        assert_eq!(
            residents_key(Some(&Furnishing::Residents(r))),
            "1.0.2.0.child+teen"
        );
    }
}
