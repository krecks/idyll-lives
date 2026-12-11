//! Snapshot layout, tick clock and rates.
//!
//! The layout is defined in Rust (`sim-core/src/snapshot.rs`) and fetched at startup as JSON. A field missing in older
//! layouts is an `Option`; a required one that the JSON lacks reads as 0, as `#[serde(default)]`.

use serde::{Deserialize, Serialize};

/// A car's `kinds`: what `car.kind` says (a household's car, or a work taxi).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CarKinds {
    pub household: f64,
    pub taxi: f64,
}

/// A car's row: `shown` 0 out of sight, 1 parked, 2 driving; where its middle is and which way it faces; its open doors
/// (bit `d` for door `d`); what it is (`kind`, one of `kinds`; missing in older layouts: all households').
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CarLayout {
    pub shown: f64,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub doors: Option<f64>,
    pub kind: Option<f64>,
    pub kinds: Option<CarKinds>,
    pub trail: Option<f64>,
    pub trail_len: Option<f64>,
}

/// A car's way point: when (`t`, in steps before the snapshot, below 0), where its middle was and which way it faced.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrailLayout {
    pub t: f64,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
}

/// What a signal head shows (`light.state`): red, amber, green, walk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightStates {
    pub red: f64,
    pub amber: f64,
    pub green: f64,
    pub walk: f64,
}

/// A signal head's row: `shown` 1 to be seen; where its pole stands on the kerb and which way its head faces; `state`
/// what it shows, one of `states`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LightLayout {
    pub shown: f64,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub state: f64,
    pub states: LightStates,
}

/// The header's indices.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct HeaderLayout {
    pub tick: f64,
    pub day: f64,
    pub minute: f64,
    pub speed: f64,
    pub sim_count: f64,
    pub structure_version: f64,
    /// Ticks a real step runs now (missing in older layouts: `PLAYBACK_RATE`'s for the speed).
    pub rate: Option<f64>,
    /// Id of the latest milestone event modulo 2^24 (missing in older layouts).
    pub major_event: Option<f64>,
    /// Food and dishes changed (`Items::version` modulo 2^24; missing in older layouts).
    pub items_version: Option<f64>,
    /// The town's vendors and shopkeepers: as many rows as this right after the residents' (missing: none).
    pub staff_count: Option<f64>,
    /// Households' cars: rows from `carBase`, each laid out as `car` (missing in older layouts: none).
    pub car_count: Option<f64>,
    /// The traffic lights' signal heads: rows from `lightBase`, each laid out as `light` (missing: none).
    pub light_count: Option<f64>,
}

/// A resident's row: the float index of each field. Optional ones are missing in older layouts. (From `simFields`, a
/// field not asked for reads NaN, as JavaScript's undefined does in arithmetic.)
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SimLayout {
    pub id: f64,
    pub x: f64,
    pub z: f64,
    pub yaw: f64,
    pub pose: f64,
    pub moving: f64,
    pub social: f64,
    pub outcome: f64,
    pub partner: f64,
    pub anim: f64,
    pub emotion: f64,
    pub role: f64,
    pub away: f64,
    pub object: f64,
    pub action: f64,
    pub mood: Option<f64>,
    pub thought: Option<f64>,
    pub thought_subject: Option<f64>,
    pub height: Option<f64>,
    pub object_def: Option<f64>,
    pub interaction: Option<f64>,
    pub held: Option<f64>,
    pub recipe: Option<f64>,
    pub call: Option<f64>,
    pub way_x: Option<f64>,
    pub way_z: Option<f64>,
    pub ahead_x: Option<f64>,
    pub ahead_z: Option<f64>,
    pub carry: Option<f64>,
    pub progress: Option<f64>,
    pub plate: Option<f64>,
    pub shuts: Option<f64>,
    pub ride: Option<f64>,
    pub park_x: Option<f64>,
    pub park_z: Option<f64>,
    pub park_yaw: Option<f64>,
}

impl Default for SimLayout {
    fn default() -> Self {
        Self {
            id: f64::NAN,
            x: f64::NAN,
            z: f64::NAN,
            yaw: f64::NAN,
            pose: f64::NAN,
            moving: f64::NAN,
            social: f64::NAN,
            outcome: f64::NAN,
            partner: f64::NAN,
            anim: f64::NAN,
            emotion: f64::NAN,
            role: f64::NAN,
            away: f64::NAN,
            object: f64::NAN,
            action: f64::NAN,
            mood: None,
            thought: None,
            thought_subject: None,
            height: None,
            object_def: None,
            interaction: None,
            held: None,
            recipe: None,
            call: None,
            way_x: None,
            way_z: None,
            ahead_x: None,
            ahead_z: None,
            carry: None,
            progress: None,
            plate: None,
            shuts: None,
            ride: None,
            park_x: None,
            park_z: None,
            park_yaw: None,
        }
    }
}

/// A key of `SnapshotLayout['sim']`, for `sim_fields`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SimField {
    Id,
    X,
    Z,
    Yaw,
    Pose,
    Moving,
    Social,
    Outcome,
    Partner,
    Anim,
    Emotion,
    Role,
    Away,
    Object,
    Action,
    Mood,
    Thought,
    ThoughtSubject,
    Height,
    ObjectDef,
    Interaction,
    Held,
    Recipe,
    Call,
    WayX,
    WayZ,
    AheadX,
    AheadZ,
    Carry,
    Progress,
    Plate,
    Shuts,
    Ride,
    ParkX,
    ParkZ,
    ParkYaw,
}

/// The layout from sim-core's JSON: where everything sits in the snapshot's floats. Its default is empty at the
/// running sim's rates (`TICK_RATES`), so a layout built by hand keeps up with sim-core's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SnapshotLayout {
    pub capacity: f64,
    pub header_len: f64,
    pub sim_stride: f64,
    pub max_sims: f64,
    /// Most servers' rows after the residents' (missing in older layouts).
    pub max_staff: Option<f64>,
    /// Ticks a real second at speed 1 (sim-core `TICKS_PER_SECOND`).
    pub ticks_per_second: f64,
    /// How many times as fast as real time vehicles go (sim-core `DRIVE_SCALE`); `read_layout` fills in 1.
    pub drive_scale: f64,
    /// Ticks a game minute (sim-core `TICKS_PER_MINUTE`); `read_layout` fills in `ticks_per_second`.
    pub ticks_per_minute: f64,
    pub header: HeaderLayout,
    /// Where the cars' rows start, and floats per car (missing in older layouts).
    pub car_base: Option<f64>,
    pub car_stride: Option<f64>,
    pub car: Option<CarLayout>,
    /// The cars' ways: where they start and floats per point (missing in older layouts).
    pub trail_base: Option<f64>,
    pub trail_stride: Option<f64>,
    pub trail: Option<TrailLayout>,
    /// Where the signal heads' rows start, floats per head, and how many there's room for (missing in older layouts).
    pub light_base: Option<f64>,
    pub light_stride: Option<f64>,
    pub max_lights: Option<f64>,
    pub light: Option<LightLayout>,
    pub sim: SimLayout,
    /// Animation tags from content (`animations` in base.json), named by `sim.action`.
    pub actions: Vec<String>,
    /// Content item ids (named by `sim.held` - 1).
    pub items: Option<Vec<String>>,
    /// Content recipe ids (named by `sim.recipe` - 1).
    pub recipes: Option<Vec<String>>,
}

impl Default for SnapshotLayout {
    fn default() -> Self {
        Self {
            capacity: 0.0,
            header_len: 0.0,
            sim_stride: 0.0,
            max_sims: 0.0,
            max_staff: None,
            ticks_per_second: TICK_RATES.ticks_per_second,
            drive_scale: TICK_RATES.drive_scale,
            ticks_per_minute: TICK_RATES.ticks_per_minute,
            header: HeaderLayout::default(),
            car_base: None,
            car_stride: None,
            car: None,
            trail_base: None,
            trail_stride: None,
            trail: None,
            light_base: None,
            light_stride: None,
            max_lights: None,
            light: None,
            sim: SimLayout::default(),
            actions: Vec::new(),
            items: None,
            recipes: None,
        }
    }
}

/// `Pose`: what `sim.pose` holds.
pub struct Pose;

impl Pose {
    pub const STAND: f64 = 0.0;
    pub const SIT: f64 = 1.0;
    pub const LIE: f64 = 2.0;
}

/// Character rows the renderer keeps (its pose texture, the residents' arrays and the instance pools): the sim's
/// residents and then its vendors and shopkeepers, `maxSims` + `maxStaff` (768 + 256). `read_layout` refuses a layout
/// with more, so a sim built with a larger limit fails as the game starts rather than drawing some residents and not others.
pub const MAX_CHARACTERS: f64 = 1024.0;

/// The layout from sim-core's JSON, `ticksPerMinute` filled in where it didn't send one (a game minute was a real
/// second), and `driveScale` (vehicles went at real time). Errors if its residents and servers would not fit the
/// renderer's rows (`MAX_CHARACTERS`), or the JSON is not a layout.
pub fn read_layout(json: &str) -> Result<SnapshotLayout, String> {
    let value: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let sent = |key: &str| value.get(key).and_then(serde_json::Value::as_f64);
    let (ticks_per_minute, drive_scale) = (sent("ticksPerMinute"), sent("driveScale"));
    let mut layout: SnapshotLayout = serde_json::from_value(value).map_err(|e| e.to_string())?;
    let rows = layout.max_sims + layout.max_staff.unwrap_or(0.0);
    if rows > MAX_CHARACTERS {
        return Err(format!(
            "the sim's snapshot has {} character rows, the renderer room for {}",
            crate::js::number_to_string(rows),
            crate::js::number_to_string(MAX_CHARACTERS)
        ));
    }
    layout.ticks_per_minute = ticks_per_minute.unwrap_or(layout.ticks_per_second);
    layout.drive_scale = drive_scale.unwrap_or(1.0);
    Ok(layout)
}

/// Game minutes a tick (sim-core `MINUTES_PER_TICK`).
pub fn minutes_per_tick(ticks_per_minute: f64) -> f64 {
    1.0 / ticks_per_minute
}

/// Game minutes that pass in a real second at speed 1 (sim-core `GAME_MINUTES_PER_SECOND`); at another speed, this
/// times its `PLAYBACK_RATE`.
pub fn game_minutes_per_second(ticks_per_second: f64, ticks_per_minute: f64) -> f64 {
    ticks_per_second / ticks_per_minute
}

/// The rates of `TICK_RATES`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickRates {
    pub ticks_per_second: f64,
    pub ticks_per_minute: f64,
    pub drive_scale: f64,
}

/// The running sim's rates for what reads a tick without a layout to hand; before the first game, sim-core's as of
/// writing. (`tick_clock_with` takes the rates a caller has.)
pub const TICK_RATES: TickRates = TickRates {
    ticks_per_second: sim_types::TICKS_PER_SECOND as f64,
    ticks_per_minute: sim_types::TICKS_PER_MINUTE as f64,
    drive_scale: sim_types::DRIVE_SCALE as f64,
};

/// Day 1 starts at 08:00 (sim-core `clock.rs`).
const START_MINUTE: f64 = 8.0 * 60.0;

/// The game clock at `tick` (sim-core `clock::day`, `clock::minute_of_day`): the day from 1 and the minute of the day.
pub fn tick_clock(tick: f64) -> (f64, f64) {
    tick_clock_with(tick, &TICK_RATES)
}

/// `tick_clock` at the given rates.
pub fn tick_clock_with(tick: f64, rates: &TickRates) -> (f64, f64) {
    // (Divided, not times `minutes_per_tick`: a whole minute of ticks comes out whole.)
    let total = START_MINUTE + tick / rates.ticks_per_minute;
    ((total / 1440.0).floor() + 1.0, total % 1440.0)
}

/// A layout's `sim` indices for the fields it writes: `sim_fields(&[SimField::Id, SimField::X])` gives id 0, x 1.
/// The names are an enum, so a field that does not exist is a compile error rather than a NaN write.
pub fn sim_fields(fields: &[SimField]) -> SimLayout {
    let mut sim = SimLayout::default();
    for (i, f) in fields.iter().enumerate() {
        let i = i as f64;
        match f {
            SimField::Id => sim.id = i,
            SimField::X => sim.x = i,
            SimField::Z => sim.z = i,
            SimField::Yaw => sim.yaw = i,
            SimField::Pose => sim.pose = i,
            SimField::Moving => sim.moving = i,
            SimField::Social => sim.social = i,
            SimField::Outcome => sim.outcome = i,
            SimField::Partner => sim.partner = i,
            SimField::Anim => sim.anim = i,
            SimField::Emotion => sim.emotion = i,
            SimField::Role => sim.role = i,
            SimField::Away => sim.away = i,
            SimField::Object => sim.object = i,
            SimField::Action => sim.action = i,
            SimField::Mood => sim.mood = Some(i),
            SimField::Thought => sim.thought = Some(i),
            SimField::ThoughtSubject => sim.thought_subject = Some(i),
            SimField::Height => sim.height = Some(i),
            SimField::ObjectDef => sim.object_def = Some(i),
            SimField::Interaction => sim.interaction = Some(i),
            SimField::Held => sim.held = Some(i),
            SimField::Recipe => sim.recipe = Some(i),
            SimField::Call => sim.call = Some(i),
            SimField::WayX => sim.way_x = Some(i),
            SimField::WayZ => sim.way_z = Some(i),
            SimField::AheadX => sim.ahead_x = Some(i),
            SimField::AheadZ => sim.ahead_z = Some(i),
            SimField::Carry => sim.carry = Some(i),
            SimField::Progress => sim.progress = Some(i),
            SimField::Plate => sim.plate = Some(i),
            SimField::Shuts => sim.shuts = Some(i),
            SimField::Ride => sim.ride = Some(i),
            SimField::ParkX => sim.park_x = Some(i),
            SimField::ParkZ => sim.park_z = Some(i),
            SimField::ParkYaw => sim.park_yaw = Some(i),
        }
    }
    sim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates_before_a_game() {
        assert_eq!(
            TICK_RATES,
            TickRates {
                ticks_per_second: 20.0,
                ticks_per_minute: 25.0,
                drive_scale: 4.0
            }
        );
    }

    #[test]
    fn a_layout_without_ticks_per_minute_has_a_game_minute_a_real_second() {
        assert_eq!(
            read_layout(r#"{"ticksPerSecond": 20}"#)
                .unwrap()
                .ticks_per_minute,
            20.0
        );
        assert_eq!(
            read_layout(r#"{"ticksPerSecond": 60, "ticksPerMinute": 75}"#)
                .unwrap()
                .ticks_per_minute,
            75.0
        );
        assert_eq!(
            read_layout(r#"{"ticksPerSecond": 20}"#)
                .unwrap()
                .drive_scale,
            1.0
        );
        assert_eq!(
            read_layout(r#"{"ticksPerSecond": 60, "ticksPerMinute": 75, "driveScale": 4}"#)
                .unwrap()
                .drive_scale,
            4.0
        );
        assert_eq!(minutes_per_tick(20.0), 1.0 / 20.0);
        assert_eq!(game_minutes_per_second(20.0, 20.0), 1.0);
        assert!((game_minutes_per_second(60.0, 75.0) - 0.8).abs() < 0.5e-12);
    }

    #[test]
    fn a_layout_with_too_many_rows_is_refused() {
        assert!(read_layout(r#"{"maxSims": 768, "maxStaff": 256}"#).is_ok());
        let err = read_layout(r#"{"maxSims": 768, "maxStaff": 257}"#).unwrap_err();
        assert_eq!(
            err,
            "the sim's snapshot has 1025 character rows, the renderer room for 1024"
        );
    }

    #[test]
    fn a_ticks_day_and_time_are_the_sims_clock() {
        assert_eq!(tick_clock(0.0), (1.0, 8.0 * 60.0));
        let per_minute = TICK_RATES.ticks_per_minute;
        let tick = (5.0 * 1440.0 + 9.0 * 60.0 + 40.0 - 8.0 * 60.0) * per_minute;
        assert_eq!(tick_clock(tick), (6.0, 9.0 * 60.0 + 40.0));
        assert_eq!(tick_clock(16.0 * 60.0 * per_minute), (2.0, 0.0));
    }

    #[test]
    fn sim_fields_number_the_names() {
        let sim = sim_fields(&[SimField::Id, SimField::X, SimField::Object]);
        assert_eq!((sim.id, sim.x, sim.object), (0.0, 1.0, 2.0));
        assert_eq!(sim.mood, None);
        assert_eq!(sim_fields(&[SimField::Mood]).mood, Some(0.0));
    }
}
