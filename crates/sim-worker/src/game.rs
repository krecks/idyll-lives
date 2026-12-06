//! The game the worker runs: sim-core's `World` with what the worker keeps beside it (the snapshot buffer, what the
//! UI and the renderer were last sent). A port of crates/sim-wasm's `Game` without its bindings (sim-wasm goes at
//! the switch); the worker calls it in Rust, so its answers stay Rust values and JSON texts.

use sim_core::save::{OLDEST_SAVE_VERSION, SAVE_VERSION};
use sim_core::{Command, Content, Error, World, mesh, snapshot, view};

/// Why a save can't be opened (protocol.ts `SaveProblem`). The menu keeps one from a newer version, and one this
/// version failed to load (a later version may open it); it removes one that is too old or damaged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveProblem {
    TooNew,
    TooOld,
    Corrupt,
    Failed,
}

impl SaveProblem {
    /// As the wire says it.
    pub fn name(self) -> &'static str {
        match self {
            SaveProblem::TooNew => "tooNew",
            SaveProblem::TooOld => "tooOld",
            SaveProblem::Corrupt => "corrupt",
            SaveProblem::Failed => "failed",
        }
    }
}

/// A save that did not open: what is wrong with it (none: the save is not to blame), and the simulation's words.
#[derive(Debug)]
pub struct LoadError {
    pub problem: Option<SaveProblem>,
    pub message: String,
}

/// Loads a save; when that fails, works out whether (and how) the save is to blame.
pub fn load_save(content_json: &str, save_json: &str) -> Result<World, LoadError> {
    World::from_save_json(content_json, save_json).map_err(|e| LoadError {
        problem: save_problem(content_json, save_json, &e),
        message: e.message,
    })
}

/// What's wrong with a save the simulation refused: its version (newer than this game, or older than it reads);
/// damaged (not JSON at all, or the loader's own checks found it so: `Error::is_damaged`); else this version failed
/// to load something in it, which is no reason to remove it. `None` when the game's own data is what failed.
fn save_problem(content_json: &str, save_json: &str, error: &Error) -> Option<SaveProblem> {
    if Content::from_json(content_json).is_err() {
        return None;
    }
    let json = serde_json::from_str::<serde_json::Value>(save_json).ok();
    let version = json
        .as_ref()
        .and_then(|v| v.get("version").and_then(serde_json::Value::as_u64));
    Some(match version {
        Some(v) if v > u64::from(SAVE_VERSION) => SaveProblem::TooNew,
        Some(v) if v < u64::from(OLDEST_SAVE_VERSION) => SaveProblem::TooOld,
        _ if json.is_none() || error.is_damaged() => SaveProblem::Corrupt,
        _ => SaveProblem::Failed,
    })
}

/// One of the lot's meshes, its arrays taken out to be transferred.
#[derive(Debug, Default)]
pub struct Mesh {
    pub positions: Vec<f32>,
    pub normals: Vec<f32>,
    pub uvs: Vec<f32>,
    pub indices: Vec<u32>,
}

pub struct Game {
    pub world: World,
    snapshot: Box<[f32]>,
    /// Which cars aren't drawn, as of the last `snapshot::write_with`: kept so a step's writes allocate nothing.
    hidden: Vec<bool>,
    /// What the UI was last sent (it gets changes only).
    ui: view::UiSync,
    /// What the renderer was last sent of the structure (changes only).
    structure: view::StructureSync,
    /// The focus lot (`set_view`), and the area simulated in full detail if the view sent one (`set_watch`).
    view: Option<[i32; 4]>,
    watch: Option<[i32; 4]>,
    /// A fingerprint of the rooms as `rooms_changed` last gave them (None: not yet).
    rooms_sent: Option<u64>,
}

impl Game {
    pub fn new(content_json: &str, lot_json: &str, seed: u32) -> Result<Game, String> {
        World::from_json(content_json, lot_json, seed)
            .map(Game::with_world)
            .map_err(|e| e.message)
    }

    pub fn from_save(content_json: &str, save_json: &str) -> Result<Game, LoadError> {
        load_save(content_json, save_json).map(Game::with_world)
    }

    pub fn with_world(world: World) -> Game {
        let mut game = Game {
            world,
            snapshot: vec![0.0; snapshot::CAPACITY].into_boxed_slice(),
            hidden: Vec::new(),
            ui: view::UiSync::new(),
            structure: view::StructureSync::default(),
            view: None,
            watch: None,
            rooms_sent: None,
        };
        game.write_snapshot();
        game
    }

    fn write_snapshot(&mut self) {
        snapshot::write_with(&self.world, &mut self.snapshot, &mut self.hidden);
    }

    /// The whole game state (sim-core `save`).
    pub fn save(&self) -> String {
        self.world.save_json()
    }

    /// Starts a real-time step: the speed's ticks, or at super speed none yet (`advance_more`). The ticks it ran.
    pub fn start_step(&mut self) -> u32 {
        self.world.start_step()
    }

    /// One more tick of a super-speed step, while the worker has time for it: whether it ran.
    pub fn advance_more(&mut self) -> bool {
        self.world.advance_more()
    }

    /// Ends a step begun with `start_step`: refreshes the snapshot.
    pub fn end_step(&mut self) {
        self.write_snapshot();
    }

    pub fn snapshot(&self) -> &[f32] {
        &self.snapshot
    }

    /// Applies a JSON-encoded `Command`.
    pub fn command(&mut self, json: &str) -> Result<(), String> {
        let cmd = Command::from_json(json).map_err(|e| e.message)?;
        self.world.apply(cmd).map_err(|e| e.message)?;
        self.write_snapshot();
        Ok(())
    }

    /// The next UI update (JSON): what changed since the last one, or everything after `resync_ui`.
    pub fn ui_update(&mut self) -> String {
        self.ui.update_json(&self.world)
    }

    pub fn resync_ui(&mut self) {
        self.ui.resync();
    }

    pub fn inspect(&mut self, sim: Option<u32>) {
        self.ui.inspect(sim);
    }

    pub fn social_options(&self, actor: u32, target: u32) -> String {
        view::social_options_json(&self.world, actor as usize, target as usize)
    }

    /// `{"water": rle, "width", "depth"}`.
    pub fn water_mask(&self) -> String {
        self.world.water_mask_json()
    }

    pub fn blueprint(&self, household: u32) -> Result<String, String> {
        self.world
            .blueprint_json(household)
            .map_err(|e| e.to_string())
    }

    pub fn events(&self) -> String {
        view::events_json(&self.world)
    }

    pub fn catalog(&self) -> String {
        view::catalog_json(&self.world.content)
    }

    /// The next structure update (JSON); with `lot`, the lot's walls, openings, diagonals, fences and floors too.
    pub fn structure_update(&mut self, lot: bool) -> String {
        // (The taxi bays found here once an edit's made, not on every update while paused.)
        sim_core::taxi::warm_kerbs(&mut self.world);
        self.structure.update_json(&self.world, lot)
    }

    pub fn set_view(&mut self, region: Option<[i32; 4]>) {
        match region {
            Some(r) => {
                self.view = Some(r);
                self.world.set_view(self.watch.or(self.view));
            }
            None => {
                // (The whole town is looked at: everything in full detail.)
                self.view = None;
                self.watch = None;
                self.world.set_view(None);
                self.world.set_watch(None);
            }
        }
    }

    pub fn set_watch(&mut self, region: Option<[i32; 4]>) {
        self.watch = region;
        self.world.set_view(self.watch.or(self.view));
        self.world.set_watch(self.watch);
    }

    /// The room id of every tile, row by row, if they changed since this last gave them (or never did).
    pub fn rooms_changed(&mut self) -> Option<Vec<u16>> {
        let print = self.world.lot.rooms_print();
        if self.rooms_sent == Some(print) {
            return None;
        }
        self.rooms_sent = Some(print);
        Some(self.world.lot.rooms_row_major())
    }

    pub fn items(&self) -> String {
        view::items_json(&self.world)
    }

    pub fn items_version(&self) -> u32 {
        self.world.items.version
    }

    pub fn lamps_off(&self) -> String {
        serde_json::to_string(&sim_core::lights::lamps_off(&self.world))
            .unwrap_or_else(|_| "[]".into())
    }

    pub fn lights_version(&self) -> u32 {
        self.world.lights_version()
    }

    pub fn curtains_shut(&self) -> String {
        serde_json::to_string(&sim_core::curtains::shut(&self.world))
            .unwrap_or_else(|_| "[]".into())
    }

    pub fn curtains_version(&self) -> u32 {
        self.world.curtains_version()
    }

    pub fn lot_version(&self) -> u32 {
        self.world.lot_version()
    }

    pub fn structure_version(&self) -> u32 {
        self.world.structure_version()
    }

    pub fn snapshot_layout(&self) -> String {
        snapshot::layout_json(&self.world.content)
    }

    /// Lot geometry inside `region`: 0 full walls, 1 low walls, 2 floors.
    pub fn build_mesh(&self, kind: u8, region: [i32; 4]) -> Mesh {
        let lot = &self.world.lot;
        let m = match kind {
            0 => mesh::build_walls_in(lot, mesh::WALL_HEIGHT, region),
            1 => mesh::build_walls_in(lot, mesh::WALL_HEIGHT_LOW, region),
            2 => mesh::build_floors_in(lot, region),
            _ => mesh::MeshData::default(),
        };
        Mesh {
            positions: m.positions,
            normals: m.normals,
            uvs: m.uvs,
            indices: m.indices,
        }
    }
}
