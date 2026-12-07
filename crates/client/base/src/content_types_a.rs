//! Content shapes: needs, interactions, cooking, items, recipes, objects: a port of web/src/content/content.ts:1-400 (W0-013).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// Content's `Record<string, T>`: serde_json keeps no insertion order without `preserve_order`, so a sorted map.
pub type Rec<T> = BTreeMap<String, T>;

/// A JSON value the content leaves untyped.
pub type Json = Value;

/// A need (hunger, bladder, ...).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NeedDef {
    pub id: String,
    pub label: String,
    pub decay_per_hour: f64,
    /// The level residents like to keep it at: below it they see to it when convenient.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comfortable: Option<f64>,
    /// Asset key.
    pub icon: String,
}

/// `InteractionDef.pose`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Pose {
    Stand,
    Sit,
    Lie,
}

/// `InteractionDef.seatFacing`: from in front of the object (`front`, a screen) or from any side (`around`, a fire).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeatFacing {
    Front,
    Around,
}

/// Sold by someone at the object: label, animation and the sound played as it ends.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SelfServe {
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anim: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_sound: Option<String>,
}

/// Food to sit down with.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Eat {
    pub item: String,
    pub minutes: f64,
}

/// `InteractionDef.when`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum When {
    Open,
    Closed,
    Ripe,
}

/// `InteractionDef.leaves`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Leaves {
    Open,
    Closed,
    Picked,
}

/// `InteractionDef.workOn`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkOn {
    Dishes,
    Laundry,
    Washed,
    Dried,
}

/// `InteractionDef.makes`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Makes {
    Laundry,
    Washed,
    Dried,
    Ironed,
}

/// Cleans the floor: `amount` of dirt comes off every tile within `reach` (0: all of it).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Cleans {
    pub amount: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reach: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hard_floors: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outdoors: Option<bool>,
}

/// One thing an object offers its users (see the TS for every field).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct InteractionDef {
    pub id: String,
    pub label: String,
    pub minutes: f64,
    /// Need changes over the whole interaction (absent: none, like a crib's care, which is for the baby).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effects: Option<Rec<f64>>,
    /// Needs it fills for the baby lying in the object (cribs).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub care: Option<Rec<f64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pose: Option<Pose>,
    /// Sit on a free seat within this many metres of the object, if there is one (watching TV from the sofa).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat_near: Option<f64>,
    /// Only a seat that looks at the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seat_facing: Option<SeatFacing>,
    /// Share (0..1) of the use's need gains that nearby residents get too (hearing the TV while eating).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broadcast: Option<f64>,
    /// How far (m) that carries outside the same room.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub broadcast_range: Option<f64>,
    /// Used standing on the object, not in front of it (a shower): in on its centre, facing out.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inside: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autonomous: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tags: Option<Vec<String>>,
    /// Skill levels gained per hour.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skills: Option<Rec<f64>>,
    /// Money charged from household funds each time it's used.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
    /// What it costs instead on a public lot (sim-core `Interaction::cost_at`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub public_cost: Option<f64>,
    /// Skill that makes this interaction better (bigger need gains per level).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    /// Feeling granted when finished (if the Sim has at least `feelingMinSkill` in `skill`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feeling: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub feeling_min_skill: Option<f64>,
    /// Animation tag (one of the content's `animations`) the renderer shows while a Sim uses it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anim: Option<String>,
    /// Only offered while the seat faces a table it tucks under (`seatAt`): dining at a table.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub needs_table: Option<bool>,
    /// Things a working object on the same plot must provide (`ObjectDef.provides`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub requires: Option<Vec<String>>,
    /// Sold by someone at the object (sim-core `staff.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub self_serve: Option<SelfServe>,
    /// What it `requires` is fetched first, with this interaction (by id) of what provides it on the plot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fetch: Option<String>,
    /// Takes every slot of the object.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub whole: Option<bool>,
    /// Starts this recipe (`recipes` id).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    /// Food to sit down with.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eat: Option<Eat>,
    /// Only offered while the object is open or closed, or its crop ripe.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
    /// Opens or closes the object as the use starts, and leaves it so; or picks its crop.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leaves: Option<Leaves>,
    /// A tag: what follows when it finishes (toilets: `handwash`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
    /// A spare bed's night (a sofa bed's).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub spare: Option<bool>,
    /// The baby's place in a crib: only a baby takes it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baby: Option<bool>,
    /// Grade points for a full use: only pupils do homework.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub homework: Option<f64>,
    /// The life stages (`life.stages` ids) that may take it, else its recipe's, else its object's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stages: Option<Vec<String>>,
    /// Only started between these hours of the day (`[from, to]`, past midnight when `from` > `to`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hours: Option<(f64, f64)>,
    /// Only under open sky: the object stands outside.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sky: Option<bool>,
    /// Only with something to work on (sim-core `content::WorkOn`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work_on: Option<WorkOn>,
    /// Puts a load in a machine that runs on its own (the object's `runs`): only while it's empty.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loads: Option<bool>,
    /// Takes the load out of a machine once its run is done: only then.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unloads: Option<bool>,
    /// Leaves the household a load of washing to work on next, as the use ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub makes: Option<Makes>,
    /// Cleans the floor (sim-core `sweep.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cleans: Option<Cleans>,
    /// An item carried in the arms on the way to it: only shown, the snapshot's `held`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brings: Option<String>,
    /// An item held in the hands while it's done: only shown, as `brings`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub holds: Option<String>,
    /// A game for two, at an object with two places (sim-core `partners.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub partner: Option<bool>,
    /// With `partner`: the use the player's order does instead with nobody free to play.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alone: Option<String>,
    /// Done behind a shut door (sim-core `privacy.rs`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub private: Option<bool>,
    /// Where partners try for a baby: started only by the social, never from the object's menu.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conceive: Option<bool>,
    /// What it sounds like while it lasts: a world sound by key, or `none`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    /// A sound played once as it ends.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub end_sound: Option<String>,
}

/// How cooking, eating and washing up go (content `cooking`; sim-core `cooking::CookingRules`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CookingRules {
    /// The kinds of station (objects' `stations` and recipe steps' `at` name them).
    pub stations: Option<Vec<String>>,
    pub spoil_hours: Option<f64>,
    pub stored_spoil_hours: Option<f64>,
    pub eat_minutes: Option<f64>,
    pub dishes_minutes: Option<f64>,
    pub carry_dishes: Option<f64>,
    pub leftover_preference: Option<f64>,
    pub feed_family: Option<f64>,
    pub hungry_below: Option<f64>,
    pub invited_boost: Option<f64>,
    pub invite_minutes: Option<f64>,
    pub station_wait_minutes: Option<f64>,
    pub dirty_dirt_per_hour: Option<f64>,
    pub skip_penalty: Option<f64>,
    pub seat_tags: Option<Vec<String>>,
    pub seat_avoid: Option<Vec<String>>,
    /// Height (m) of a station's top without a `surface` (where the board or pan is drawn).
    pub default_surface_height: Option<f64>,
    pub serve_range: Option<f64>,
    pub eat_label: Option<String>,
    pub eat_tags: Option<Vec<String>>,
    pub eat_anim: Option<String>,
    pub dishes_label: Option<String>,
    pub dishes_tags: Option<Vec<String>>,
    pub dishes_anim: Option<String>,
    pub dishes_interest: Option<f64>,
    /// Clearing away: scraping food off one thing (into a `bin`, else at the sink).
    pub scrape_minutes: Option<f64>,
    pub scrape_anim: Option<String>,
    /// Putting an armful of clean things away, at the nearest of `putAwayAt` (default `prep`).
    pub put_away_minutes: Option<f64>,
    pub put_away_anim: Option<String>,
    pub put_away_at: Option<Vec<String>>,
}

/// `ItemDef.hold`: carried in one hand (a plate) or both (a pot).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hold {
    Hand,
    Both,
}

/// Something residents carry or put down (content `items`): ingredients, a pot of stew, a plate.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ItemDef {
    pub id: String,
    pub label: String,
    /// Asset key of its model (`item.*`).
    pub model: Option<String>,
    pub hold: Option<Hold>,
    /// Taking a serving gives one of these (a pot's servings are plates).
    pub serving: Option<String>,
    /// What's left once it's eaten up (a dirty pot).
    pub empty_as: Option<String>,
    /// Needs washing up.
    pub dirty: Option<bool>,
    pub radius: Option<f64>,
}

/// One step of a recipe: at one of the stations `at`, for `minutes`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeStep {
    pub label: Option<String>,
    pub at: Vec<String>,
    pub minutes: f64,
    pub anim: Option<String>,
    /// Another `anim` at some of its stations (`{oven: 'bake'}`).
    pub anim_at: Option<Rec<String>>,
    /// Done without when the home has no such station.
    pub optional: Option<bool>,
    /// What the cook carries away from it (an item id).
    pub holds: Option<String>,
    /// What it sounds like, over the station's (`ObjectDef.sounds`).
    pub sound: Option<String>,
}

/// Something to cook (content `recipes`; sim-core `cooking::RecipeDef`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RecipeDef {
    pub id: String,
    pub label: String,
    /// The dish it serves (an item id).
    pub item: String,
    pub servings: Option<(f64, f64)>,
    pub cost_per_serving: Option<f64>,
    /// What eating one serving gives.
    pub effects: Option<Rec<f64>>,
    pub eat_feeling: Option<String>,
    /// The cook eats it straight away (a sandwich).
    pub eat_now: Option<bool>,
    pub eat_minutes: Option<f64>,
    /// Cooked and served outdoors (a barbecue).
    pub outdoor: Option<bool>,
    pub steps: Vec<RecipeStep>,
    /// The life stages that may cook it, for interactions without `stages` of their own.
    pub stages: Option<Vec<String>>,
}

/// Where a lamp's shade sends its light (content `light.aim`; see `ObjectDef.light`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LightAim {
    Down,
    Up,
    Out,
    Ceiling,
}

/// What kind of top a surface is (sim-core `content::SurfaceKind`): which seats tuck under it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceKind {
    Table,
    Bar,
    Counter,
    Desk,
    Low,
    Shelf,
}

/// `ObjectDef.places` entry: each slot's place and the way its user faces.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Place {
    pub at: (f64, f64),
    pub facing: Option<f64>,
}

/// `ObjectDef.staff`: someone serves here on a public lot.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Staff {
    pub at: (f64, f64),
    pub hours: (f64, f64),
    pub uniform: Option<String>,
}

/// `VehicleDef.kind`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VehicleKind {
    Bike,
    Scooter,
}

/// `ObjectDef.vehicle`: something to ride (sim-core `ride.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Vehicle {
    pub kind: VehicleKind,
    pub speed: f64,
    #[serde(default)]
    pub stages: Option<Vec<String>>,
    #[serde(default)]
    pub min_ride: Option<f64>,
    #[serde(default)]
    pub roads_only: Option<bool>,
    #[serde(default)]
    pub reach: Option<(f64, f64, f64)>,
}

/// `light.while`: one animation or a list of them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    One(String),
    Many(Vec<String>),
}

/// `ObjectDef.light`: gives light at night (lamps, lanterns).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Light {
    pub range: Option<f64>,
    pub intensity: Option<f64>,
    pub height: Option<f64>,
    pub at: Option<(f64, f64)>,
    pub tiles: Option<f64>,
    pub switch: Option<bool>,
    pub fire: Option<bool>,
    pub aim: Option<LightAim>,
    /// Lit only while someone does one of these animations at an object on its tiles.
    #[serde(rename = "while")]
    pub while_: Option<OneOrMany>,
}

/// `ObjectDef.runs`: a machine that runs on its own (sim-core `machines.rs`).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Runs {
    pub minutes: f64,
    pub sound: Option<String>,
}

/// `ObjectDef.layer`: where it goes (sim-core `content::Layer`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    Floor,
    Wall,
    Ceiling,
    Rug,
    Surface,
}

/// `ObjectDef.stair`: a straight flight (the default) or a spiral.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StairShape {
    Flight,
    Spiral,
}

/// `ObjectDef.surface`: a top small things stand on.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Surface {
    pub height: f64,
    pub kind: Option<SurfaceKind>,
    pub inset: Option<f64>,
    pub size: Option<(f64, f64)>,
    pub at: Option<(f64, f64)>,
    pub dressed: Option<bool>,
}

/// `ObjectDef.approach`: where it is used from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Approach {
    Front,
    Around,
    Side,
    Behind,
    /// Not in the TS union, but the content (sauna cabin) and the sim (`Approach::Door`) use it.
    Door,
}

/// `Seat.facing`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeatFront {
    Front,
    Back,
}

/// `Seat.legs`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Legs {
    Down,
    Out,
}

/// `Seat.pedals`: what the feet turn.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Pedals {
    pub height: f64,
    pub forward: Option<f64>,
    pub crank: f64,
}

/// `ObjectDef.seat` (renderer only): where the hips sit and how.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Seat {
    pub height: f64,
    pub forward: Option<f64>,
    pub facing: Option<SeatFront>,
    pub legs: Option<Legs>,
    pub recline: Option<f64>,
    pub pedals: Option<Pedals>,
}

/// `Stand.motion`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StandMotion {
    Bounce,
    Buzz,
}

/// `ObjectDef.stand` (renderer only): used standing up on it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Stand {
    pub height: f64,
    pub motion: Option<StandMotion>,
}

/// `Held.grip`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Grip {
    Bar,
    Pair,
    Guitar,
    Pole,
}

/// `Held.part`: one node name or several.
pub type HeldPart = OneOrMany;

/// `ObjectDef.held` (renderer only): what residents hold while they use it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Held {
    pub part: HeldPart,
    pub grip: Grip,
}

/// An object residents can place and use.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ObjectDef {
    pub id: String,
    pub name: String,
    /// Asset key of the 3D model.
    pub model: String,
    /// Asset key of the catalog icon.
    pub icon: Option<String>,
    pub footprint: Option<(f64, f64)>,
    pub interactions: Vec<InteractionDef>,
    /// Buy-mode price; objects without one aren't sold.
    pub price: Option<f64>,
    /// Buy-mode category id.
    pub category: Option<String>,
    /// Decor points it gives its room (default: by category).
    pub decor: Option<f64>,
    /// Group within the category (one of its `groups`).
    pub group: Option<String>,
    pub description: Option<String>,
    /// Sims that can use it at once.
    pub slots: Option<f64>,
    /// Each slot's place.
    pub places: Option<Vec<Place>>,
    /// Things it provides while it works (interactions `requires`).
    pub provides: Option<Vec<String>>,
    /// Someone serves here on a public lot.
    pub staff: Option<Staff>,
    /// Something to ride (sim-core `ride.rs`).
    pub vehicle: Option<Vehicle>,
    /// Can only be placed outdoors (trees, flower beds, ponds).
    pub outdoors: Option<bool>,
    /// How far a tree's crown reaches out from its middle (m).
    pub crown: Option<f64>,
    /// The household's own (a wardrobe, a dresser): visitors don't use it.
    pub private: Option<bool>,
    /// A flight of stairs to the storey above (sim-core `storeys.rs`).
    pub stairs: Option<bool>,
    /// The stair's shape (`stairs` only).
    pub stair: Option<StairShape>,
    /// Gives light at night (lamps, lanterns).
    pub light: Option<Light>,
    /// What's done at it sounds like this, by animation tag (over a window, `shut`: drawn or opened).
    pub sounds: Option<Rec<String>>,
    /// How what's done at it is done, by animation tag (renderer only): a manner of `client-scene`'s
    /// `characters::actions::MANNERS` over the tag's own clips (`"how": {"bake": "low"}`).
    pub how: Option<Rec<String>>,
    /// A world sound it makes by itself, used or not, while its lot is looked at.
    pub ambient: Option<String>,
    /// With `ambient`: it sounds only while a use on its tiles sounds like this.
    pub ambient_while: Option<String>,
    /// A machine that runs on its own (sim-core `machines.rs`).
    pub runs: Option<Runs>,
    /// Turns freely (at any angle, for looks).
    pub free_rotation: Option<bool>,
    /// Where it goes (sim-core `content::Layer`).
    pub layer: Option<Layer>,
    /// On a wall: it belongs over a window (curtains, blinds).
    pub over_window: Option<bool>,
    /// On the floor: as tall as the wall (a wardrobe, a fireplace).
    pub fills_wall: Option<bool>,
    /// From the ceiling: hangs low enough to walk into (a hanging plant).
    pub hangs_low: Option<bool>,
    /// From the ceiling: hangs at head height (a chandelier, a low pendant).
    pub head_height: Option<bool>,
    /// Tiles beside its own it reaches over at head height, as `[right, front]` tiles from it.
    pub overhang: Option<Vec<(f64, f64)>>,
    /// On the floor: built to stand back to a wall.
    pub against_wall: Option<bool>,
    /// Bunk beds: the second slot lies on the upper bunk.
    pub bunk: Option<bool>,
    /// Bunk beds: the life stages that may take the upper bunk.
    pub upper_stages: Option<Vec<String>>,
    /// The life stages that may use it, for interactions without `stages` of their own.
    pub stages: Option<Vec<String>>,
    /// A top small things stand on.
    pub surface: Option<Surface>,
    /// Things on the `surface` layer: the radius (m) of the disc they take on their host's top.
    pub radius: Option<f64>,
    /// Where it is used from.
    pub approach: Option<Approach>,
    /// Seats: the kinds of surface they tuck under.
    pub seat_at: Option<Vec<SurfaceKind>>,
    /// Seats (renderer only).
    pub seat: Option<Seat>,
    /// Used standing up on it (renderer only).
    pub stand: Option<Stand>,
    /// What residents hold while they use it (renderer only).
    pub held: Option<Held>,
    /// Cooking stations it is (`cooking.stations`).
    pub stations: Option<Vec<String>>,
    /// Keeps leftovers (fridges).
    pub stores: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Value {
        serde_json::from_str(crate::testing::merged_content()).unwrap()
    }

    fn list<T: serde::de::DeserializeOwned>(c: &Value, key: &str) -> Vec<T> {
        serde_json::from_value(c[key].clone()).unwrap_or_else(|e| panic!("{key}: {e}"))
    }

    #[test]
    fn the_content_arrays_deserialise() {
        let c = content();
        let needs: Vec<NeedDef> = list(&c, "needs");
        let objects: Vec<ObjectDef> = list(&c, "objects");
        let items: Vec<ItemDef> = list(&c, "items");
        let recipes: Vec<RecipeDef> = list(&c, "recipes");
        let cooking: CookingRules = serde_json::from_value(c["cooking"].clone()).unwrap();
        assert_eq!(needs.len(), c["needs"].as_array().unwrap().len());
        assert_eq!(objects.len(), c["objects"].as_array().unwrap().len());
        assert_eq!(items.len(), c["items"].as_array().unwrap().len());
        assert_eq!(recipes.len(), c["recipes"].as_array().unwrap().len());
        assert!(needs.iter().all(|n| !n.id.is_empty() && !n.icon.is_empty()));
        // Lamps, trees, rugs and the like have no interactions in the content.
        assert!(objects.iter().all(|o| !o.id.is_empty()));
        assert!(objects.iter().any(|o| !o.interactions.is_empty()));
        assert!(recipes.iter().all(|r| !r.steps.is_empty()));
        assert_eq!(
            cooking.stations,
            serde_json::from_value(c["cooking"]["stations"].clone()).unwrap()
        );
    }

    #[test]
    fn values_match_the_json() {
        let c = content();
        let needs: Vec<NeedDef> = list(&c, "needs");
        let n = &c["needs"][0];
        assert_eq!(needs[0].id, n["id"].as_str().unwrap());
        assert_eq!(needs[0].decay_per_hour, n["decayPerHour"].as_f64().unwrap());
        let recipes: Vec<RecipeDef> = list(&c, "recipes");
        let r = &c["recipes"][0];
        assert_eq!(recipes[0].item, r["item"].as_str().unwrap());
        assert_eq!(
            recipes[0].steps[0].minutes,
            r["steps"][0]["minutes"].as_f64().unwrap()
        );
        let items: Vec<ItemDef> = list(&c, "items");
        assert_eq!(items[0].label, c["items"][0]["label"].as_str().unwrap());
        let objects: Vec<ObjectDef> = list(&c, "objects");
        assert_eq!(objects[0].price, c["objects"][0]["price"].as_f64());
        assert_eq!(
            objects[0].interactions[0].minutes,
            c["objects"][0]["interactions"][0]["minutes"]
                .as_f64()
                .unwrap_or(0.0)
        );
    }

    #[test]
    fn unknown_keys_are_tolerated_and_optionals_default() {
        let n: NeedDef = serde_json::from_str(
            r#"{"id":"a","label":"A","decayPerHour":1.5,"icon":"i","extra":1}"#,
        )
        .unwrap();
        assert_eq!(n.comfortable, None);
        assert_eq!(n.decay_per_hour, 1.5);
        let l: Light = serde_json::from_str(r#"{"while":["stir","bake"]}"#).unwrap();
        assert_eq!(
            l.while_,
            Some(OneOrMany::Many(vec!["stir".into(), "bake".into()]))
        );
    }
}
