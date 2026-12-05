//! Wire types: the HUD update (residents, jobs, rooms, funds, socials): a port of web/src/core/protocol.ts:1096-1432 (W0-006).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineIn {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<f64>,
    pub activity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub days: f64,
    pub start: f64,
    pub minutes: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Routine {
    pub id: f64,
    pub activity: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    pub days: f64,
    pub start: f64,
    pub minutes: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalIn {
    pub def: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    /// Object id, for an `own` goal (its price is the target).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<f64>,
}

/// The code of a reason a block wasn't kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReasonCode {
    Trait,
    Need,
    Mood,
    Away,
    NoPlace,
}

/// Why a block wasn't kept.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReasonView {
    pub code: ReasonCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#trait: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub need: Option<String>,
}

/// How a block stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum BlockStatus {
    Active,
    Kept,
    Cut,
    Skipped,
    NoPlace,
}

/// A running or past block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BlockView {
    pub routine: f64,
    pub household: bool,
    pub activity: String,
    pub skill: Option<String>,
    /// Day it started (from 1).
    pub day: f64,
    pub start: f64,
    pub minutes: f64,
    pub status: BlockStatus,
    pub reason: Option<ReasonView>,
    /// Minutes spent on it, in steps of 10.
    pub done: f64,
}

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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GoalStepKind {
    Skill,
    Performance,
    Funds,
}

/// What a goal still takes: a skill level a career goal needs (reached ones drop off), the
/// performance bar (of 100), or the money for something they want.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalStep {
    pub kind: GoalStepKind,
    pub skill: Option<String>,
    pub have: f64,
    pub need: f64,
}

/// A goal; its text comes from the content's goal template (see `goalText`), so it can be translated.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GoalView {
    pub def: String,
    pub kind: GoalKind,
    pub icon: String,
    /// 0..1 in 1 % steps.
    pub progress: f64,
    /// Change over the last days (positive: getting there), in 0.01 steps rounded away from zero.
    pub trend: f64,
    pub skill: Option<String>,
    pub category: Option<String>,
    /// Object id, for things they want (`target` is its price).
    pub object: Option<String>,
    pub target: f64,
    pub since_day: f64,
    pub steps: Vec<GoalStep>,
}

/// Something a resident asks to buy, waiting for a yes or no.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PurchaseView {
    pub object: String,
    pub price: f64,
    /// Times they were told no for it before (from the second no on, they're cross).
    pub declines: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HomeWish {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub room: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub factor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub another: Option<String>,
}

/// A resident's planner (the player's household only).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanView {
    pub routines: Vec<Routine>,
    /// Household template blocks this resident doesn't follow.
    pub skip_household: Vec<f64>,
    pub current: Option<BlockView>,
    /// The last week's blocks, oldest first.
    pub history: Vec<BlockView>,
    pub goals: Vec<GoalView>,
    pub suggestions: Vec<GoalView>,
    /// `[activity, skill]`: places they'd like (from blocks with nowhere to do them).
    pub wishes: Vec<(String, Option<String>)>,
    /// What they'd like for the home: a better room (`room`: kind id, "garden", or none for a room
    /// nothing marks; `factor`: size, light, decor, clean, function), a fix (`fix`: object id) or
    /// another room of a kind (`another`).
    pub home_wishes: Vec<HomeWish>,
    /// How well they stick to plans (1 = average), in 0.05 steps rounded down.
    pub adherence: f64,
    pub purchase: Option<PurchaseView>,
}

/// `Partial<PlanView>`: the parts of a plan that changed (a nullable part: missing is unchanged, `null` cleared).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanPatch {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routines: Option<Vec<Routine>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skip_household: Option<Vec<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub current: Option<Option<BlockView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history: Option<Vec<BlockView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goals: Option<Vec<GoalView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestions: Option<Vec<GoalView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wishes: Option<Vec<(String, Option<String>)>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub home_wishes: Option<Vec<HomeWish>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adherence: Option<f64>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub purchase: Option<Option<PurchaseView>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ActionView {
    pub label: String,
    /// The object it's done at (its stable id).
    pub object: Option<f64>,
    /// The other Sim, for social actions.
    pub target: Option<f64>,
    pub progress: f64,
    pub directed: bool,
    pub active: bool,
}

/// How fast residents age: off, or 1, 2 or 4 game days a year (short, normal, long).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Lifespan {
    Off,
    Short,
    #[default]
    Normal,
    Long,
}

/// On their way somewhere: the plot, and about when they're there (minute of day, in 5-minute steps).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Trip {
    pub to: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RideKind {
    Bike,
    Scooter,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RideTo {
    Work,
    School,
    Out,
    Home,
}

/// On a bike or an e-scooter of theirs (sim-core `ride.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Ride {
    pub kind: RideKind,
    pub to: RideTo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaxiState {
    Wait,
    Work,
    Home,
}

/// The work taxi (sim-core `taxi::status`): waiting for it at the kerb, in it to work or school (`at`: the minute of the day they're there), or home in it (or waiting at work for it).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taxi {
    pub state: TaxiState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<f64>,
}

/// A feeling: `minutes_left` in whole minutes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Feeling {
    pub id: String,
    pub label: String,
    pub mood: f64,
    pub minutes_left: f64,
}

/// A resident as the HUD sees them. Everyone gets the summary (who, where, which job); the
/// details (from `grade` on: needs, feelings, actions, skills, plan) are kept up to date only
/// while `detail` is set: for the player's household and the resident being inspected. Others
/// have empty details.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimView {
    pub id: f64,
    pub detail: bool,
    pub name: String,
    pub household: f64,
    pub traits: Vec<String>,
    pub perks: Vec<String>,
    /// Age in whole years and the life stage id (absent from older workers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub age: Option<f64>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub stage: Option<Option<String>>,
    /// Retired: the weekly pension.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pension: Option<f64>,
    /// Plot the Sim is on (null on the street or at work): a lot, or a flat (`flatOf`, `lotOf`).
    pub plot: Option<f64>,
    /// Minute of day they come back from work, if away.
    pub away_until: Option<f64>,
    pub visiting: Option<f64>,
    /// On their way somewhere (a visit, home, home from work by car): the plot, and about when they're there. Absent when they aren't (and from older workers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trip: Option<Trip>,
    /// On a bike or an e-scooter of theirs. Absent when they aren't (and from older workers).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ride: Option<Ride>,
    /// The work taxi. Absent: none of those.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taxi: Option<Taxi>,
    pub job: Option<JobView>,
    /// A pupil's school grade (0..100, in tenths).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<f64>,
    /// 0..1 in 1 % steps (the bars' resolution), as is `mood`.
    pub needs: Vec<f64>,
    pub mood: f64,
    pub emotion: Option<String>,
    /// `minutesLeft` in whole minutes.
    pub feelings: Vec<Feeling>,
    /// `progress` in 1 % steps.
    pub actions: Vec<ActionView>,
    /// Skill levels in content order (whole number = level; in 1 % steps, rounded down).
    pub skills: Vec<f64>,
    /// Their phone (with content `phone`): why it's out of use, and who they can reach.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phone: Option<PhoneView>,
    /// Why they can't be sent out (visiting) right now ("Nobody to mind the baby"), as the sim would refuse it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homebound: Option<String>,
    /// Routines, goals and wishes (the player's household only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanView>,
}

/// A resident's phone (`phone.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PhoneView {
    /// Why they can't use it now ("Too young for a phone", "At work"), or null.
    pub off: Option<String>,
    /// Everyone they've met who has a phone too.
    pub contacts: Vec<ContactView>,
}

/// Someone in a resident's phone.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactView {
    pub id: f64,
    /// What keeps them from the phone ("Asleep", "At work", "Busy"...), or null when free.
    pub status: Option<String>,
    /// Per phone action (content order): why it's out with them right now (the sim would refuse the order), or null.
    pub why: Vec<Option<String>>,
}

/// A resident's `id` and the fields that changed. New residents come with every field; optional
/// fields that went away are `null`; `plan` carries only its parts that changed. `detail: false`
/// drops the details. Every field but `id`: missing is unchanged, `null` is cleared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SimPatch {
    pub id: f64,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub detail: Option<Option<bool>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub name: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub household: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub traits: Option<Option<Vec<String>>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub perks: Option<Option<Vec<String>>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub age: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub stage: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub pension: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub plot: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub away_until: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub visiting: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub trip: Option<Option<Trip>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub ride: Option<Option<Ride>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub taxi: Option<Option<Taxi>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub job: Option<Option<JobView>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub grade: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub needs: Option<Option<Vec<f64>>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub mood: Option<Option<f64>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub emotion: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub feelings: Option<Option<Vec<Feeling>>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub actions: Option<Option<Vec<ActionView>>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub skills: Option<Option<Vec<f64>>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub phone: Option<Option<PhoneView>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub homebound: Option<Option<String>>,
    #[serde(
        default,
        deserialize_with = "crate::js::patch",
        skip_serializing_if = "Option::is_none"
    )]
    pub plan: Option<Option<PlanPatch>>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Requirement {
    pub skill: String,
    pub level: f64,
    /// The Sim's current whole level.
    pub have: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NextJob {
    pub title: String,
    pub grade: Option<String>,
    pub pay_per_hour: f64,
    pub requires: Vec<Requirement>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    /// Index into the career catalog.
    pub index: f64,
    pub career: String,
    pub career_label: String,
    pub category: Option<String>,
    pub title: String,
    pub level: f64,
    pub levels: f64,
    pub grade: Option<String>,
    pub grade_label: Option<String>,
    pub performance: f64,
    /// What a shift adds to the bar at this pace (the mood they last left for work in).
    pub shift_performance: f64,
    /// Shifts at this pace still to fill the bar; null at the top, or when shifts don't fill it.
    pub shifts_to_full_bar: Option<f64>,
    /// The mood they last left for work in (0..1).
    pub shift_mood: f64,
    /// Per shift on this Sim's schedule.
    pub pay: f64,
    pub pay_per_hour: f64,
    pub weekly_pay: f64,
    pub start_hour: f64,
    pub hours: f64,
    /// This Sim's workdays (0 = Monday).
    pub days: Vec<f64>,
    pub standard_days: Vec<f64>,
    pub workweek: Option<String>,
    /// Skill levels above (+) or below (-) the requirements.
    pub fit: f64,
    pub requires: Vec<Requirement>,
    pub next: Option<NextJob>,
    pub next_title: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GradeEntry {
    pub id: String,
    pub label: String,
    pub pay_per_hour: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkweekEntry {
    pub fit: f64,
    pub days: f64,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectRules {
    pub max_quality: f64,
    pub quality_bonus: f64,
    pub upgrade_cost: f64,
    // (These three are in protocol.ts but sim-core's `catalog_json` never sends them: A-03's wire review.)
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_minutes: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_skill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade_skill_per_level: Option<f64>,
    pub resale: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BuildPrices {
    pub wall: f64,
    pub door: f64,
    pub window: f64,
    pub remove: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub diagonal_wall: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fence: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gate: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub garage: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porch: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porch_post: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porch_canopy: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub porch_step: Option<f64>,
    /// Shaping the land (Build mode's Land tab; content `build.land`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub land: Option<LandPrices>,
}

/// Every career level and the build/buy rules, sent once per game.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Catalog {
    pub grades: Vec<GradeEntry>,
    pub categories: Vec<String>,
    pub careers: Vec<CareerEntry>,
    pub workweek: Vec<WorkweekEntry>,
    pub probation_levels: f64,
    pub max_skill: f64,
    pub object_rules: ObjectRules,
    pub build: BuildPrices,
}

/// What shaping the land costs (content `build.land`): `earth` a cubic metre raised or lowered by
/// the brushes, `mountain` one by the peak, range and level tools (volume: sum |dh| x 4 m^2 over the
/// 2 m samples); the rest a square metre, of water made and of cover planted or cleared.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LandPrices {
    pub earth: f64,
    pub mountain: f64,
    pub water: f64,
    pub woods: f64,
    pub meadow: f64,
    pub fields: f64,
    pub clear: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CareerLevel {
    pub title: String,
    pub grade: Option<String>,
    /// Per shift on the standard week.
    pub pay: f64,
    pub start: f64,
    pub hours: f64,
    pub days: Vec<f64>,
    /// `[skill id, level]`.
    pub requires: Vec<(String, f64)>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CareerEntry {
    pub id: String,
    pub label: String,
    pub category: Option<String>,
    pub skills: Vec<String>,
    pub levels: Vec<CareerLevel>,
}

/// A room (or the garden) of the player's home, with its scores (sim-core `rooms.rs`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RoomView {
    /// Lot room id (0 for the garden); changes when walls do.
    pub id: f64,
    pub garden: bool,
    /// Index into the content's room kinds; absent: nothing tells what it's for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<f64>,
    /// Things of two exclusive kinds stand in it (a bed in the kitchen).
    pub mixed: bool,
    /// The essential of its kind nothing in it offers (index into the kind's `essentials`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<f64>,
    pub tiles: f64,
    pub windows: f64,
    pub doors: f64,
    pub lamps: f64,
    /// Mean dirt, 0..1 in 1 % steps (as are the scores).
    pub dirt: f64,
    pub centre: [f64; 2],
    /// Size, light, decor, cleanliness, function, overall (0..1).
    pub scores: [f64; 6],
}

/// A baby on the way: the parents and the game day it's due.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Expecting {
    pub parents: [f64; 2],
    pub due: f64,
}

/// A household's money and home. `undo`: build and buy edits the household can take back.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FundsView {
    pub id: f64,
    pub funds: f64,
    pub rent: Option<f64>,
    pub bills: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub undo: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub redo: Option<f64>,
    /// The routine template (the player's household only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub routines: Option<Vec<Routine>>,
    /// A baby on the way: the parents and the game day it's due.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expecting: Option<Expecting>,
}

/// The HUD's view of the game, ~10 times a second, as changes (sim-core `view::UiSync`): each
/// update carries only what changed since the one before. Residents, households, relationship
/// pairs and rooms are keyed by id and come whole when changed (residents: their changed fields);
/// story events by id. Values that drift every tick are rounded to what the HUD shows, so changed
/// means visibly changed. A `full` update carries everything and replaces what the main thread
/// had: the first one, and the next one after a `resync` request. Lists are absent when nothing
/// in them changed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UiUpdate {
    pub full: bool,
    pub day: f64,
    /// 0 = Monday.
    pub weekday: f64,
    pub minute: f64,
    /// 0 paused, 1 normal, 2 fast, 3 faster (10x), 4 super speed (`SUPER_SPEED`: up to 30x, up to 60x while `quiet`).
    pub speed: f64,
    /// Whether it is quiet at home: everyone asleep or out, nothing notable there for an hour (sim-core `World::calm`); super speed runs up to 60x then.
    pub quiet: bool,
    pub autonomy: bool,
    /// How fast residents age.
    pub lifespan: Lifespan,
    /// Whether the player's residents move in with partners and out of home on their own.
    pub player_moves: bool,
    /// Every resident in town (summary), with details for some (see `SimView`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sims: Option<Vec<SimPatch>>,
    /// Residents no longer listed (died, moved away).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sims_gone: Option<Vec<f64>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub households: Option<Vec<FundsView>>,
    /// Pairs with a resident whose details are sent (`SimView.detail`), both ways: nobody else's are shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relationships: Option<Vec<RelationshipView>>,
    /// `[a, b]` pairs no longer sent (forgotten, or neither of them is followed in detail any more).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relationships_gone: Option<Vec<[f64; 2]>>,
    /// New story events, oldest first (a full update: the recent ones). The whole log: `events` request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<Vec<SocialEvent>>,
    /// The rooms and garden of the player's home.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rooms: Option<Vec<RoomView>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rooms_gone: Option<Vec<f64>>,
}

/// Directional: how `a` feels about `b`. Only pairs that have met.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RelationshipView {
    pub a: f64,
    pub b: f64,
    pub friendship: f64,
    pub romance: f64,
    pub partners: bool,
    pub chemistry: f64,
    /// Family: what b is to a.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kin: Option<Kin>,
}

/// A family link: what one resident is to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kin {
    Parent,
    Child,
    Sibling,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialEvent {
    pub id: f64,
    pub tick: f64,
    pub kind: String,
    pub a: f64,
    pub b: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<f64>,
    /// A level or an amount of money.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub n: Option<f64>,
    /// A one-off payment that came with the event (a promotion bonus). Where an event has both, `{money}` in its text is this and `{n}` is `n`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pay: Option<f64>,
    /// Skill index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skill: Option<f64>,
    /// Career index (catalog `careers`), for job events; `n` is then the level. Goal events: career category index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub career: Option<f64>,
    /// Goal definition index (content `goals`), for goal events (`n` the target, `skill`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<f64>,
    /// Object definition index, for things residents want (and their goals).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<f64>,
    /// 0 everyday, 1 notable, 2 a milestone.
    pub importance: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SocialOption {
    pub index: f64,
    pub id: String,
    pub label: String,
    pub category: String,
    pub chance: f64,
}

/// How a session starts: a fresh lot (with the household placed) or a save file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum GameSource {
    Lot { lot: String, seed: f64 },
    Save { save: String },
}

/// Why a save can't be opened: it's from a newer version of the game (kept), from a version
/// too old to read, or damaged (both removed), or the simulation failed while loading it (kept:
/// that may be the loader's fault rather than the save's, and a later version may open it).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SaveProblem {
    TooNew,
    TooOld,
    Corrupt,
    Failed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patch_keeps_missing_and_null_apart() {
        let p: SimPatch = serde_json::from_str(r#"{"id":3,"stage":null,"age":7}"#).unwrap();
        assert_eq!(p.stage, Some(None));
        assert_eq!(p.age, Some(Some(7.0)));
        assert_eq!(p.name, None);
        assert_eq!(p.plan, None);
        assert_eq!(crate::js::stringify(&p), r#"{"id":3,"age":7,"stage":null}"#);
        let q: SimPatch = serde_json::from_str(r#"{"id":3,"plan":null}"#).unwrap();
        assert_eq!(q.plan, Some(None));
    }

    #[test]
    fn ui_update_round_trip() {
        let text = r#"{"full":true,"day":1,"weekday":0,"minute":480,"speed":1,"quiet":false,"autonomy":true,"lifespan":"normal","playerMoves":false,"simsGone":[2],"households":[{"id":1,"funds":100,"rent":null,"bills":5,"expecting":{"parents":[1,2],"due":9}}],"relationshipsGone":[[1,2]]}"#;
        let u: UiUpdate = serde_json::from_str(text).unwrap();
        assert_eq!(u.lifespan, Lifespan::Normal);
        assert_eq!(crate::js::stringify(&u), text);
    }

    #[test]
    fn game_source_and_problem() {
        let a: GameSource = serde_json::from_str(r#"{"lot":"x","seed":4}"#).unwrap();
        assert_eq!(
            a,
            GameSource::Lot {
                lot: "x".into(),
                seed: 4.0
            }
        );
        let b: GameSource = serde_json::from_str(r#"{"save":"s"}"#).unwrap();
        assert_eq!(b, GameSource::Save { save: "s".into() });
        assert_eq!(
            serde_json::to_string(&SaveProblem::TooNew).unwrap(),
            "\"tooNew\""
        );
    }
}
