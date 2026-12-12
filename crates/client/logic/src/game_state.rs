//! What the interface reads of a game (the game, the town's HUD and map, the money floats) and what the session reads
//! of the app, as plain structs.
//! Here, not in `client-game`, so that the screens (`client-ui`, which `client-game` builds on) can read it;
//! `client_game::state` hands it on.
//!
//! The state is in groups, each behind a `Tracked`: a group's generation goes up whenever it is written, and a panel
//! built from a group is built again only when that number changed (`client_ui`'s `memo`). Reading never counts.
//! What arrives ten times a second is written through `put!`, which writes only a value that differs.

use crate::land_tools::{BrushState, LandState, NO_LAND, start_brush};
use client_base::protocol_build::{FormerResident, ObjectPlacement, PartColors, SimInfo};
use client_base::protocol_town::{FlatInfo, HouseholdInfo, PlotInfo, WorldMeta};
use client_base::protocol_ui::{
    Catalog, Expecting, Lifespan, RelationshipView, RoomView, Routine, SimView, SocialEvent,
    SocialOption,
};
use client_base::protocol_worker::SimThreadStats;
use client_base::render_types::{RenderStats, WallMode};
use client_worldgen::land_brush::LandTool;
use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};
use std::rc::Rc;
use std::sync::Arc;

/// A group of state with the number of times it was written.
#[derive(Debug, Default)]
pub struct Tracked<T> {
    value: T,
    generation: u64,
}

impl<T> Tracked<T> {
    pub fn new(value: T) -> Tracked<T> {
        Tracked {
            value,
            generation: 0,
        }
    }

    /// Goes up with every write: what a panel keeps to know whether to build again.
    pub fn generation(&self) -> u64 {
        self.generation
    }
}

impl<T> Deref for Tracked<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> DerefMut for Tracked<T> {
    fn deref_mut(&mut self) -> &mut T {
        self.generation += 1;
        &mut self.value
    }
}

/// Writes a field of a tracked group only when the value differs (the group's generation stays otherwise).
#[macro_export]
macro_rules! put {
    ($group:expr, $field:ident, $value:expr) => {{
        let value = $value;
        if $group.$field != value {
            $group.$field = value;
        }
    }};
}

/// Live: play. Build: furnish, build and look after the home. Create: a family moving into an empty home.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GameMode {
    #[default]
    Live,
    Build,
    Create,
}

impl GameMode {
    pub fn name(self) -> &'static str {
        match self {
            GameMode::Live => "live",
            GameMode::Build => "build",
            GameMode::Create => "create",
        }
    }
}

/// Build mode's tools (`flat_build`'s).
pub use crate::flat_build::BuildTool;

impl BuildTool {
    pub fn name(self) -> &'static str {
        match self {
            BuildTool::Wall => "wall",
            BuildTool::Room => "room",
            BuildTool::Fence => "fence",
            BuildTool::Gate => "gate",
            BuildTool::Paint => "paint",
            BuildTool::Floor => "floor",
            BuildTool::Door => "door",
            BuildTool::Window => "window",
            BuildTool::Stairs => "stairs",
            BuildTool::Garage => "garage",
            BuildTool::Porch => "porch",
            BuildTool::Roof => "roof",
            BuildTool::Remove => "remove",
            BuildTool::Move => "move",
            BuildTool::Blueprint => "blueprint",
        }
    }
}

/// Build mode's tabs: Furnish (the catalog), Build (the house itself), Home (how its rooms are doing), Land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BuildTab {
    #[default]
    Furnish,
    Build,
    Home,
    Land,
}

impl BuildTab {
    pub fn name(self) -> &'static str {
        match self {
            BuildTab::Furnish => "furnish",
            BuildTab::Build => "build",
            BuildTab::Home => "home",
            BuildTab::Land => "land",
        }
    }
}

/// What Build mode puts up: wall covering (0: automatic, else covering + 1) and form, door and window style.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BuildLook {
    pub cover: f64,
    /// Floor covering (0: automatic, by room; else a floor covering + 1).
    pub floor: f64,
    /// 0 full height, 1 half wall.
    pub form: f64,
    pub door: f64,
    pub window: f64,
    pub fence: f64,
    /// Which staircase the Stairs tool builds (an index into the shop's stairs).
    pub stair: f64,
}

/// An object being placed in Build mode: a new purchase, or an owned object being moved.
#[derive(Debug, Clone, PartialEq)]
pub struct Placing {
    pub def: String,
    pub rot: f64,
    /// Degrees past `rot`, for objects that turn freely.
    pub turn: f64,
    pub colors: Option<PartColors>,
    /// Set when moving an object the household already owns.
    pub object_id: Option<f64>,
    /// Its own size (centimetres across and deep, before turning); absent: its kind's.
    pub size: Option<[f64; 2]>,
    /// Centimetres taller (negative: shorter) than its kind.
    pub tall: Option<f64>,
}

/// A menu's entry: `cost` is charged when chosen. Index -1: a lamp's switch; -2: curtains.
#[derive(Debug, Clone, PartialEq)]
pub struct MenuItem {
    pub label: String,
    pub index: f64,
    pub disabled: bool,
    pub cost: Option<f64>,
}

/// A spot on the floor or the ground a menu is for: index 0 walks `sim` there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MenuGround {
    pub x: f64,
    pub z: f64,
    pub sim: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MenuState {
    pub object_id: f64,
    /// A menu for food or a dish (an item) instead of an object: index 0 eats, 1 clears away.
    pub item_id: Option<f64>,
    pub ground: Option<MenuGround>,
    pub title: String,
    /// Canvas-relative CSS pixels.
    pub x: f64,
    pub y: f64,
    pub items: Vec<MenuItem>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SocialMenuState {
    /// Who would do it (and, for Talk…, say the words).
    pub actor: f64,
    pub target: f64,
    pub x: f64,
    pub y: f64,
    /// None while loading.
    pub options: Option<Vec<SocialOption>>,
}

/// Narrows the catalog: to what offers an activity (a planner wish), or to a set of items (a home wish).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct BuyFilter {
    pub label: String,
    pub activity: Option<String>,
    /// `Some(None)`: any skill.
    pub skill: Option<Option<String>>,
    pub defs: Option<BTreeSet<String>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FeedEntry {
    pub event: SocialEvent,
    /// When it came (ms, the wall clock).
    pub at: f64,
}

/// A toast's button; what it runs is its asker's to know, by the toast's id and the button's place.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ToastAction {
    pub label: String,
    pub primary: bool,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Toast {
    pub id: u32,
    pub text: String,
    pub icon: Option<String>,
    /// Buttons; a toast with them stays until one is clicked (or `Toasts::drop`).
    pub actions: Vec<ToastAction>,
    /// When it goes by itself (ms, the frame's clock); infinite with buttons.
    pub until: f64,
}

/// The toasts showing (`toast`, `askToast`, `dropToast`).
#[derive(Debug, Default)]
pub struct Toasts {
    pub list: Vec<Toast>,
    next: u32,
}

impl Toasts {
    /// The same words already up are shown afresh, not stacked.
    pub fn say(&mut self, text: &str, now: f64, ms: f64) -> u32 {
        self.next += 1;
        self.list
            .retain(|t| t.text != text || !t.actions.is_empty());
        self.list.push(Toast {
            id: self.next,
            text: text.to_string(),
            icon: None,
            actions: Vec::new(),
            until: now + ms,
        });
        self.next
    }

    /// A toast that asks: it stays until one of its buttons is clicked.
    pub fn ask(&mut self, text: &str, icon: Option<String>, actions: Vec<ToastAction>) -> u32 {
        self.next += 1;
        self.list.push(Toast {
            id: self.next,
            text: text.to_string(),
            icon,
            actions,
            until: f64::INFINITY,
        });
        self.next
    }

    pub fn drop(&mut self, id: u32) {
        self.list.retain(|t| t.id != id);
    }
}

/// How long a toast stays (ms) when nothing else is said.
pub const TOAST_MS: f64 = 3500.0;

/// The game's clock and pace.
#[derive(Debug, Clone, PartialEq)]
pub struct Clock {
    pub day: f64,
    pub minute: f64,
    pub speed: f64,
    /// Whether it is quiet at home (`UiUpdate.quiet`): super speed runs up to 60x then, else up to 30x.
    pub quiet: bool,
    pub weekday: f64,
    pub lifespan: Lifespan,
    /// Whether the player's residents move on their own in this game.
    pub player_moves: bool,
}

/// Everyone in town and the player's household.
#[derive(Debug, Default)]
pub struct People {
    /// Everyone in town. Replaced when a resident changes; unchanged residents keep their objects.
    pub sims: Vec<Arc<SimView>>,
    /// Residents in town (not those who died or moved away).
    pub roster: Vec<SimInfo>,
    /// Every slot, the gone included (the story names them).
    pub everyone: Rc<Vec<SimInfo>>,
    pub former: Rc<Vec<FormerResident>>,
    pub households: Rc<Vec<HouseholdInfo>>,
    pub relationships: Vec<Arc<RelationshipView>>,
    /// The player's household's name.
    pub household: String,
    /// The player's household (Build mode's edits are addressed to it).
    pub home: f64,
    pub funds: f64,
    pub rent: Option<f64>,
    pub bills: Option<f64>,
    pub expecting: Option<Expecting>,
    pub household_routines: Vec<Routine>,
    /// Who acts on orders (a member of the player's household).
    pub selected: f64,
    /// Resident whose panel is open; None: just watching.
    pub inspected: Option<f64>,
    /// Resident the camera follows (also to other lots).
    pub follow: Option<f64>,
    /// Walk mode: the resident walked as.
    pub walking: Option<f64>,
    /// Walk mode's chat: the resident talked with, and the chat's speaker.
    pub talk_with: Option<f64>,
    pub talk_from: Option<f64>,
    /// The neighbour whose details the panel showed last (`inspectedSim`'s `#shown`).
    shown: Option<Arc<SimView>>,
}

impl People {
    /// Sims the player controls.
    pub fn player_sims(&self) -> Vec<f64> {
        self.roster
            .iter()
            .filter(|s| self.is_players(s.household))
            .map(|s| s.id)
            .collect()
    }

    fn is_players(&self, household: f64) -> bool {
        household >= 0.0
            && self
                .households
                .get(household as usize)
                .is_some_and(|h| h.player)
    }

    /// Somebody lives in the player's home.
    pub fn occupied(&self) -> bool {
        self.roster.iter().any(|s| self.is_players(s.household))
    }

    /// The plot of the player's household.
    pub fn home_plot(&self) -> Option<f64> {
        self.households.iter().find(|h| h.player)?.plot
    }

    pub fn sim(&self, id: f64) -> Option<&Arc<SimView>> {
        self.sims.iter().find(|s| s.id == id)
    }

    pub fn selected_sim(&self) -> Option<&Arc<SimView>> {
        self.sim(self.selected)
    }

    /// Brings `inspected_sim` up to date: a neighbour's details arrive a moment after they're inspected, and until
    /// then the panel keeps showing whoever it showed.
    pub fn settle_shown(&mut self) {
        let sim = self.inspected.and_then(|id| self.sim(id)).cloned();
        match sim {
            None => self.shown = None,
            Some(sim) if sim.detail => self.shown = Some(sim),
            Some(_) => {}
        }
    }

    pub fn inspected_sim(&self) -> Option<&Arc<SimView>> {
        self.shown.as_ref()
    }
}

/// A tile rectangle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub z: f64,
    pub w: f64,
    pub d: f64,
}

impl Area {
    /// Whether the point (`x`, `z`) lies on the rectangle grown by `pad` on every side; the far edges are out (the
    /// next lot's first tile starts there).
    pub fn contains(&self, x: f64, z: f64, pad: f64) -> bool {
        x >= self.x - pad
            && z >= self.z - pad
            && x < self.x + self.w + pad
            && z < self.z + self.d + pad
    }
}

/// The town, the home and what of it is in view.
#[derive(Debug)]
pub struct Place {
    pub plots: Rc<Vec<PlotInfo>>,
    pub flats: Rc<Vec<FlatInfo>>,
    /// The player's home where its things stand, in lot tiles; None without a home.
    pub home_area: Option<Area>,
    pub objects: Rc<Vec<Rc<ObjectPlacement>>>,
    /// The rooms and garden of the player's home, with their scores.
    pub rooms: Vec<Arc<RoomView>>,
    /// The storey in view (0: the ground, -1: the basement), how many the lot has, and the lowest.
    pub storey: f64,
    pub storeys: f64,
    pub lowest_storey: f64,
    /// Plot currently shown.
    pub view_plot: Option<f64>,
    /// A lot not the household's shown open all the same (the building card's "Look inside").
    pub look_inside: Option<f64>,
    /// A Creative game: building and buying are free.
    pub creative: bool,
    /// Careers and build/buy rules from the simulation.
    pub catalog: Option<Rc<Catalog>>,
    pub wall_mode: WallMode,
}

/// Live's panels, menus and story.
#[derive(Debug, Default)]
pub struct Live {
    pub mode: GameMode,
    pub menu: Option<MenuState>,
    pub social_menu: Option<SocialMenuState>,
    pub feed: Vec<FeedEntry>,
    /// The story so far (fetched when the journal opens, then kept up to date).
    pub journal: Vec<SocialEvent>,
    pub journal_open: bool,
    pub town_open: bool,
    pub job_board_open: bool,
    pub planner_open: bool,
    /// The planner's resident; None: the household's template.
    pub planner_for: Option<f64>,
    pub pause_menu: bool,
    /// The camera is watching on its own (the director).
    pub watching: bool,
    /// The mouse moved lately: a quiet interface shows itself again for a moment.
    pub hud_awake: bool,
    /// The household strip's height at the foot of the screen (CSS px).
    pub strip_height: f64,
    /// The catalog shows only what this filter allows.
    pub buy_filter: Option<BuyFilter>,
    /// The chat's newest reply (`GameControls::answer`): how many were asked, and the reply to the last (None
    /// inside: nothing to say).
    pub talk_reply: (u32, Option<Option<String>>),
}

/// Garage tool: what a click does where the pointer is.
#[derive(Debug, Clone, PartialEq)]
pub enum GarageHover {
    Build {
        drive: bool,
        valid: bool,
        reason: Option<String>,
    },
    Sell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PorchMode {
    #[default]
    Door,
    Post,
    Canopy,
    Step,
}

/// Porch tool: what a click does where the pointer is.
#[derive(Debug, Clone, PartialEq)]
pub struct PorchHover {
    /// Build (else take down).
    pub build: bool,
    pub what: String,
    pub price: f64,
    pub valid: bool,
    pub reason: Option<String>,
}

/// The colour studio's item: a thing at home (`object_id`) or the new purchase in hand.
#[derive(Debug, Clone, PartialEq)]
pub struct Customising {
    pub def: String,
    pub object_id: Option<f64>,
}

/// Build mode: what is in hand, the tools and what their previews say.
#[derive(Debug)]
pub struct Build {
    pub build_tab: BuildTab,
    /// The tab Land was opened from: the top bar's Build (and B) go back to it.
    pub before_land: BuildTab,
    pub build_tool: BuildTool,
    pub placing: Option<Placing>,
    /// Owned object picked in Build mode's catalog.
    pub buy_selection: Option<f64>,
    pub customising: Option<Customising>,
    pub land_brush: BrushState,
    pub land: LandState,
    /// A mountain's ghost while it is dragged out (SVG path data, screen pixels).
    pub land_ghost: String,
    pub build_look: BuildLook,
    pub paint_faces: f64,
    pub floor_tiles: f64,
    /// The eyedropper is armed (E), and what a click would pick up.
    pub eyedropper: bool,
    pub pick_hint: Option<String>,
    pub undo_steps: f64,
    pub redo_steps: f64,
    pub build_wall_up: bool,
    pub build_start: Option<[f64; 2]>,
    pub build_cost: f64,
    pub build_edges: f64,
    pub build_valid: bool,
    pub build_why: Option<String>,
    pub build_room: Option<[f64; 2]>,
    pub place_valid: bool,
    pub place_hint: Option<String>,
    pub place_refused: f64,
    pub garage_rot: f64,
    pub garage_hover: Option<GarageHover>,
    pub home_garage: bool,
    pub driveway_garage: bool,
    pub porch_mode: PorchMode,
    pub porch_rot: f64,
    pub porch_size: [f64; 2],
    pub porch_hover: Option<PorchHover>,
}

impl Default for Build {
    fn default() -> Build {
        Build {
            build_tab: BuildTab::Furnish,
            before_land: BuildTab::Furnish,
            build_tool: BuildTool::Wall,
            placing: None,
            buy_selection: None,
            customising: None,
            land_brush: start_brush(LandTool::Raise),
            land: NO_LAND,
            land_ghost: String::new(),
            build_look: BuildLook {
                cover: 0.0,
                floor: 1.0,
                form: 0.0,
                door: 0.0,
                window: 0.0,
                fence: 0.0,
                stair: 0.0,
            },
            paint_faces: 0.0,
            floor_tiles: 0.0,
            eyedropper: false,
            pick_hint: None,
            undo_steps: 0.0,
            redo_steps: 0.0,
            build_wall_up: false,
            build_start: None,
            build_cost: 0.0,
            build_edges: 0.0,
            build_valid: true,
            build_why: None,
            build_room: None,
            place_valid: true,
            place_hint: None,
            place_refused: 0.0,
            garage_rot: 0.0,
            garage_hover: None,
            home_garage: false,
            driveway_garage: false,
            porch_mode: PorchMode::Door,
            porch_rot: 0.0,
            porch_size: [2.0, 2.0],
            porch_hover: None,
        }
    }
}

/// The performance overlay and reports.
#[derive(Debug, Default)]
pub struct Debug {
    pub perf_open: bool,
    pub stats: Option<RenderStats>,
    pub threads: Option<SimThreadStats>,
    pub shared_memory: bool,
    /// A debug report is being saved.
    pub debug_saving: bool,
    /// What `GameControls::debug_report` (where it went) or `current_state` (the save data) answered last.
    pub answer: Option<Result<String, String>>,
}

/// The game as the interface reads it.
#[derive(Debug)]
pub struct Game {
    pub clock: Tracked<Clock>,
    pub people: Tracked<People>,
    pub place: Tracked<Place>,
    pub live: Tracked<Live>,
    pub build: Tracked<Build>,
    pub debug: Tracked<Debug>,
    pub toasts: Tracked<Toasts>,
}

impl Default for Game {
    fn default() -> Game {
        Game {
            clock: Tracked::new(Clock {
                day: 1.0,
                minute: 480.0,
                speed: 1.0,
                quiet: false,
                weekday: 0.0,
                lifespan: Lifespan::Normal,
                player_moves: true,
            }),
            people: Tracked::default(),
            place: Tracked::new(Place {
                plots: Rc::default(),
                flats: Rc::default(),
                home_area: None,
                objects: Rc::default(),
                rooms: Vec::new(),
                storey: 0.0,
                storeys: 1.0,
                lowest_storey: 0.0,
                view_plot: None,
                look_inside: None,
                creative: false,
                catalog: None,
                wall_mode: WallMode::Cutaway,
            }),
            live: Tracked::default(),
            build: Tracked::default(),
            debug: Tracked::default(),
            toasts: Tracked::default(),
        }
    }
}

impl Game {
    /// Whether the household can pay `cost` for building or buying (always, in Creative).
    pub fn affords(&self, cost: f64) -> bool {
        self.place.creative || cost <= self.people.funds
    }

    /// Build mode with the catalog in hand: clicks pick, place and move furniture rather than build.
    pub fn furnishing(&self) -> bool {
        self.live.mode == GameMode::Build && self.build.build_tab == BuildTab::Furnish
    }

    pub fn toast(&mut self, text: &str, now: f64) {
        self.toasts.say(text, now, TOAST_MS);
    }
}

/// Walls up → cutaway → down → up (the W key and the top-bar button).
pub fn next_wall_mode(mode: WallMode) -> WallMode {
    match mode {
        WallMode::Up => WallMode::Cutaway,
        WallMode::Cutaway => WallMode::Down,
        WallMode::Down => WallMode::Up,
    }
}

/// A tag the player clicked, kept open as a card, or a building clicked in the play view (`townHud.chosen`).
#[derive(Debug, Clone, PartialEq)]
pub enum ChosenKind {
    Person { sim: f64, plot: Option<f64> },
    Place { place: f64, plot: Option<f64> },
    Flats { plot: f64 },
    Home { plot: f64 },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Chosen {
    pub kind: ChosenKind,
    /// The tag's words when it was clicked.
    pub title: String,
    pub detail: String,
}

/// One of the household away at no place the town has: no tag, so the Today card lists them.
#[derive(Debug, Clone, PartialEq)]
pub struct Away {
    pub id: f64,
    pub name: String,
    pub text: String,
}

/// The town view's HUD state (`townHud`); the tag filters are `persist::Prefs`'s.
#[derive(Debug, Default)]
pub struct TownHud {
    /// The town view is in (the tags show), and the tags' fade (0..1, in steps of 0.05).
    pub on: bool,
    pub fade: f64,
    /// The town view has begun: the household's own tags show from there, by `mine`.
    pub near: bool,
    pub mine: f64,
    pub chosen: Option<Chosen>,
    pub away: Vec<Away>,
}

/// What the town map draws besides the plots (`townMap`): the town's ground and its presentation data. Its live
/// layer (dots, the camera, a resident's spot, the ground's height) is asked of the session (`Session::map_dots`).
#[derive(Debug, Default)]
pub struct TownMap {
    pub world: Option<TownGround>,
    /// A lot for the map to pick when it opens: the map takes it and clears it.
    pub pick: Option<f64>,
}

#[derive(Debug, Clone)]
pub struct TownGround {
    pub width: f64,
    pub depth: f64,
    pub meta: Option<Rc<WorldMeta>>,
}

/// A change of the household's funds floating off for a moment.
#[derive(Debug, Clone, PartialEq)]
pub struct MoneyFloat {
    pub id: u32,
    pub amount: f64,
    /// Where it floats from (the pointer in Build; None: off the funds).
    pub at: Option<[f64; 2]>,
    /// When it goes (ms).
    pub until: f64,
}

/// The money each change of the household's funds brings or takes (`MoneyFloats`).
#[derive(Debug)]
pub struct MoneyFloats {
    /// The changes showing, oldest first.
    pub shown: Vec<MoneyFloat>,
    next: u32,
    funds: Option<f64>,
    ms: f64,
    most: usize,
}

impl MoneyFloats {
    /// `ms`: how long each shows; `most`: how many show at once.
    pub fn new(ms: f64, most: usize) -> MoneyFloats {
        MoneyFloats {
            shown: Vec::new(),
            next: 0,
            funds: None,
            ms,
            most,
        }
    }

    /// The funds now: the change since the last ones floats off, if `show`. The change that floated off (0: none).
    pub fn note(&mut self, funds: f64, show: bool, at: Option<[f64; 2]>, now: f64) -> f64 {
        let was = self.funds.replace(funds);
        let Some(was) = was else { return 0.0 };
        // (`Math.round(funds - was) === 0`.)
        if !show || (funds - was + 0.5).floor() == 0.0 {
            return 0.0;
        }
        let amount = funds - was;
        self.shown.push(MoneyFloat {
            id: self.next,
            amount,
            at,
            until: now + self.ms,
        });
        self.next += 1;
        let over = self.shown.len().saturating_sub(self.most);
        self.shown.drain(..over);
        amount
    }

    /// Lets go of the floats whose time is up; whether one went.
    pub fn tick(&mut self, now: f64) -> bool {
        let before = self.shown.len();
        self.shown.retain(|f| f.until > now);
        self.shown.len() != before
    }
}

/// Why the game can't go on (the crash screen's kinds the session raises).
#[derive(Debug, Clone, PartialEq)]
pub struct Crash {
    /// `sim`: the simulation stopped; `render`: drawing broke.
    pub kind: &'static str,
    pub detail: String,
}

/// What the session reads of the app: a window over the game, and the crash screen. (The New game's steps are the
/// menus' flows.)
#[derive(Debug, Default)]
pub struct AppView {
    /// A settings, load or credits window is open over the game.
    pub overlay: bool,
    /// The game can't go on (the first reason is kept).
    pub crash: Option<Crash>,
}

impl AppView {
    pub fn crashed(&mut self, crash: Crash) {
        self.crash.get_or_insert(crash);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_group_counts_its_writes_and_not_its_reads() {
        let mut game = Game::default();
        let before = game.clock.generation();
        assert_eq!(game.clock.day, 1.0);
        put!(game.clock, day, 1.0);
        assert_eq!(game.clock.generation(), before);
        put!(game.clock, day, 2.0);
        assert_eq!(game.clock.generation(), before + 1);
        assert_eq!(game.live.generation(), 0);
    }

    // The same words are shown afresh, a toast with buttons stays.
    #[test]
    fn toasts_are_not_stacked() {
        let mut t = Toasts::default();
        t.say("a", 0.0, 100.0);
        t.ask("a", None, vec![ToastAction::default()]);
        let last = t.say("a", 10.0, 100.0);
        assert_eq!(t.list.len(), 2);
        assert_eq!(t.list[1].id, last);
        t.drop(last);
        assert_eq!(t.list.len(), 1);
    }

    // `MoneyFloats.note`: nothing the first time, nothing for under half a unit, the newest `most` kept.
    #[test]
    fn money_floats() {
        let mut m = MoneyFloats::new(1000.0, 2);
        assert_eq!(m.note(100.0, true, None, 0.0), 0.0);
        assert_eq!(m.note(100.4, true, None, 0.0), 0.0);
        assert_eq!(m.note(150.4, false, None, 0.0), 0.0);
        assert_eq!(m.note(200.4, true, None, 0.0), 50.0);
        m.note(100.0, true, None, 10.0);
        m.note(90.0, true, None, 20.0);
        assert_eq!(m.shown.iter().map(|f| f.id).collect::<Vec<_>>(), [1, 2]);
        assert!(m.tick(1015.0));
        assert_eq!(m.shown.len(), 1);
    }

    #[test]
    fn wall_modes_go_round() {
        assert_eq!(next_wall_mode(WallMode::Up), WallMode::Cutaway);
        assert_eq!(next_wall_mode(WallMode::Cutaway), WallMode::Down);
        assert_eq!(next_wall_mode(WallMode::Down), WallMode::Up);
    }
}
