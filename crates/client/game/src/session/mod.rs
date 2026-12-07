//! A game session (`game/session.ts`, RUST-PLAN.md 5 and 8.3 G-10): what the player's input, the simulation's
//! updates and the passing frames do to the game's state, and what they ask of the simulation, the renderer, the
//! saves and the sound.
//!
//! The TS session is one closure that writes stores and calls the renderer and the bridge as it goes. Here it is
//! events → state → effects: every entry (`key`, `click`, a control, `deliver`, `frame`) changes `Session::game`
//! and queues `Effect`s; the app drains them after each (`Session::take`) and performs them on the bridge, the
//! camera, the lot and the saves. What the session must read of the picture in the same frame (a pick, a head on
//! screen, the camera's target) it asks through `Seen`. So the whole session runs natively in tests, against golden
//! traces taken from the TS client (`tests/golden`, `tools/bench/session-trace.mjs`).
//!
//! Build mode, the director, walk mode and the Land tab are other packages' (G-11, G-12): the session calls them
//! through `parts`' traits, which do nothing until those packages hand in their own.

pub mod autosave;
pub mod controls;
pub mod frame;
pub mod hooks;
pub mod keys;
pub mod parts;
pub mod picking;
pub mod story;
pub mod world;

use crate::bridge::World;
use crate::state::{AppView, BuildTab, Crash, Game, GameMode, TOAST_MS, TownHud, TownMap};
use client_base::content_index::Content;
use client_base::protocol_build::ItemPlacement;
use client_base::protocol_command::Command;
use client_base::protocol_town::{LotsAndFlats, lot_of};
use client_base::protocol_ui::{Catalog, Routine};
use client_base::render_types::{GameShot, WallMode};
use client_base::settings::Settings;
use client_base::snapshot_layout::SnapshotLayout;
use client_logic::open_lots::{OpenFlat, OpenLots, OpenSim, may_open};
use client_logic::speed::{GameSpeed, SpeedHold};
use client_logic::ui_updates::UiMirror;
use std::cell::RefCell;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

pub use parts::{BuildMode, Director, LandMode, Walk, WalkTick};

/// What the session asks of the rest of the client, in the order it asked.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// A command for the simulation (`bridge.send`).
    Send(Command),
    /// The resident whose details the HUD updates carry (`bridge.inspect`).
    Inspect(Option<f64>),
    /// The lot whose geometry the simulation sends (`bridge.setView`: x0, z0, x1, z1; None: the whole town's).
    View(Option<[f64; 4]>),
    /// The whole story so far (`bridge.requestEvents`), answered with `Session::journal`.
    Events,
    /// What `actor` may do with `target` (`bridge.requestSocialOptions`), answered with `Session::social_options`.
    SocialOptions {
        actor: f64,
        target: f64,
    },
    /// The HUD from a full update (`bridge.resyncUi`).
    ResyncUi,
    /// An interface sound (`ui/sfx.ts` `play`).
    Sound(&'static str),
    /// The storey in view (`renderer.setStorey`).
    Storey(f64),
    Walls(WallMode),
    /// The resident under the selection marker (`renderer.setSelectedSim`).
    Selected(Option<f64>),
    /// The resident the camera follows (`renderer.followSim`).
    Follow(Option<f64>),
    /// The camera's target put there (`renderer.focus`).
    Focus {
        x: f64,
        z: f64,
    },
    /// A flight across the world (`renderer.flyTo`).
    FlyTo {
        x: f64,
        z: f64,
    },
    /// A glide to a place (`renderer.glideTo`); landed, `Session::glided` is told.
    GlideTo {
        x: f64,
        z: f64,
        radius: Option<f64>,
        select: Option<f64>,
    },
    /// Walk mode: the camera in resident row `row`'s head (`renderer.setWalkView`; None: the orbit camera again),
    /// answered with `Walk::looked_from` (the heading it starts at); and the walker's look turned.
    WalkView(Option<usize>),
    WalkLook {
        heading: f64,
        pitch: f64,
    },
    /// The camera's shot (`renderer.setGameShot`); None: the player's camera again.
    Shot(Option<GameShot>),
    /// At super speed the sim's full-detail area is only the chunks round the camera's (`renderer.setDetailTight`).
    DetailTight(bool),
    /// The thing in hand, hidden where it stood (`renderer.setHeldObject`): said only when it changes.
    Held(Option<f64>),
    /// The tile under the pointer (`renderer.setHoverTile`).
    HoverTile(Option<[f64; 2]>),
    /// The game saved into slot `id` (`store`), answered with `Session::saved`.
    Save {
        name: String,
        id: String,
        autosave: bool,
    },
    /// The game saved into the older of its two autosaves (`storeAutosave`), answered with `Session::saved`.
    Autosave,
    /// The home kept as a blueprint under `name` (`saveBlueprint`), answered with a toast.
    SaveBlueprint {
        name: String,
    },
    /// The blueprint `id` of this browser built at home (`buildBlueprint`).
    BuildBlueprint {
        id: String,
    },
    /// A debug report saved (`debugReport`), and the game's state as text (`currentState`): answered into
    /// `Debug::answer`.
    Report {
        note: String,
    },
    StateText,
    /// The crash screen (`app.crashed`).
    Crash(Crash),
    /// The town's other files streamed in, now the game is shown (`prefetch(restUrls)`).
    StreamTown,
    /// The catalog's pictures are held back (Live's frames are not for them) or may be drawn (`holdAhead`).
    CatalogHold(bool),
    /// The catalog's pictures drawn ahead in idle moments (`prefetchCatalog`).
    CatalogAhead,
    /// Two of the player's talk (`voices.playerConversation`).
    Conversation {
        a: f64,
        b: f64,
    },
    /// What `with` answers `from`'s `words` (`voices.answer`), answered with `Session::answered`.
    Answer {
        with: f64,
        from: f64,
        words: String,
        before: String,
    },
}

/// What a pointer's ray meets (`renderer.pick`).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Pick {
    /// The floor in view under it (x, z in lot tiles).
    pub ground: Option<[f64; 2]>,
    pub object_id: Option<f64>,
    pub item_id: Option<f64>,
}

/// What the session reads of the picture and of the simulation's newest snapshot, in the frame it acts in (the
/// renderer's synchronous read-backs, `render-plan/inventory/interface.md` 2.4).
pub trait Seen {
    /// The newest snapshot and its layout (None before the first).
    fn snapshot(&self) -> Option<(&[f32], &SnapshotLayout)>;
    fn pick(&self, x: f64, y: f64) -> Pick;
    /// Where resident row `row`'s head is drawn (None: not drawn).
    fn sim_head(&self, row: usize) -> Option<[f64; 3]>;
    /// A world point on the canvas (CSS pixels; None: behind the camera).
    fn project(&self, x: f64, y: f64, z: f64) -> Option<[f64; 2]>;
    /// Where resident `id` stands, drawn or simulated (x, z; None: away or unknown).
    fn sim_spot(&self, id: f64) -> Option<[f64; 2]>;
    fn camera_target(&self) -> [f64; 3];
    /// The town view's blend (0: the play view).
    fn town_blend(&self) -> f64;
    /// The plot of the house or building under a canvas point, past the lot in view (`renderer.buildingAt`).
    fn building_at(&self, x: f64, y: f64) -> Option<f64>;
    /// The camera's ray through a canvas point (origin, direction; game space), for Build mode's drags.
    fn ray(&self, _x: f64, _y: f64) -> Option<([f64; 3], [f64; 3])> {
        None
    }
}

/// The cost rules of RUST-PLAN.md 5 that are the session's, each with its count (`__gameStats().session`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Counts {
    /// The storey followed a resident (a build of the lot's cutaway), and the times it was left alone because the
    /// camera was away from the lot (nobody would have seen it).
    pub storey_follows: u32,
    pub storey_unseen: u32,
    /// The town's other files asked for: once, at the reveal.
    pub town_streams: u32,
    /// The catalog's pictures asked ahead, and the times that waited for the town's stream to fall quiet first.
    pub catalog_aheads: u32,
    pub catalog_waits: u32,
    /// The HUD started over from a full update (back from a hidden tab).
    pub ui_resyncs: u32,
    /// Frames that named the thing in hand, and the times it had changed (only those reach the renderer).
    pub held_frames: u32,
    pub held_changes: u32,
    /// The flats of the building in view asked whether they may open (at most every 250 ms).
    pub flats_asks: u32,
    /// The town map's dots worked out (the map asks twice a second while open).
    pub map_dots: u32,
    /// The quiet interface woken by the mouse.
    pub hud_wakes: u32,
    /// HUD updates applied, and those that changed nothing the interface shows but the clock.
    pub ui_updates: u32,
    pub ui_unchanged: u32,
    /// Worlds taken in.
    pub worlds: u32,
}

/// The flats of the building in view are asked again this often (ms; `FLATS_ASK_MS`).
pub const FLATS_ASK_MS: f64 = 250.0;

/// What a session starts from.
pub struct Start {
    pub content: Rc<Content>,
    /// The simulation's ready message: careers and build/buy rules, and the speed the game was saved at.
    pub catalog: Catalog,
    pub saved_speed: f64,
    /// The player's household (its address until a family moves in), and the game this is (its saves carry it).
    pub household: String,
    pub game_id: String,
    /// A state the tests wrote keeps its own free will as it opens (`?state=`).
    pub state_page: bool,
}

pub struct Session {
    pub game: Game,
    pub town_hud: TownHud,
    pub town_map: TownMap,
    pub app: AppView,
    /// The settings as last applied (`applySettings`).
    pub settings: Settings,
    pub counts: Counts,
    /// Build mode (G-11), the director, walk mode and the Land tab (G-12).
    pub build: Box<dyn BuildMode>,
    pub director: Box<dyn Director>,
    pub walk: Box<dyn Walk>,
    pub land: Box<dyn LandMode>,
    pub(crate) content: Rc<Content>,
    pub(crate) world: Option<Rc<World>>,
    /// The lot the last world structure showed (edit feedback compares worlds of the same lot).
    pub(crate) world_view: Option<f64>,
    pub(crate) focused: bool,
    pub(crate) last_event: f64,
    /// Whether the first update's story (the history) has been seen.
    pub(crate) story_seen: bool,
    pub(crate) mirror: UiMirror,
    pub(crate) routines_seen: Option<Vec<Routine>>,
    /// When the player last chose a storey, and when the storey is next checked against the resident looked at.
    pub(crate) storey_chosen_at: f64,
    pub(crate) storey_check_at: f64,
    /// Last time the player touched anything (ms).
    pub(crate) last_input: f64,
    /// At the start of a game: when the camera starts watching (0: not pending).
    pub(crate) watch_at: f64,
    /// The wall mode to give back when the director lets go.
    pub(crate) player_walls: Option<WallMode>,
    /// Speed before a big moment slowed the game down, and until when.
    pub(crate) slowed_from: Option<f64>,
    pub(crate) slow_until: f64,
    /// Fixed-step playback (a benchmark holds the camera and the clock).
    pub stepping: bool,
    pub(crate) speed: GameSpeed,
    speed_sent: Rc<RefCell<Vec<f64>>>,
    pub(crate) revealed: bool,
    /// Until when the quiet interface stays awake, and the framed house's shot lasts (ms).
    pub(crate) hud_until: f64,
    pub(crate) shot_until: Option<f64>,
    pub(crate) autosave: autosave::Autosave,
    /// The free will setting last sent (None: not yet).
    pub(crate) autonomy: Option<bool>,
    pub(crate) walk_saved: Option<(WallMode, f64, f64)>,
    /// The simulation stopped for good.
    pub(crate) stopped_with: Option<String>,
    /// The lamps off and the curtains shut, as the newest delivery had them.
    pub(crate) lamps_off: Rc<BTreeSet<i64>>,
    pub(crate) curtains_shut: Rc<BTreeSet<i64>>,
    pub(crate) items: Rc<Vec<ItemPlacement>>,
    /// The thing in hand and the tile under the pointer as last told to the renderer.
    pub(crate) held: Option<Option<f64>>,
    pub(crate) hover: Option<[f64; 2]>,
    pub(crate) flats_asked_at: f64,
    /// The stream fell quiet at (ms): the catalog's pictures are asked ahead a while after.
    pub(crate) pictures_at: Option<f64>,
    /// Chats asked so far.
    pub(crate) talks: u32,
    /// This entry's time (ms, the frame's clock).
    pub(crate) now: f64,
    effects: Vec<Effect>,
}

impl Session {
    /// A game the simulation is ready with, held paused until `reveal`.
    pub fn new(start: Start, settings: &Settings, now: f64) -> Session {
        let Start {
            content,
            catalog,
            saved_speed,
            household,
            game_id,
            state_page,
        } = start;
        let household = household.as_str();
        let speed_sent = Rc::new(RefCell::new(Vec::new()));
        let sent = speed_sent.clone();
        let mut game = Game::default();
        game.place.catalog = Some(Rc::new(catalog));
        game.people.household = household.to_string();
        game.debug.shared_memory = true;
        let mut session = Session {
            game,
            town_hud: TownHud::default(),
            town_map: TownMap::default(),
            app: AppView::default(),
            settings: settings.clone(),
            counts: Counts::default(),
            build: Box::new(crate::build::BuildBuy::new(content.clone())),
            director: Box::new(parts::Absent),
            walk: Box::new(parts::Absent),
            land: Box::new(parts::Absent),
            content,
            world: None,
            world_view: None,
            focused: false,
            last_event: -1.0,
            story_seen: false,
            mirror: UiMirror::new(),
            routines_seen: None,
            storey_chosen_at: f64::NEG_INFINITY,
            storey_check_at: 0.0,
            last_input: now,
            watch_at: 0.0,
            player_walls: None,
            slowed_from: None,
            slow_until: 0.0,
            stepping: false,
            speed: GameSpeed::new(Box::new(move |s| sent.borrow_mut().push(s)), saved_speed),
            speed_sent,
            revealed: false,
            hud_until: 0.0,
            shot_until: None,
            autosave: autosave::Autosave::new(household, game_id),
            autonomy: state_page.then_some(settings.autonomy),
            walk_saved: None,
            stopped_with: None,
            lamps_off: Rc::default(),
            curtains_shut: Rc::default(),
            items: Rc::default(),
            held: None,
            hover: None,
            flats_asked_at: f64::NEG_INFINITY,
            pictures_at: None,
            talks: 0,
            now,
            effects: Vec::new(),
        };
        session.apply_settings(settings.clone());
        let walls = session.game.place.wall_mode;
        session.effects.push(Effect::Walls(walls));
        session
    }

    /// What was asked since the last call, in order.
    pub fn take(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    /// Whether anything is waiting in `take`.
    pub fn asked(&self) -> bool {
        !self.effects.is_empty()
    }

    /// The time of what follows (ms): each entry from outside says it first.
    pub fn at(&mut self, now: f64) {
        self.now = now;
    }

    /// The game's content (the HUD's words and icons).
    pub fn content(&self) -> &Content {
        &self.content
    }

    pub fn world(&self) -> Option<&Rc<World>> {
        self.world.as_ref()
    }

    pub fn revealed(&self) -> bool {
        self.revealed
    }

    /// The simulation still runs: the game can be saved.
    pub fn alive(&self) -> bool {
        self.stopped_with.is_none()
    }

    pub(crate) fn push(&mut self, effect: Effect) {
        self.effects.push(effect);
    }

    pub(crate) fn send(&mut self, command: Command) {
        self.effects.push(Effect::Send(command));
    }

    /// A command for the simulation from outside the game's own rules (the debug hooks' `__send`).
    pub fn command(&mut self, command: Command) {
        self.send(command);
    }

    pub(crate) fn play(&mut self, sound: &'static str) {
        self.effects.push(Effect::Sound(sound));
    }

    pub fn toast(&mut self, text: &str) {
        self.game.toasts.say(text, self.now, TOAST_MS);
    }

    /// The speeds `GameSpeed` sent become commands; the speed shown follows (`new GameSpeed((running) => …)`).
    pub(crate) fn flush_speed(&mut self) {
        let sent: Vec<f64> = self.speed_sent.borrow_mut().drain(..).collect();
        for running in sent {
            self.send(Command::SetSpeed { speed: running });
            self.game.clock.speed = running;
            self.push(Effect::DetailTight(running >= frame::TIGHT_SPEED));
        }
    }

    /// The settings changed (`applySettings`; the renderer's part is the app's).
    pub fn apply_settings(&mut self, s: Settings) {
        if Some(s.autonomy) != self.autonomy {
            self.autonomy = Some(s.autonomy);
            self.send(Command::SetAutonomy {
                enabled: s.autonomy,
                household: None,
            });
        }
        // (Not in fixed-step playback: its frames are the ticks they ask for.)
        self.send(Command::SetAutoFast {
            enabled: s.skip_quiet_hours && !self.stepping,
        });
        self.autosave.set_minutes(s.autosave_minutes, self.now);
        self.director.settings(&s);
        self.settings = s;
    }

    /// Pauses for menus; `false` restores the previous speed.
    pub fn set_menu_pause(&mut self, paused: bool) {
        self.speed.hold(SpeedHold::Menu, paused, self.now);
        self.flush_speed();
    }

    pub(crate) fn lots(&self) -> Option<LotsAndFlats<'_>> {
        let w = self.world.as_ref()?;
        Some(LotsAndFlats {
            plots: &w.plots,
            flats: w.flats.as_ref().map(|f| f.as_slice()),
        })
    }

    /// The ground lot the home is on: a flat's building, else the home's lot.
    pub fn home_lot(&self) -> Option<f64> {
        let home = self.game.people.home_plot()?;
        Some(self.lots().map_or(home, |l| lot_of(&l, home)))
    }

    /// Whether plot `plot` may be shown open now: the home, one of the household there, or looked inside; a building
    /// of flats if one of its flats may, unless `by_flats` is false (by the plot alone, as the renderer asks of each
    /// flat of the building in view).
    pub fn may_open_now(&self, plot: f64, by_flats: bool) -> bool {
        let people = &self.game.people;
        let mine: HashSet<u64> = people.player_sims().iter().map(|id| *id as u64).collect();
        // (Only the household's can open a lot: the rest of the town is left out.)
        let sims: Vec<OpenSim> = people
            .sims
            .iter()
            .filter(|s| mine.contains(&(s.id as u64)))
            .map(|s| OpenSim {
                id: s.id,
                plot: s.plot,
                away_until: s.away_until,
            })
            .collect();
        let flats: Option<Vec<OpenFlat>> = by_flats
            .then(|| self.world.as_ref()?.flats.as_ref())
            .flatten()
            .map(|f| f.iter().map(|f| OpenFlat { id: f.id, of: f.of }).collect());
        may_open(
            plot,
            &OpenLots {
                home: people.home_plot(),
                look_inside: self.game.place.look_inside,
                sims: &sims,
                mine: &mine,
                flats: flats.as_deref(),
            },
        )
    }

    /// Whether the flats of the building in view should be asked again now (`FLATS_ASK_MS`): the renderer then asks
    /// `may_open_now(flat, false)` of each.
    pub fn flats_due(&mut self, now: f64) -> bool {
        if now - self.flats_asked_at < FLATS_ASK_MS {
            return false;
        }
        self.flats_asked_at = now;
        self.counts.flats_asks += 1;
        true
    }

    /// Build mode's Land tab is up.
    pub(crate) fn land_tab(&self) -> bool {
        self.game.live.mode == GameMode::Build && self.game.build.build_tab == BuildTab::Land
    }

    /// Build mode's Home tab: the rooms at home tinted by their scores (`roomOverlayOn`).
    pub fn room_overlay_on(&self) -> bool {
        self.game.live.mode == GameMode::Build
            && self.game.build.build_tab == BuildTab::Home
            && self.world.is_some()
            && self.world_view == self.home_lot()
    }

    /// The lot in view closes up when nothing keeps it open any more: the home is shown again, the camera left
    /// where it is. Not while following someone (their lot is shown).
    pub(crate) fn close_up(&mut self) {
        let home = self.game.people.home_plot();
        let (Some(view), Some(home)) = (self.game.place.view_plot, home) else {
            return;
        };
        let people = &self.game.people;
        if self.game.live.mode != GameMode::Live
            || people.follow.is_some()
            || people.walking.is_some()
            || self.may_open_now(view, true)
        {
            return;
        }
        self.show_plot(home, false);
    }

    /// Switches the view to a lot: the simulation sends that lot's geometry, then the scene is rebuilt. The camera
    /// moves to its middle, unless it is going along with someone the player follows. A flat is shown as its
    /// building (the lot in view), on the flat's storey.
    pub fn show_plot(&mut self, plot: f64, aim: bool) {
        let Some(lots) = self.lots() else { return };
        let lot = lot_of(&lots, plot);
        let flat = client_base::protocol_town::flat_of(&lots, plot).map(|f| f.storey);
        let Some(p) = lots.plots.get(lot as usize).filter(|_| lot >= 0.0) else {
            return;
        };
        let (x, z, w, d) = (p.x, p.z, p.w, p.d);
        // (The storey stays a while, as one the player chose, rather than following a resident elsewhere in the
        // building.)
        if let Some(storey) = flat {
            self.storey_chosen_at = self.now;
            self.set_storey_now(storey);
        }
        if Some(lot) == self.game.place.view_plot && !aim {
            return;
        }
        self.game.place.view_plot = Some(lot);
        if aim && self.game.people.follow.is_none() {
            self.push(Effect::Focus {
                x: x + w / 2.0,
                z: z + d / 2.0,
            });
        }
        self.push(Effect::View(Some([x, z, x + w, z + d])));
    }

    /// The storey in view, held to the lot's (`setStorey` inside the session).
    pub(crate) fn set_storey_now(&mut self, storey: f64) {
        let place = &self.game.place;
        let k = storey.min(place.storeys - 1.0).max(place.lowest_storey);
        if k == place.storey {
            return;
        }
        self.game.place.storey = k;
        self.push(Effect::Storey(k));
        // The grid and previews move to the storey's rows.
        self.build.mode_changed(&mut self.game, &mut self.effects);
    }
}

/// The HUD's way to the game (U-03): the state its panels write, and the town view's glide.
impl client_ui::screens::live::Play for Session {
    fn game_mut(&mut self) -> &mut Game {
        &mut self.game
    }

    fn town_hud_mut(&mut self) -> &mut TownHud {
        &mut self.town_hud
    }

    fn town_map_mut(&mut self) -> &mut TownMap {
        &mut self.town_map
    }

    fn glide(&mut self, x: f64, z: f64, radius: Option<f64>, select: Option<f64>) {
        self.go_to(world::GoTo {
            x,
            z,
            radius,
            select,
        });
    }
}

/// Build mode's screens' way to the game (U-04): the state their panels write, and an interface sound.
impl client_ui::screens::build::Host for Session {
    fn game_mut(&mut self) -> &mut Game {
        &mut self.game
    }

    fn sound(&mut self, name: &'static str) {
        self.play(name);
    }
}

#[cfg(test)]
pub(crate) mod tests;
