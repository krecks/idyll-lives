//! The session's seams to Build mode (G-11), the director, walk mode and the Land tab (G-12): what `session.ts`
//! calls of `BuildBuyInput`, `Director`, `WalkMode` and `LandMode`, each as a trait whose methods do nothing by
//! default. A package hands in its own (`Session::build`, `director`, `walk`, `land`) and may widen its trait: the
//! calls here are only those the session itself makes.

use super::{Effect, Seen};
use crate::bridge::World;
use crate::state::Game;
use client_base::protocol_town::PlotInfo;
use client_base::protocol_ui::SocialEvent;
use client_base::render_types::WallMode;

/// What a world update did in Build mode's eyes (`editFeedback`, `addedObjects`, `liveAdded`).
#[derive(Debug, Default, PartialEq)]
pub struct Edited {
    /// The sound of what the simulation just accepted.
    pub sound: Option<&'static str>,
    /// The things just placed or set up (their first use is worth a look).
    pub built: Vec<f64>,
    /// Something new was set up at home in Live (sim-core `setup.rs`): it springs into place with its sound.
    pub appeared: bool,
}

/// What the eyedropper picked up.
#[derive(Debug, Clone, PartialEq)]
pub enum Picked {
    Tool(crate::state::BuildTool),
    Thing(crate::state::Placing),
}

/// Build and Buy (`BuildBuyInput`).
pub trait BuildMode {
    /// Walk mode's reach (`walk_rules::wall_on_line`): whether a wall or a window, not a doorway or a fence, stands
    /// between two neighbouring tiles.
    fn wall_across(&self, _ax: f64, _az: f64, _bx: f64, _bz: f64) -> bool {
        false
    }
    /// Drops what is in hand or being drawn; whether there was something. (The default is the state's share of
    /// `BuildBuyInput.cancel`; Build mode adds its previews, handles and the camera's drag.)
    fn cancel(&mut self, game: &mut Game, out: &mut Vec<Effect>) -> bool {
        // Something owned in hand goes back where it was, still picked.
        let held = game
            .furnishing()
            .then(|| game.build.placing.as_ref().and_then(|p| p.object_id))
            .flatten();
        if let Some(held) = held {
            game.build.placing = None;
            self.clear_previews(game, out);
            game.build.buy_selection = Some(held);
            return true;
        }
        let build = &game.build;
        if build.placing.is_some() || build.build_start.is_some() || build.buy_selection.is_some() {
            let build = &mut *game.build;
            build.placing = None;
            build.build_start = None;
            build.buy_selection = None;
            self.clear_previews(game, out);
            return true;
        }
        false
    }
    /// The mode, the tab or the storey changed: the grid and previews follow.
    fn mode_changed(&mut self, game: &mut Game, out: &mut Vec<Effect>) {
        self.clear_previews(game, out);
    }
    /// (The default: what the previews said, taken back.)
    fn clear_previews(&mut self, game: &mut Game, _out: &mut Vec<Effect>) {
        let b = &game.build;
        if b.build_cost == 0.0
            && b.paint_faces == 0.0
            && b.floor_tiles == 0.0
            && !b.build_wall_up
            && b.build_edges == 0.0
            && b.build_valid
            && b.build_why.is_none()
            && b.build_room.is_none()
            && b.place_valid
            && b.place_hint.is_none()
            && b.garage_hover.is_none()
            && b.porch_hover.is_none()
        {
            return;
        }
        let b = &mut *game.build;
        b.build_cost = 0.0;
        b.paint_faces = 0.0;
        b.floor_tiles = 0.0;
        b.build_wall_up = false;
        b.build_edges = 0.0;
        b.build_valid = true;
        b.build_why = None;
        b.build_room = None;
        b.place_valid = true;
        b.place_hint = None;
        b.garage_hover = None;
        b.porch_hover = None;
    }
    /// Something carried goes back where it stood (an undo may move or remove it).
    fn drop_owned(&mut self, game: &mut Game, out: &mut Vec<Effect>) {
        if game
            .build
            .placing
            .as_ref()
            .is_some_and(|p| p.object_id.is_some())
        {
            self.cancel(game, out);
        }
    }
    /// The thing in hand changed (turned, coloured): its ghost follows.
    fn rehover(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn set_structure(&mut self, _world: &World) {}
    fn objects_changed(&mut self, _game: &mut Game) {}
    /// What the world just taken in changed, against the one before (`same_view`: both show the lot in view).
    fn edited(&mut self, _was: &World, _now: &World, _game: &Game, _same_view: bool) -> Edited {
        Edited::default()
    }
    fn rotate_garage(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn rotate_porch(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn build_driveway_garage(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn sell_garage(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn remove_porch_here(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn porch_changed(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    /// The eyedropper is armed: the next click picks.
    fn picking(&self, game: &Game) -> bool {
        game.live.mode == crate::state::GameMode::Build && game.build.eyedropper
    }
    fn pick(
        &mut self,
        _ground: Option<[f64; 2]>,
        _object: Option<f64>,
        _game: &mut Game,
    ) -> Option<Picked> {
        None
    }
    fn click(
        &mut self,
        _ground: Option<[f64; 2]>,
        _object: Option<f64>,
        _game: &mut Game,
        _out: &mut Vec<Effect>,
    ) {
    }
    fn hover(
        &mut self,
        _ground: Option<[f64; 2]>,
        _object: Option<f64>,
        _at: [f64; 2],
        _game: &mut Game,
        _out: &mut Vec<Effect>,
    ) {
    }
    /// The left button went down: true takes the gesture (a wall being drawn).
    fn press(
        &mut self,
        _ground: Option<[f64; 2]>,
        _at: [f64; 2],
        _game: &mut Game,
        _out: &mut Vec<Effect>,
    ) -> bool {
        false
    }
    fn release(
        &mut self,
        _ground: Option<[f64; 2]>,
        _moved: bool,
        _game: &mut Game,
        _out: &mut Vec<Effect>,
    ) {
    }
    fn cancel_drawing(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) -> bool {
        false
    }
    fn abort_press(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    /// Whether the chair `object` is pulled up to a table (dining there is offered).
    fn at_table(&self, _object: f64) -> bool {
        false
    }
    /// The home's lot as Build mode has it.
    fn home(&self) -> Option<PlotInfo> {
        None
    }
    /// Each frame: the resize handles follow what is picked.
    fn sync_handles(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    /// The pointer is at `at` (CSS px) before a hover, press, click or release: its ray and the arrow under it.
    fn pointer(&mut self, _seen: &dyn Seen, _at: [f64; 2]) {}
    /// Alt and Shift as a key or a pointer event had them (the eyedropper, the free snap).
    fn modifiers(&mut self, _alt: bool, _shift: bool, _game: &mut Game, _out: &mut Vec<Effect>) {}
    /// A storey Build mode wants in view (stairs picked on another storey), asked once.
    fn take_storey(&mut self) -> Option<f64> {
        None
    }
    /// What Build mode shows (`crate::build::BuildPreview`), for the renderer.
    fn preview(&mut self) -> Option<&mut crate::build::BuildPreview> {
        None
    }
}

/// The camera watching on its own (`Director`).
pub trait Director {
    /// A shot of the director's is up (also one shown on request, `show`).
    fn active(&self) -> bool {
        false
    }
    fn set_world(&mut self, _world: &World, _home: Option<f64>) {}
    fn start(&mut self, _now: f64) {}
    fn stop(&mut self) {}
    /// A frame while watching: the shot to take and the walls it wants, if it changes them.
    fn update(&mut self, _now: f64, _seen: &dyn Seen, _out: &mut Vec<Effect>) -> Option<WallMode> {
        None
    }
    /// Shows the people of a story event; false when they aren't at home.
    fn show(&mut self, _event: &SocialEvent, _now: f64, _out: &mut Vec<Effect>) -> bool {
        false
    }
    fn note_built(&mut self, _objects: &[f64], _now: f64) {}
    fn note_events(&mut self, _events: &[SocialEvent], _now: f64) {}
    /// The settings changed (its pace, reduced motion).
    fn settings(&mut self, _settings: &client_base::settings::Settings) {}
}

/// Walk mode (`WalkMode`).
pub trait Walk {
    /// Walks as resident `id`; false when they aren't here to walk.
    fn enter(&mut self, _id: f64, _out: &mut Vec<Effect>) -> bool {
        false
    }
    /// The camera went into the walker's head (`Effect::WalkView`) looking this way.
    fn looked_from(&mut self, _heading: f64) {}
    fn exit(&mut self, _out: &mut Vec<Effect>) {}
    /// Whoever stands in front of the walker within `reach` tiles.
    fn facing(&self, _reach: f64) -> Option<f64> {
        None
    }
    /// A key down or up (`blocked`: a menu or the chat has the keys; `shift`: Shift is down, running). True: F
    /// went down (use what's in front).
    fn key(&mut self, _key: &str, _down: bool, _blocked: bool, _shift: bool) -> bool {
        false
    }
    /// The simulation refused the last steer (sheltering, in a car): no more of it until the keys or the way change.
    fn refused(&mut self) {}
    /// Every key let go (the window lost the focus).
    fn blur(&mut self) {}
    /// A press (`Some(true)`), a release (`Some(false)`) or a move of the pointer: a drag looks round.
    fn pointer(&mut self, _down: Option<bool>, _x: f64, _y: f64, _out: &mut Vec<Effect>) {}
    /// A frame: the held keys steer (`fits`: a point a steer may aim at; `gone`: the walker is gone for good, no
    /// longer the player's). What became of the walker.
    fn tick(
        &mut self,
        _now: f64,
        _busy: bool,
        _gone: bool,
        _fits: &dyn Fn(f64, f64) -> bool,
        _out: &mut Vec<Effect>,
    ) -> WalkTick {
        WalkTick::Here
    }
    /// A key is held or a walk is to be stopped: the frames must go on.
    fn walking(&self) -> bool {
        false
    }
}

/// What a walk frame found of the walker.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WalkTick {
    Here,
    /// Gone for good: walk mode ends.
    Lost,
    /// Off the map (in a car, at work): the camera follows them, walk mode waits.
    Away,
    /// Back on the map: in their eyes again.
    Back,
}

/// Build mode's Land tab (`LandMode`).
pub trait LandMode {
    fn put_away(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    /// The tab came up: the land surveyed the first time.
    fn ready(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    /// A stroke under way dropped; whether there was one.
    fn cancel(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) -> bool {
        false
    }
    fn undo(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn redo(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn reset(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn hover(&mut self, _x: f64, _y: f64, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn leave(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
    fn press(&mut self, _x: f64, _y: f64, _game: &mut Game, _out: &mut Vec<Effect>) -> bool {
        false
    }
    fn release(&mut self, _game: &mut Game, _out: &mut Vec<Effect>) {}
}

/// No Build mode, director, walk mode or Land tab yet: nothing happens.
pub struct Absent;
impl BuildMode for Absent {}
impl Director for Absent {}
impl Walk for Absent {}
impl LandMode for Absent {}
