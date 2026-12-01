//! Content shapes: skills, styles, careers, traits, socials, names, rules: a port of web/src/content/content.ts:401-753 (W0-014).

use crate::content_types_a::*;
use serde::{Deserialize, Serialize};

type Opt<T> = Option<T>;

/// A skill.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkillDef {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub description: String,
}

/// A colour the player can give an object (the parts its model paints). Visual only: price and effects stay the same.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectColorDef {
    pub id: String,
    pub label: String,
    pub color: String,
}

/// A sub-group of a buy category (shown as a chip when the category is open).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuyGroup {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Opt<bool>,
}

/// A catalog category.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuyCategory {
    pub id: String,
    pub label: String,
    /// Icon asset key for the catalog tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Opt<String>,
    /// Sub-groups shown as chips when the category is open; objects name theirs in `group`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub groups: Opt<Vec<BuyGroup>>,
    /// Its things belong in the garden (wishes for a room don't offer them); a group can say otherwise.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Opt<bool>,
}

/// `WallCoveringDef.finish`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WallFinish {
    Plaster,
    Wallpaper,
    Siding,
    Brick,
    Wood,
    Stone,
    Tile,
}

/// A wall covering (Build mode's paint): a finish (texture) tinted with a colour. Price per face.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WallCoveringDef {
    pub id: String,
    pub label: String,
    pub finish: WallFinish,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Opt<f64>,
}

/// What happens when a need runs out (sim-core `AccidentDef`); `story` reads "{a} …".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccidentDef {
    pub id: String,
    pub need: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub story: Opt<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feeling: Opt<String>,
}

/// When pupils are at school (content `life.school`, sim-core `SchoolRules`): from `start` (hour) for `hours`, on `days` (0 = Monday).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SchoolDef {
    pub start: f64,
    pub hours: f64,
    pub days: Vec<f64>,
}

/// A stage of life (content `life.stages`): from `from` years until the next stage's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifeStageDef {
    pub id: String,
    pub label: String,
    pub from: f64,
    /// The story's words when someone reaches it ("is an elder now").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub story: Opt<String>,
    /// How far hair greys at this stage (0..1).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grey_hair: Opt<f64>,
    /// Grown up (default: unless `baby` or `school`); a baby (lives in a crib); goes to school.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adult: Opt<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baby: Opt<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub school: Opt<bool>,
    /// Body size and head size for the stage (renderer).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub head: Opt<f64>,
    /// How much they stoop (0..1; elders).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stoop: Opt<f64>,
}

/// What a room is for, from the tags of what stands in it (sim-core `RoomKind`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomKindDef {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Opt<String>,
    /// Asset key of its icon (thought bubbles, Our home).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Opt<String>,
    pub tags: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub essentials: Opt<Vec<Vec<String>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Opt<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub exclusive: Opt<bool>,
    /// A room no kind's tags are offered in is of this kind if people pass through it (two doors or more, or stairs): a hallway.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub passage: Opt<bool>,
    /// Kept shut while someone is in it (a bathroom): others wait outside (sim-core `privacy.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private: Opt<bool>,
    /// A private room that's its people's own (a bedroom): whoever has a place in it comes and goes,
    /// its door keeps everyone else out (sim-core `privacy.rs`). Requires `private`, and can't be a
    /// `passage`; sim-core refuses either at load.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claimed: Opt<bool>,
}

/// `RoofStyleDef.shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RoofShape {
    Gable,
    Hip,
    Flat,
}

/// A roof style (Build mode's Roof tool): the shape and, for pitched roofs, the pitch in degrees.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoofStyleDef {
    pub id: String,
    pub label: String,
    pub shape: RoofShape,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pitch: Opt<f64>,
}

/// A roof colour (shingles).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoofColorDef {
    pub id: String,
    pub label: String,
    pub color: String,
}

/// `FenceStyleDef.kind`. `hedge`: a clipped hedge, drawn from the hedge model (no posts; a gate in it a wooden one).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FenceKind {
    Picket,
    Rails,
    Slats,
    Iron,
    Stone,
    Hedge,
}

/// A fence style (Build mode's Fence and Gate tools). Price per metre; a gate adds `build.gate`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FenceStyleDef {
    pub id: String,
    pub label: String,
    pub kind: FenceKind,
    pub color: String,
    /// Height in metres.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Opt<f64>,
}

/// The finishes a floor covering may have: each a texture of its own (`render/shared/house.ts` `FLOOR_MATERIALS`).
pub const FLOOR_FINISHES: [&str; 17] = [
    "wood",
    "whitewash",
    "tile",
    "carpet",
    "stone",
    "parquet",
    "checker",
    "hex",
    "terrazzo",
    "marble",
    "cork",
    "lino",
    "concrete",
    "pavers",
    "encaustic",
    "sisal",
    "laminate",
];

/// A floor covering (Build mode's Floor tool): a finish (texture) tinted with a colour. Price per tile.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloorCoveringDef {
    pub id: String,
    pub label: String,
    /// One of `FLOOR_FINISHES`.
    pub finish: String,
    pub color: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Opt<f64>,
}

/// `DoorStyleDef.leaf`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DoorLeaf {
    Panel,
    Oak,
    HalfGlass,
    Glass,
}

/// A door style: the leaf (`panel` painted, `oak` natural wood, `halfGlass`, `glass`) and its paint.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DoorStyleDef {
    pub id: String,
    pub label: String,
    pub leaf: DoorLeaf,
    /// Paint (or frame) colour; without one, front doors take the house's accent colour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub color: Opt<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Opt<f64>,
}

/// `WindowStyleDef.panes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Panes {
    Cross,
    Grid,
    Bar,
    Transom,
    None,
}

/// `WindowStyleDef.shutters`: `boolean | 'house'`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Shutters {
    Flag(bool),
    /// `"house"`: if the house's style has them.
    House(String),
}

/// A window style: opening heights (m), glazing bars and shutters outside (`house`: if the house's style has them).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowStyleDef {
    pub id: String,
    pub label: String,
    pub panes: Panes,
    pub sill: f64,
    pub head: f64,
    /// Wall left either side of the glazing (m).
    pub inset: f64,
    pub shutters: Shutters,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub price: Opt<f64>,
}

/// A work shift: when it starts, how many hours, on which days of the week (0 Monday).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shift {
    pub start: f64,
    pub hours: f64,
    pub days: Vec<f64>,
}

/// `CareerGrade.carAge`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CarAge {
    Old,
    Used,
    New,
}

/// A grade of every career (`careers.json` `grades`): a career's titles are its grades in order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CareerGrade {
    pub id: String,
    pub label: String,
    pub pay_per_hour: f64,
    pub skill_level: f64,
    /// How old the car a job at this grade calls for is (absent: used; sim-core `cars/looks.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub car_age: Opt<CarAge>,
}

/// A body households' cars come in (`careers.json` `carBodies`), in the renderer's order (`render/shared/cars.ts` `CARS`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CarBodyDef {
    pub id: String,
    /// For the story ("bought a new {car}").
    pub label: String,
    pub len: f64,
    pub wid: f64,
}

/// A track of a career category.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CareerTrack {
    pub id: String,
    pub label: String,
    pub titles: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pay_factor: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift: Opt<Shift>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub car: Opt<Rec<String>>,
}

/// A career category.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CareerCategory {
    pub id: String,
    pub label: String,
    pub icon: String,
    pub description: String,
    /// Pay against the grades' (sim-core `content.rs` `careers`); the tracks' shift, unless they have their own.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pay_factor: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shift: Opt<Shift>,
    /// The car its jobs call for: a body (`carBodies` id) from each grade on (grade id → body); a track's own instead.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub car: Opt<Rec<String>>,
    pub tracks: Vec<CareerTrack>,
}

/// `Economy.rent`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rent {
    pub weekday: f64,
    pub hour: f64,
    pub base: f64,
    pub per_tile: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bills_base: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bills_rate: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub per_resident: Opt<f64>,
}

/// `Economy.homePrice`: a home's price (`game/price.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomePrice {
    pub per_tile: f64,
    pub per_floor_tile: f64,
    pub furniture: f64,
    pub round: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_ref: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size_premium: Opt<f64>,
}

/// `Economy.savings`: what a household has saved (`game/wealth.ts`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Savings {
    pub base: f64,
    pub rate: f64,
    pub years_per_grade: f64,
    pub keep: f64,
}

/// The economy.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Economy {
    pub starting_funds: f64,
    /// Extra money to build with when a household starts on an empty lot (Living games).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty_lot_funds: Opt<f64>,
    pub currency: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rent: Opt<Rent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_price: Opt<HomePrice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub savings: Opt<Savings>,
}

/// `Partial<Economy>`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialEconomy {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub starting_funds: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub empty_lot_funds: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub currency: Opt<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rent: Opt<Rent>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub home_price: Opt<HomePrice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub savings: Opt<Savings>,
}

/// A trait.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TraitDef {
    pub id: String,
    pub label: String,
    pub description: String,
    pub icon: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conflicts: Opt<Vec<String>>,
}

/// A perk.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PerkDef {
    pub id: String,
    pub label: String,
    pub description: String,
    pub icon: String,
    pub cost: f64,
}

/// `GenderDef.pronouns`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pronouns {
    pub subject: String,
    pub object: String,
    pub possessive: String,
}

/// A gender.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GenderDef {
    pub id: String,
    pub label: String,
    pub pronouns: Pronouns,
}

/// An emotion.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EmotionDef {
    pub id: String,
    pub label: String,
    pub icon: String,
}

/// A social interaction.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialDef {
    pub id: String,
    pub label: String,
    pub category: String,
    pub icon: String,
}

/// `PhoneActionDef.meet`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Meet {
    Here,
    There,
}

/// Something to do on the phone (`phone.actions`; sim-core `phone.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneActionDef {
    pub id: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub icon: Opt<String>,
    /// With someone (texting, calling, inviting); without: on their own (scrolling).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub contact: Opt<bool>,
    /// After a yes: they come over (`here`) or the caller goes over (`there`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meet: Opt<Meet>,
}

/// What a routine block can be for (`activities`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActivityDef {
    pub id: String,
    pub label: String,
    pub icon: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Opt<Vec<String>>,
    /// Blocks name a skill to train.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Opt<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub social: Opt<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visit: Opt<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep: Opt<bool>,
}

/// `GoalDef.kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalKind {
    HasJob,
    JobLevel,
    Promoted,
    Skill,
    Friends,
    Partner,
    Funds,
    Own,
}

/// A goal.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalDef {
    pub id: String,
    /// With `{skill}`, `{n}`, `{category}` and `{object}`.
    pub label: String,
    pub icon: String,
    pub kind: GoalKind,
}

/// The planner's limits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlannerRules {
    pub max_minutes: f64,
    pub max_sleep_minutes: f64,
    pub max_goals: f64,
}

/// `Partial<PlannerRules>`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PartialPlannerRules {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_minutes: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_sleep_minutes: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_goals: Opt<f64>,
}

/// The names the game draws from.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Names {
    /// Every first name (used for genders without their own list).
    pub first: Vec<String>,
    /// First names per gender id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by_gender: Opt<Rec<Vec<String>>>,
    pub last: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub towns: Opt<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub streets: Opt<Vec<String>>,
    /// Names for each kind of world (`game/world.ts`), by its id.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worlds: Opt<Rec<WorldNames>>,
}

/// A kind of world's names: a town is a `start` and an `end`, a street a `streets` word and a `ways` word.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorldNames {
    pub start: Vec<String>,
    pub end: Vec<String>,
    pub streets: Vec<String>,
    pub ways: Vec<String>,
    /// One line about the place, shown when the world is made.
    pub taglines: Vec<String>,
}

/// The rules of making a character.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterRules {
    pub min_traits: f64,
    pub max_traits: f64,
    pub perk_points: f64,
    pub max_household: f64,
}

/// `ContentFile.roomRules`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomRulesDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub decor_by_category: Opt<Rec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lamp_tiles: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_tiles: Opt<f64>,
}

/// `ContentFile.life.adoption`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Adoption {
    pub cost: f64,
}

/// `ContentFile.life`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LifeDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_per_year: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_age: Opt<[f64; 2]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stages: Opt<Vec<LifeStageDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub adoption: Opt<Adoption>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retire_at: Opt<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub school: Opt<SchoolDef>,
}

/// `ContentFile.objectRules`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectRulesDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub free_rotation: Opt<Vec<String>>,
}

/// `ContentFile.phone`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actions: Opt<Vec<PhoneActionDef>>,
}

/// `ContentFile.dayRhythm`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DayRhythmDef {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sleep_tags: Opt<Vec<String>>,
}

/// The shape of a content file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContentFile {
    pub needs: Vec<NeedDef>,
    pub rules: CharacterRules,
    pub traits: Vec<TraitDef>,
    pub perks: Vec<PerkDef>,
    pub names: Names,
    pub genders: Vec<GenderDef>,
    pub emotions: Vec<EmotionDef>,
    pub socials: Vec<SocialDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub career_categories: Opt<Vec<CareerCategory>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub grades: Opt<Vec<CareerGrade>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub car_bodies: Opt<Vec<CarBodyDef>>,
    /// Its keys are listed in file order (`Content::bond_presets`).
    pub bond_presets: crate::js::Record<Json>,
    pub events: Rec<String>,
    pub objects: Vec<ObjectDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Opt<Vec<SkillDef>>,
    /// The palette of object colours; any other colour can be chosen too.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_colors: Opt<Vec<ObjectColorDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buy_categories: Opt<Vec<BuyCategory>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wall_coverings: Opt<Vec<WallCoveringDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub floor_coverings: Opt<Vec<FloorCoveringDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub door_styles: Opt<Vec<DoorStyleDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window_styles: Opt<Vec<WindowStyleDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fence_styles: Opt<Vec<FenceStyleDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roof_styles: Opt<Vec<RoofStyleDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub roof_colors: Opt<Vec<RoofColorDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_kinds: Opt<Vec<RoomKindDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accidents: Opt<Vec<AccidentDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub room_rules: Opt<RoomRulesDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub life: Opt<LifeDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub economy: Opt<PartialEconomy>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub object_rules: Opt<ObjectRulesDef>,
    /// Animation tags interactions can use as `anim` (the snapshot layout's `actions`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub animations: Opt<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub activities: Opt<Vec<ActivityDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub goals: Opt<Vec<GoalDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub planner: Opt<PartialPlannerRules>,
    /// Spoken lines per language, laid out like `content/voice/<lang>.json` (see `voice/lines.ts`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub voice: Opt<Rec<Json>>,
    /// How the language model is asked for lines, per language, laid out like `content/talk/<lang>.json` (see `talk/prompt.ts`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub talk: Opt<Rec<Json>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cooking: Opt<CookingRules>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Opt<Vec<ItemDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipes: Opt<Vec<RecipeDef>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Opt<PhoneDef>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub day_rhythm: Opt<DayRhythmDef>,
    /// Further content files (relative to this one), merged key by key.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub include: Opt<Vec<String>>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // floorings.test.ts "the content has a covering of every finish" is in content_index.rs; its other cases need game/floorings and game/town.
    #[test]
    fn the_content_file_deserialises() {
        let f: ContentFile = serde_json::from_str(crate::testing::merged_content()).unwrap();
        assert!(!f.traits.is_empty() && !f.socials.is_empty());
        assert!(
            f.floor_coverings
                .unwrap()
                .iter()
                .all(|c| FLOOR_FINISHES.contains(&c.finish.as_str()))
        );
    }
}
