//! The game host (`host.ts`, RUST-PLAN.md 6.2 row "host.ts", G-14): what outlives a single game and how a game is
//! started from the menus. The TS's `GameHost` owns the renderer, prepares a session behind the menus (the latest
//! save), starts it (flying the camera into the lot from the menus' town, or fading through a veil), lets it go, and
//! holds the renderer while a full-screen menu covers the view.
//!
//! In the Rust client the renderer is the page's already (`Client`), a game is its lot view, and the screens (`app`'s
//! `shell_ui.rs`) drive it. What is the host's is here, free of the page: which game is the one prepared or live and
//! whether a request is that game again (`Host`), how a game comes on screen (`Arrival`), when the renderer has
//! anything to draw (`Host::active`), the cover, and a New game's town file (`new_lot`: the town filled and assembled
//! in the town worker, as `session.ts` does for a `new` request) with the request steps 1 to 4 make as they open
//! (`default_world`, `default_request`).

use client_base::content_index::Content;
use client_base::protocol_ui::Lifespan;
use client_base::protocol_world::GameKind;
use client_logic::homes::HomeRef;
use client_logic::new_game::{
    Chosen, MoveIn, NewGameRequest, first_code, move_in_request, offer_page, options_of,
    people_seed_of, town_on_move_in,
};
use client_worldgen::household::Palettes;
use client_worldgen::people::{FillTier, People, people_streams, populate};
use client_worldgen::town::AssembleOptions;
use client_worldgen::town_types::{NeighbourhoodDraft, Templates};
use client_worldgen::world_options::PartialWorldOptions;
use std::sync::Arc;

use crate::jobs::{TownJob, TownJobs, TownResult};

/// Seconds the camera takes to fly from the menus' view of a lot into the game.
pub const FLY_IN: f64 = 1.3;
/// The veil's fade (ms) when the menus' town gives way to another game.
pub const VEIL_MS: f64 = 260.0;
/// The latest save is prepared this long after the main menu shows (`App.svelte`: the menu's entrance settles first).
pub const PREPARE_AFTER_MS: f64 = 500.0;

/// What a game is started from (`session.ts` `StartRequest`).
#[derive(Clone, Debug, PartialEq)]
pub enum StartRequest {
    /// A stored save, as it was when asked for (`saved_at`: a newer write of the same slot is another game).
    Load { save_id: String, saved_at: f64 },
    /// Move in: a new game in a town.
    New(Box<NewGameRequest>),
}

/// What a game's simulation starts from (`protocol.ts` `GameSource`): a save's text, or a New game's town file and
/// its dice's seed.
#[derive(Clone, Debug, PartialEq)]
pub enum Begin {
    Save(String),
    Lot { lot: String, seed: f64 },
}

/// How the game comes on screen once it is ready (`GameHost.start`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Arrival {
    /// Nothing of the menus' is on screen: shown at once.
    Reveal,
    /// The menus showed this very town: the camera flies into the lot over this many seconds.
    FlyIn(f64),
    /// Another town was on screen: fade out (`VEIL_MS`), take it away, show the game, fade back in.
    Veil,
}

/// The town the menus show (`GameHost.town`): its seed and width, which tell whether a new game is in it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShownTown {
    pub seed: Option<f64>,
    pub width: f64,
}

/// The game prepared or started (`host.ts` `Entry`).
#[derive(Clone, Debug)]
struct Entry {
    request: StartRequest,
    /// Started (Continue, Load game, Move in): its loading shows. Prepared behind the menus, it loads unseen.
    live: bool,
    /// Its scene is built and drawn.
    ready: bool,
}

/// The host's state: the one game prepared or live, the menus' town, the cover.
#[derive(Debug, Default)]
pub struct Host {
    entry: Option<Entry>,
    town: Option<ShownTown>,
    covered: bool,
}

impl Host {
    /// A game prepared in the background (paused, no input). Whether a new one must be started: false when `request`
    /// is the game already prepared or live and it still runs (`alive`); another request replaces it.
    pub fn prepare(&mut self, request: &StartRequest, alive: bool) -> bool {
        if alive && self.entry.as_ref().is_some_and(|e| e.request == *request) {
            return false;
        }
        self.entry = Some(Entry {
            request: request.clone(),
            live: false,
            ready: false,
        });
        true
    }

    /// `request` made the game on screen (prepared or not). Whether a new one must be started (as `prepare`).
    pub fn start(&mut self, request: &StartRequest, alive: bool) -> bool {
        let fresh = self.prepare(request, alive);
        if let Some(e) = &mut self.entry {
            e.live = true;
        }
        fresh
    }

    /// The game's scene is built and drawn.
    pub fn ready(&mut self) {
        if let Some(e) = &mut self.entry {
            e.ready = true;
        }
    }

    /// The game prepared behind the menus, not started.
    pub fn prepared(&self) -> Option<&StartRequest> {
        self.entry.as_ref().filter(|e| !e.live).map(|e| &e.request)
    }

    /// The game started (live).
    pub fn live(&self) -> Option<&StartRequest> {
        self.entry.as_ref().filter(|e| e.live).map(|e| &e.request)
    }

    /// The game let go (quit, replaced, failed). Whether there was one.
    pub fn release(&mut self) -> bool {
        self.entry.take().is_some()
    }

    /// The menus show `town` (None: their picture, no town).
    pub fn show_town(&mut self, town: Option<ShownTown>) {
        self.town = town;
    }

    /// How the started game comes on screen: into the menus' own town by the camera's flight (unless the player wants
    /// less motion), through the veil from another one, else at once. The menus' town is gone after this.
    pub fn arrive(&mut self, reduced_motion: bool) -> Arrival {
        let Some(town) = self.town.take() else {
            return Arrival::Reveal;
        };
        let same = match self.live() {
            Some(StartRequest::New(r)) => r.town.seed == town.seed && r.town.width == town.width,
            _ => false,
        };
        if same && !reduced_motion {
            Arrival::FlyIn(FLY_IN)
        } else {
            Arrival::Veil
        }
    }

    /// The renderer has something to draw (`syncActive`): the game started, the menus' town, or a game being prepared
    /// (its builds wait on frames).
    pub fn active(&self) -> bool {
        self.town.is_some() || self.entry.as_ref().is_some_and(|e| e.live || !e.ready)
    }

    /// A full-screen menu covers the view, or no longer does: nothing is drawn behind it. Whether that changed.
    pub fn cover(&mut self, on: bool) -> bool {
        std::mem::replace(&mut self.covered, on) != on
    }

    pub fn covered(&self) -> bool {
        self.covered
    }
}

/// What the page makes a New game's town file with (`loadGameData`, `loadTemplates`).
pub struct GameData {
    pub content: Content,
    pub palettes: Palettes,
    pub templates: Templates,
}

/// The residents' palettes of a manifest (`AssetRegistry.load(manifest, [])`'s `palette.*` colours; a grey where one
/// has none).
pub fn palettes_of(manifest: &serde_json::Value) -> Palettes {
    let one = |k: &str| -> Vec<String> {
        manifest["entries"][k]["colors"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|c| c.as_str().map(String::from))
                    .collect::<Vec<_>>()
            })
            .filter(|a| !a.is_empty())
            .unwrap_or_else(|| vec!["#CCCCCC".into()])
    };
    Palettes {
        skin: one("palette.skin"),
        hair: one("palette.hair"),
        eyes: one("palette.eyes"),
        outfit: one("palette.outfit"),
    }
}

/// A New game's start: the town file the simulation starts from, its dice's seed, the household's name.
#[derive(Clone, Debug)]
pub struct NewLot {
    pub lot: String,
    pub seed: f64,
    pub household: String,
}

/// A value's name as the TS writes it (`living`, `normal`).
fn word<T: serde::Serialize>(v: T) -> String {
    serde_json::to_value(v)
        .ok()
        .and_then(|v| v.as_str().map(String::from))
        .unwrap_or_default()
}

/// The assemble job for `request` in `town` (its homes for sale filled, or as it is). `bonds`: the seed of the
/// neighbours' bonds (the people's own, else one drawn).
pub fn assemble_job(request: &NewGameRequest, town: NeighbourhoodDraft, bonds: f64) -> TownJob {
    TownJob::Assemble {
        town,
        player: request.household.clone(),
        slot: request.home.slot,
        options: AssembleOptions {
            existing: request.existing,
            flat: request.home.flat.map(|f| f as f64),
            mode: word(request.mode),
            lifespan: word(request.lifespan),
        },
        random: bonds,
    }
}

/// A New game's town file (`openSession`'s `new` branch): the homes still for sale filled at `tier` (`fill`), then the
/// town assembled in the town worker. The simulation's seed: `seed` (`?seed=`), else the people's, else drawn.
/// `progress`: the loading screen's steps.
pub async fn new_lot(
    jobs: &TownJobs,
    data: &GameData,
    request: &NewGameRequest,
    tier: FillTier,
    seed: Option<f64>,
    random: &mut dyn FnMut() -> f64,
    progress: &mut dyn FnMut(&'static str, f64),
) -> Result<NewLot, String> {
    let people = request.people_seed.map(|s| people_streams(f64::from(s)));
    let bonds = people.map_or_else(|| (random() * 4294967296.0).floor(), |p| f64::from(p.bonds));
    let town = if request.fill {
        progress("Moving the neighbours in", 0.06);
        let filled = town_on_move_in(
            &data.content,
            &data.palettes,
            &data.templates,
            request,
            random,
            tier,
        );
        progress("Laying out the neighbourhood", 0.09);
        filled
    } else {
        request.town.clone()
    };
    let job = assemble_job(request, (*town).clone(), bonds);
    let lot = match jobs.ask(&job, None).await.map_err(|e| e.to_string())? {
        TownResult::Assemble { lot } => lot,
        _ => return Err("the town worker made something else".into()),
    };
    let seed = seed
        .filter(|s| *s != 0.0)
        .or(people.map(|p| f64::from(p.sim)))
        .unwrap_or_else(|| (random() * 2147483648.0).floor());
    Ok(NewLot {
        lot,
        seed,
        household: request.household.name.trim().to_string(),
    })
}

/// The world step 1 opens with for `seed` (the countryside's own), and the world job that makes it whole (land,
/// streets, homes: steps 1 to 3 as they open).
pub fn default_world(seed: f64) -> (Chosen, TownJob) {
    let code = first_code(None, None, seed);
    let job = TownJob::World {
        world: word(code.kind),
        seed: code.seed,
        name: None,
        options: PartialWorldOptions::from(&options_of(&code)),
        land: None,
    };
    (code, job)
}

/// Steps 3 and 4 as they open on `town` (the world `code` made): its first wave of neighbours, the first household
/// offered staying in its home, a living game at the normal lifespan: Move in's request.
pub fn default_request(
    data: &GameData,
    code: &Chosen,
    town: &NeighbourhoodDraft,
) -> Option<NewGameRequest> {
    let seed = people_seed_of(&code.code());
    let streams = people_streams(f64::from(seed));
    let lived = Arc::new(populate(
        &data.content,
        &data.palettes,
        &data.templates,
        town,
        None,
        People::Streams(&streams),
    ));
    let home: HomeRef = *offer_page(&lived, &streams, 0).first()?;
    let household = lived
        .households
        .iter()
        .find(|h| h.slot as usize == home.slot && h.flat.map(|f| f as usize) == home.flat)?
        .household
        .clone();
    Some(move_in_request(&MoveIn {
        town: lived,
        home,
        household,
        from: Some(home),
        empty_lot: false,
        mode: GameKind::Living,
        lifespan: Lifespan::Normal,
        people_seed: Some(seed),
    }))
}

#[cfg(test)]
mod tests;
