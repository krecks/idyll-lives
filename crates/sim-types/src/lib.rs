//! The simulation's words the client speaks too: the enums of the content files and of the wire
//! (commands, the world and the HUD's updates) that sim-core and the client both read or write, and
//! the clock and limits the client keeps time and checks by, each written once. Only what is the
//! same on both sides, to the variant: the shapes whose numbers differ (the client's `f64` against
//! the simulation's integers and `f32`) stay each side's. Re-exported where each side had its own
//! (`sim_core::content::Pose`, `client_base::content_types_a::Pose`).
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeAxis {
    H,
    V,
    /// Diagonal `/` across tile `(x, z)`: from corner `(x, z)` to `(x + 1, z + 1)`.
    Dp,
    /// Diagonal `\` across tile `(x, z)`: from corner `(x, z + 1)` to `(x + 1, z)`.
    Dn,
}

impl EdgeAxis {
    /// The diagonal direction, for `dp` / `dn`.
    pub fn diagonal(self) -> Option<DiagDir> {
        match self {
            EdgeAxis::Dp => Some(DiagDir::Dp),
            EdgeAxis::Dn => Some(DiagDir::Dn),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum EdgeKind {
    Wall,
    /// A door in a wall (Sims walk through).
    Door,
    /// A window in a wall (Sims can't pass).
    Window,
    /// No wall: tears down a wall, door, window, fence or gate.
    Open,
    /// A garden fence (blocks walking, makes no rooms); `style` is a fence style.
    Fence,
    /// A gate (walked through); `style` is a fence style.
    Gate,
}

/// What a resident can do with an item (`Command::UseItem`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemAction {
    Eat,
    Clear,
}

/// Which way a diagonal wall runs across its tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DiagDir {
    /// `/`: from corner `(x, z)` to `(x + 1, z + 1)`.
    Dp,
    /// `\`: from corner `(x, z + 1)` to `(x + 1, z)`.
    Dn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Axis {
    /// Edge runs along x (horizontal, on a `z` grid line).
    X,
    /// Edge runs along z (vertical, on an `x` grid line).
    Z,
}

/// What a porch piece is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PieceKind {
    Post,
    Canopy,
    Step,
}

impl PieceKind {
    /// What it is called in a refusal (`porches.rs`).
    pub fn name(self) -> &'static str {
        match self {
            PieceKind::Post => "porch post",
            PieceKind::Canopy => "porch canopy",
            PieceKind::Step => "step platform",
        }
    }
}

/// How a game treats money for building: chosen once per game.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameMode {
    /// The residents earn the money: build and buy are paid from household funds.
    #[default]
    Living,
    /// Building is free: build and buy cost nothing (selling brings nothing back), and the
    /// player's home pays no rent or bills.
    Creative,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoneWhy {
    Died,
    MovedAway,
}

/// What kind of way a road is (`RoadPlan.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RoadKind {
    #[default]
    Street,
    Lane,
    /// Between areas: where cars drive fast.
    Country,
    /// Two metres wide, on foot only.
    Trail,
    /// Two lanes each way about a median: a city's main road.
    Avenue,
    /// One of a motorway's two carriageways (one-way, two lanes): cars only, joined only by ramps.
    Motorway,
    /// One lane onto the motorway or off it (one-way): cars only.
    Ramp,
}

impl RoadKind {
    /// Whether it's the motorway's, grade separated: a carriageway or a ramp (no walkers).
    /// Nobody on foot is on it, no car comes onto it but at its ends (no
    /// driveway, bay or kerb: `Road::enterable`), and it has a level of its own
    /// (`Graph::layer_at`).
    pub fn separated(self) -> bool {
        matches!(self, RoadKind::Motorway | RoadKind::Ramp)
    }

    /// Whether cars go only one way along it, whatever its `OneWay` says: a motorway's carriageway, a ramp. Nobody comes the other way there.
    pub fn oneway_always(self) -> bool {
        matches!(self, RoadKind::Motorway | RoadKind::Ramp)
    }

    /// Whether its width takes in sidewalks: a street's, a lane's, an
    /// avenue's. Not a country road (its verge), a trail, nor the motorway (its shoulders): their
    /// kerbs are their edges (`cars::kerb_of`).
    pub fn has_sidewalk(self) -> bool {
        !matches!(
            self,
            RoadKind::Country | RoadKind::Trail | RoadKind::Motorway | RoadKind::Ramp
        )
    }

    /// Whether cars on it speed up and slow down as cars do, each at a speed of its own
    /// (`cars::Car::speed`): an avenue, a motorway and a ramp. Every classic town's roads are none
    /// of them: there each car keeps to its way's timing as it always did.
    pub fn fast(self) -> bool {
        matches!(self, RoadKind::Avenue | RoadKind::Motorway | RoadKind::Ramp)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AreaKind {
    #[default]
    Hamlet,
    Countryside,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Pose {
    #[default]
    Stand,
    Sit,
    Lie,
}

impl Pose {
    /// Stable numeric code used in the render snapshot.
    pub fn code(self) -> f32 {
        match self {
            Pose::Stand => 0.0,
            Pose::Sit => 1.0,
            Pose::Lie => 2.0,
        }
    }
}

/// Which seats a `seatNear` use takes (content `seatFacing`): one that looks at the thing from
/// in front of it (`front`: a screen) or from any side (`around`: a fire).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SeatFacing {
    Front,
    Around,
}

/// What kind of top a surface is: which seats tuck under it (content `surface.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SurfaceKind {
    Table,
    Bar,
    Counter,
    Desk,
    Low,
    Shelf,
}

impl SurfaceKind {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "table" => Self::Table,
            "bar" => Self::Bar,
            "counter" => Self::Counter,
            "desk" => Self::Desk,
            "low" => Self::Low,
            "shelf" => Self::Shelf,
            _ => return None,
        })
    }

    /// Its bit in `ObjectDef::seat_at`.
    pub fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// Where an object is used from (content `approach`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Approach {
    /// The tile centred in front of it (`ObjectInstance::front_tile`).
    #[default]
    Front,
    /// Any free tile beside it, the front first (chairs pushed under a table).
    Around,
    /// Its seats and beds got onto from the side (`surface::seat_approach`): beside the slot (a
    /// bed beside its sleeper's middle; an upper bunk from the front), else the front. Used standing, from the front.
    Side,
    /// Its seat behind the work (a desk's chair, a drum kit's throne): from behind the slot, else
    /// beside it, else the front.
    Behind,
    /// Got into through a door in its front (a sauna cabin): as `Front`, and its `places` too
    /// are come to from the tile in front, never round the back through its walls.
    Door,
}

/// Where an object goes (content `layer`). Things on a wall, the ceiling or the floor's surface
/// (rugs) take no floor space: residents walk under and over them, furniture stands in front of,
/// under or on them, and only things on the same layer can't overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Layer {
    /// Furniture: stands on its tiles and blocks them.
    #[default]
    Floor,
    /// Hangs on a wall (its back edge must be a wall or a window): pictures, shelves, sconces.
    Wall,
    /// Hangs from the ceiling of a room (indoors only): pendant lamps, fans.
    Ceiling,
    /// Lies flat on the floor: rugs.
    Rug,
    /// Stands on another object's `surface` (a table, counter, shelf): vases, books, lamps.
    Surface,
}

impl Layer {
    /// Off the furniture layer: it takes no floor space.
    pub fn mounted(self) -> bool {
        self != Layer::Floor
    }

    /// Whether a thing on this layer turns freely by default (content `freeRotation` unset): on a surface always;
    /// else 1×1 (`one_tile`) things but on a wall (it hangs square to it), filling one (its back on it) or reaching
    /// over a tile beside it (`overhang`: its tiles turn in quarter turns). Bigger things keep to the grid: turned
    /// between, they would stand over tiles not theirs. The simulation and Build mode both ask this.
    pub fn turns_freely(self, one_tile: bool, fills_wall: bool, overhang: bool) -> bool {
        self == Layer::Surface || self != Layer::Wall && one_tile && !fills_wall && !overhang
    }
}

/// What kind of thing is ridden (content `vehicle.kind`): how the rider is drawn on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum VehicleKind {
    /// Sitting and pedalling.
    Bike,
    /// Standing on its deck.
    Scooter,
}

/// Something a use works on (content `workOn`), which must be there for it to start.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum WorkOn {
    /// Dirty dishes or food gone off, the household's, to clear away (`ItemInstance::to_clear`).
    Dishes,
    /// A load of the household's dirty washing (`Household::laundry`, content `laundry`): the
    /// use washes it, and it waits to be dried (`Washed`).
    Laundry,
    /// A load the household washed, wet (`Household::laundry[1]`): the use dries it (a dryer, a
    /// washing line).
    Washed,
    /// A load dried (`Household::laundry[2]`): the use folds it (or irons it, and `makes` it
    /// `Ironed`).
    Dried,
    /// A load ironed (`Household::laundry[3]`): clothes pressed, put on a few at a time as
    /// residents dress at home (`LaundryRules::pressed`). Nothing works on it: a use only
    /// `makes` it.
    Ironed,
}

impl WorkOn {
    pub const ALL: [WorkOn; 5] = [
        WorkOn::Dishes,
        WorkOn::Laundry,
        WorkOn::Washed,
        WorkOn::Dried,
        WorkOn::Ironed,
    ];

    /// Its bit in a mask of what there is to work on (`world::work_waiting`).
    pub fn bit(self) -> u8 {
        1 << self as u8
    }

    /// What there is none of, as the player is told.
    pub fn none(self) -> &'static str {
        match self {
            WorkOn::Dishes => "there are no dishes to wash",
            WorkOn::Laundry => "there's no washing to do",
            WorkOn::Washed => "there's no washed laundry to dry",
            WorkOn::Dried => "there's no dry laundry to fold",
            WorkOn::Ironed => "there are no pressed clothes",
        }
    }

    /// Which of a household's loads of washing it is (`Household::laundry`): dirty, washed,
    /// dried, ironed. None for the dishes.
    pub fn load(self) -> Option<usize> {
        match self {
            WorkOn::Dishes => None,
            WorkOn::Laundry => Some(0),
            WorkOn::Washed => Some(1),
            WorkOn::Dried => Some(2),
            WorkOn::Ironed => Some(3),
        }
    }
}

/// How a stair is shaped (content `stair`, see `ObjectDef::stair`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StairShape {
    /// A straight flight, one tile wide: entered from the tile in front of its bottom step.
    #[default]
    Flight,
    /// A spiral in a square footprint: its steps wind round the square, and it is walked onto
    /// from any side.
    Spiral,
}

/// How old a household's car is, by the grade of the job it fits (`grades[].carAge`): a better,
/// newer car higher up the ladder.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CarAge {
    Old,
    /// Neither old nor new (every car before cars fitted the job).
    #[default]
    Used,
    New,
}

impl CarAge {
    /// As the renderer has it (`CarAge`): 0 old, 1 used, 2 new.
    pub fn index(self) -> u8 {
        match self {
            CarAge::Old => 0,
            CarAge::Used => 1,
            CarAge::New => 2,
        }
    }

    pub fn is_used(&self) -> bool {
        *self == CarAge::Used
    }
}

/// After a yes, who goes where (`phone.actions[].meet`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Meet {
    /// The contact comes over to the caller's home (an invitation).
    Here,
    /// The caller goes over to the contact's home.
    There,
}

/// What shaping the land costs (`build.land`): the page works out a stroke's price from these and
/// the simulation charges it (`Command::ShapeLand`). `earth` is a cubic metre of earth raised or
/// lowered by the brushes, `mountain` one raised or lowered by the peak, range and level tools
/// (cheap: a range is a lot of earth); the rest are a square metre: of `water` made, and of
/// `woods`, `meadow` or `fields` planted, or of cover `clear`ed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LandPrices {
    pub earth: f64,
    pub mountain: f64,
    pub water: f64,
    pub woods: f64,
    pub meadow: f64,
    pub fields: f64,
    pub clear: f64,
}

impl Default for LandPrices {
    fn default() -> Self {
        Self {
            earth: 3.0,
            mountain: 0.02,
            water: 2.0,
            woods: 6.0,
            meadow: 1.0,
            fields: 2.0,
            clear: 1.5,
        }
    }
}

/// Why a thing can't stand somewhere on a surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Misfit {
    /// Nothing with a top under it.
    NoTop,
    /// It would hang over a top's edge (or into the margin along it).
    OverEdge,
    /// Something else stands there.
    Crowded,
}

// ---- The simulation's clock and limits, which the client keeps time and checks by ----

/// Fixed simulation rate in ticks per real second (at normal speed; 60 from 0.7.0 to 0.11.1, 20
/// before).
pub const TICKS_PER_SECOND: u32 = 20;
/// Ticks in a game minute (75 from 0.7.0 to 0.11.1, 20 before): a game minute is a second and a
/// quarter at normal speed, a game day 30 real minutes. The clock counts these whole ticks (see
/// `clock.rs`); `MINUTES_PER_TICK` is only for durations.
pub const TICKS_PER_MINUTE: u64 = 25;
/// How many times as fast as real time the traffic's clock runs (drive time): a vehicle's speed of
/// so many m a second is so many m a second of drive time, `DRIVE_SCALE` times that a real second,
/// and everything that times how vehicles move and take turns (a route's timing, look-aheads,
/// claims, jams, the lights) goes by it, so they keep in step. At real speeds against the 48× game
/// clock a drive across a big world took two game hours; at 4 it takes about half an hour.
pub const DRIVE_SCALE: f32 = 4.0;
/// How fast residents walk (m a real second at normal speed).
pub const WALK_PACE: f32 = 1.5;
/// Ticks simulated per real step (one step = 1 / TICKS_PER_SECOND seconds) for each speed:
/// paused, normal, fast, faster, and super speed's most. Super speed runs as many ticks of a
/// step as the machine has time for, up to its most (`World::advance_more`): 60 while it's quiet
/// at home, `SUPER_BUSY` the rest of the time.
pub const TICKS_PER_STEP: [u32; 5] = [0, 1, 3, 10, 60];
pub const MAX_SPEED: u8 = 4;
/// Super speed: up to 30× (`SUPER_BUSY`), and up to 60× while the player's household is all
/// asleep or out with nothing to see to (`World::calm`). Gone to by itself as the household falls
/// quiet (`World::auto_fast`), it drops back to the speed chosen before it when that ends
/// (`World::resume_speed`); picked by the player, it stays.
pub const SUPER_SPEED: u8 = 4;
/// The highest top (centimetres) a door or window may have: just under the ceiling.
pub const MAX_HEAD: u16 = 270;
/// The lowest top of a door (centimetres): people walk through it.
pub const MIN_DOOR_HEAD: u16 = 180;
/// The least height (centimetres) of a window, sill to top.
pub const MIN_WINDOW: u16 = 30;
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalKind {
    /// Have a job (in `category`, if set).
    HasJob,
    /// Reach job level `target` (1 = the first grade).
    JobLevel,
    /// One promotion from where they are now.
    Promoted,
    /// Reach `target` in `skill`.
    Skill,
    /// Have `target` friends (friendship 50+).
    Friends,
    /// Have a partner.
    Partner,
    /// Household funds of `target` dollars.
    Funds,
    /// Have `object` at home (saving up to `target`, its price).
    Own,
}

/// How fast residents age (a per-game option): `Off` nobody does; the others scale content
/// `life.daysPerYear` (the *Normal* speed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lifespan {
    Off,
    Short,
    #[default]
    Normal,
    Long,
}

impl Lifespan {
    /// Game days per year of age (`None`: nobody ages).
    pub fn days_per_year(self, normal: f32) -> Option<f32> {
        match self {
            Lifespan::Off => None,
            Lifespan::Short => Some(normal * 0.5),
            Lifespan::Normal => Some(normal),
            Lifespan::Long => Some(normal * 2.0),
        }
    }
}

/// An event reference with this bit set names a former resident (`World::former`, the rest of
/// the bits its index) rather than a resident slot: their slot has someone new in it.
pub const FORMER: u32 = 1 << 31;

#[cfg(test)]
mod tests {
    use super::*;

    /// The names on the wire, which both sides' files and saves hold: a rename here breaks them.
    #[test]
    fn the_wire_names_hold() {
        let names = serde_json::to_string(&(
            EdgeAxis::Dp,
            GoneWhy::MovedAway,
            WorkOn::Dried,
            RoadKind::Motorway,
            PieceKind::Canopy,
            GoalKind::HasJob,
            Lifespan::Short,
        ))
        .unwrap();
        assert_eq!(
            names,
            r#"["dp","movedAway","dried","motorway","canopy","hasJob","short"]"#
        );
    }
}
