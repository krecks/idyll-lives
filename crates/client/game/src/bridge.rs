//! The client's side of the simulation (RUST-PLAN.md 1.1, 5): a port of web/src/core/bridge.ts (A-03). It runs in
//! the client worker, where frames are drawn: it talks to the sim worker over the port the shell gave the client,
//! turns the shared snapshot into frames to interpolate, builds the world up from its updates (`merge_world`), and
//! answers requests by id. Allocation-free per frame.
//!
//! Different from the TS in form, not in rules: what the TS handed to listeners as it arrived, `sync` hands out once
//! a frame as a `Delivery` (the world, food, lamps and curtains in the TS's order, the UI updates, errors); the
//! answers to requests are futures (`Answer`). Consumers keep the parts of the world by `Rc` and tell what changed
//! with `Rc::ptr_eq`, as the TS's did by reference.

use client_base::protocol_build::{
    DiagonalWall, FenceEdge, FormerResident, ItemPlacement, MeshArrays, ObjectPlacement, Opening,
    SimInfo, WallEdge,
};
use client_base::protocol_command::{Command, ShapeLandCommand, ShapeLandMeta, merge_shape_land};
use client_base::protocol_town::{
    CarPark, FlatInfo, HouseholdInfo, ParkingBay, PlotInfo, Rle, WorldMeta,
};
use client_base::protocol_ui::{Catalog, SaveProblem, SocialEvent, SocialOption, UiUpdate};
use client_base::protocol_worker::{Crash, FromWorker, Region, SimThreadStats, ToWorker};
use client_base::protocol_world::{
    CarInfo, GameKind, GarageInfo, JunctionInfo, PorchInfo, PorchPieceInfo, PullOverStreetInfo,
    StaffInfo, WorldMeshes, WorldUpdate,
};
use client_base::snapshot_layout::{SnapshotLayout, TickRates, read_layout};
use client_web::sab::{self, Reader, Rows, Shared};
use client_web::worker;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeSet, HashMap};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use wasm_bindgen::prelude::*;
use web_sys::MessagePort;

/// How quickly the frame clock follows snapshot arrivals: this share of an arrival's lateness per `CLOCK_GAIN_MS` of
/// steps (`clock_gain` for another rate, the same pace in real time); small = smooth over jitter.
const CLOCK_GAIN: f64 = 0.05;
const CLOCK_GAIN_MS: f64 = 50.0;
/// Arrivals further off than this (ms: hitch, hidden tab, backlog) restart the clock.
const CLOCK_RESET_MS: f64 = 100.0;
/// How far past the newest snapshot motion may continue while waiting for a late one (ms per step between them).
pub const MAX_EXTRAPOLATION_MS: f64 = 15.0;
/// Longest wait for the worker's answer to a request (a save, the journal...).
const REQUEST_LIMIT_MS: f64 = 15_000.0;
/// Longest a start may go without progress before it gives up: the worker reports each phase, so only a stuck one
/// runs out.
const START_STALL_MS: f64 = 30_000.0;
/// The worker sends something every 100 ms (UI updates); this long without a word, it has hung.
const SILENCE_LIMIT_MS: f64 = 8000.0;
const WATCHDOG_MS: f64 = 1000.0;
/// UI updates are changes only: more than this many waiting (no frames for seconds: a hidden tab) and they are
/// dropped for a whole one (`resync`), rather than kept without end.
const UI_BACKLOG: usize = 50;
const STOPPED: &str = "The game stopped because of an error.";

/// The share of an arrival's lateness the frame clock takes up for steps `step_ms` long (`CLOCK_GAIN` at 50 ms).
pub fn clock_gain(step_ms: f64) -> f64 {
    // (1 - (1 - CLOCK_GAIN) ^ (step_ms / CLOCK_GAIN_MS), exactly CLOCK_GAIN at CLOCK_GAIN_MS.)
    -((-CLOCK_GAIN).ln_1p() * (step_ms / CLOCK_GAIN_MS)).exp_m1()
}

/// The furthest `FrameState::alpha` goes past 1 while a snapshot is late, for steps `step_ms` long (1.3 at 50 ms).
pub fn max_alpha(step_ms: f64) -> f64 {
    1.0 + MAX_EXTRAPOLATION_MS / step_ms
}

/// The world structure as the worker's messages built it up (protocol.ts `WorldStructure`). Every part is shared:
/// a part an update leaves out is the same `Rc` as before, the things that didn't change the same `Rc`s in the list.
/// A world handed out is never changed: the next update copies a part it changes (`Rc::make_mut`), and only that.
#[derive(Clone, Debug, Default)]
pub struct World {
    pub version: f64,
    pub lot_version: f64,
    pub mode: Option<GameKind>,
    pub width: f64,
    pub depth: f64,
    pub storeys: Option<f64>,
    pub storey_depth: Option<f64>,
    pub basement: Option<f64>,
    pub objects: Rc<Vec<Rc<ObjectPlacement>>>,
    pub sims: Rc<Vec<SimInfo>>,
    pub former: Option<Rc<Vec<FormerResident>>>,
    pub households: Rc<Vec<HouseholdInfo>>,
    pub plots: Rc<Vec<PlotInfo>>,
    pub exits: Rc<Vec<[f64; 2]>>,
    /// The room of each tile, row by row (`width x depth`; 0 outdoors).
    pub rooms: Rc<Vec<u16>>,
    pub walls: Rc<Vec<WallEdge>>,
    pub openings: Rc<Vec<Opening>>,
    pub diagonals: Option<Rc<Vec<DiagonalWall>>>,
    pub fences: Option<Rc<Vec<FenceEdge>>>,
    pub floors: Option<Rc<Vec<[f64; 3]>>>,
    pub meta: Option<Rc<WorldMeta>>,
    /// The lot's meshes, once the client has said which region it views.
    pub meshes: Option<Rc<WorldMeshes>>,
    pub staff: Option<Rc<Vec<StaffInfo>>>,
    pub cars: Option<Rc<Vec<CarInfo>>>,
    pub garages: Option<Rc<Vec<GarageInfo>>>,
    pub porches: Option<Rc<Vec<PorchInfo>>>,
    pub porch_pieces: Option<Rc<Vec<PorchPieceInfo>>>,
    pub pull_over_streets: Option<Rc<Vec<PullOverStreetInfo>>>,
    pub light_poles: Option<Rc<Vec<[f64; 3]>>>,
    pub taxi_bays: Option<Rc<Vec<[f64; 3]>>>,
    pub junctions: Option<Rc<Vec<JunctionInfo>>>,
    pub parking: Option<Rc<Vec<ParkingBay>>>,
    pub car_parks: Option<Rc<Vec<CarPark>>>,
    pub flats: Option<Rc<Vec<FlatInfo>>>,
}

/// `world` with an update merged in (bridge.ts `mergeWorld`): the parts it has replace the last ones, those
/// `unset` names are gone; the things spliced (`[start, deleted, things]`), then changed by index; the rooms and
/// meshes that came beside it. Only what changed is new.
pub fn merge_world(
    world: &mut World,
    update: WorldUpdate,
    rooms: Option<Vec<u16>>,
    meshes: Option<WorldMeshes>,
) {
    let WorldUpdate {
        version,
        lot_version,
        mode,
        width,
        depth,
        storeys,
        storey_depth,
        basement,
        objects,
        sims,
        former,
        households,
        plots,
        exits,
        walls,
        openings,
        diagonals,
        fences,
        floors,
        meta,
        staff,
        cars,
        garages,
        porches,
        porch_pieces,
        pull_over_streets,
        light_poles,
        taxi_bays,
        junctions,
        parking,
        car_parks,
        flats,
        object_splice,
        object_changes,
        unset,
    } = update;
    world.version = version;
    world.lot_version = lot_version;
    macro_rules! value {
        ($($f:ident),*) => { $(if let Some(v) = $f { world.$f = v; })* };
    }
    macro_rules! part {
        ($($f:ident),*) => { $(if let Some(v) = $f { world.$f = Rc::new(v); })* };
    }
    macro_rules! some {
        ($($f:ident),*) => { $(if $f.is_some() { world.$f = $f; })* };
    }
    macro_rules! maybe {
        ($($f:ident),*) => { $(if let Some(v) = $f { world.$f = Some(Rc::new(v)); })* };
    }
    value!(width, depth);
    some!(mode, storeys, storey_depth, basement);
    part!(sims, households, plots, exits, walls, openings);
    maybe!(
        former,
        diagonals,
        fences,
        floors,
        staff,
        cars,
        garages,
        porches,
        porch_pieces,
        pull_over_streets,
        light_poles,
        taxi_bays,
        junctions,
        parking,
        car_parks,
        flats
    );
    if let Some(meta) = meta {
        world.meta = meta.map(Rc::new);
    }
    if let Some(objects) = objects {
        world.objects = Rc::new(objects.into_iter().map(Rc::new).collect());
    }
    if let Some((start, deleted, added)) = object_splice {
        // (The things around the splice stay the same `Rc`s; a list someone holds is copied first.)
        let list = Rc::make_mut(&mut world.objects);
        let start = (start as usize).min(list.len());
        let end = (start + deleted as usize).min(list.len());
        list.splice(start..end, added.into_iter().map(Rc::new));
    }
    if let Some(changes) = object_changes.filter(|c| !c.is_empty()) {
        let list = Rc::make_mut(&mut world.objects);
        for (i, o) in changes {
            if let Some(slot) = list.get_mut(i as usize) {
                *slot = Rc::new(o);
            }
        }
    }
    for key in unset.unwrap_or_default() {
        match key.as_str() {
            "storeys" => world.storeys = None,
            "storeyDepth" => world.storey_depth = None,
            "basement" => world.basement = None,
            "former" => world.former = None,
            "diagonals" => world.diagonals = None,
            "fences" => world.fences = None,
            "floors" => world.floors = None,
            "meta" => world.meta = None,
            "staff" => world.staff = None,
            "cars" => world.cars = None,
            "garages" => world.garages = None,
            "porches" => world.porches = None,
            "porchPieces" => world.porch_pieces = None,
            "pullOverStreets" => world.pull_over_streets = None,
            "lightPoles" => world.light_poles = None,
            "taxiBays" => world.taxi_bays = None,
            "junctions" => world.junctions = None,
            "parking" => world.parking = None,
            "carParks" => world.car_parks = None,
            "flats" => world.flats = None,
            // (The rest are always there.)
            _ => {}
        }
    }
    if let Some(rooms) = rooms {
        world.rooms = Rc::new(rooms);
    }
    if let Some(meshes) = meshes {
        world.meshes = Some(Rc::new(meshes));
    }
}

/// What the renderer needs each frame. Borrowed: do not keep it across frames.
pub struct FrameState<'a> {
    pub prev: &'a [f32],
    pub curr: &'a [f32],
    /// Progress from `prev` to `curr`: 0..1, slightly above 1 when a snapshot is late (extrapolates).
    pub alpha: f64,
    /// Sim steps from `prev` to `curr`: 1, more when frames missed snapshots.
    pub steps: f64,
    pub now: f64,
}

/// The three newest snapshots and the frame clock (bridge.ts `sync` and `frame`).
pub struct Frames {
    step_ms: f64,
    gain: f64,
    max_alpha: f64,
    /// The three newest snapshots, oldest first, and a buffer for the next one.
    prev2: Vec<f32>,
    prev: Vec<f32>,
    curr: Vec<f32>,
    scratch: Vec<f32>,
    /// The sim steps they show (the worker counts them; snapshots a frame missed are skipped).
    step2: f64,
    step1: f64,
    step0: f64,
    /// Frame clock: the snapshot of sim step `n` is drawn as arriving at `clock_base + n * step_ms`. It follows the
    /// average arrival rhythm, not each arrival, so timer jitter doesn't make motion stall and jump; and it counts
    /// the steps the worker ran, so snapshots a long frame missed don't put it behind.
    clock_base: f64,
    clocked: bool,
    has_data: bool,
    /// Fixed-step playback: frames show the newest snapshot, not one between two by the wall clock.
    paced: bool,
}

impl Frames {
    pub fn new(capacity: usize, step_ms: f64) -> Frames {
        Frames {
            step_ms,
            gain: clock_gain(step_ms),
            max_alpha: max_alpha(step_ms),
            prev2: vec![0.0; capacity],
            prev: vec![0.0; capacity],
            curr: vec![0.0; capacity],
            scratch: vec![0.0; capacity],
            step2: 0.0,
            step1: 0.0,
            step0: 0.0,
            clock_base: 0.0,
            clocked: false,
            has_data: false,
            paced: false,
        }
    }

    /// The buffer the next snapshot is read into (then `arrived`).
    pub fn scratch(&mut self) -> &mut [f32] {
        &mut self.scratch
    }

    /// The snapshot of sim step `step` is in `scratch`, at `now` (the frame's clock).
    pub fn arrived(&mut self, step: f64, now: f64) {
        if self.has_data && step == self.step0 {
            // Published again without a step (a command took effect): the same moment, changed.
            std::mem::swap(&mut self.curr, &mut self.scratch);
            return;
        }
        // (prev2 <- prev <- curr <- scratch, and the old prev2 is the next scratch.)
        std::mem::swap(&mut self.prev2, &mut self.prev);
        std::mem::swap(&mut self.prev, &mut self.curr);
        std::mem::swap(&mut self.curr, &mut self.scratch);
        self.step2 = self.step1;
        self.step1 = self.step0;
        self.step0 = step;
        if !self.has_data {
            self.prev.copy_from_slice(&self.curr);
            self.prev2.copy_from_slice(&self.curr);
            self.step1 = step - 1.0;
            self.step2 = step - 2.0;
            self.has_data = true;
        }
        let late = now - (self.clock_base + step * self.step_ms);
        if !self.clocked || late.abs() > CLOCK_RESET_MS {
            self.clock_base = now - step * self.step_ms;
            self.clocked = true;
        } else {
            self.clock_base += late * self.gain;
        }
    }

    /// Interpolation state for rendering: draws one step behind the sim for smooth motion.
    pub fn frame(&self, now: f64) -> FrameState<'_> {
        if self.paced {
            return FrameState {
                prev: &self.prev,
                curr: &self.curr,
                steps: (self.step0 - self.step1).max(1.0),
                alpha: 1.0,
                now,
            };
        }
        // The (fractional) sim step shown now.
        let at = (now - self.clock_base) / self.step_ms - 1.0;
        if at < self.step1 {
            // The newest snapshot came early: finish the step(s) before it first.
            let steps = (self.step1 - self.step2).max(1.0);
            FrameState {
                prev: &self.prev2,
                curr: &self.prev,
                steps,
                alpha: ((at - self.step2) / steps).max(0.0),
                now,
            }
        } else {
            let steps = (self.step0 - self.step1).max(1.0);
            FrameState {
                prev: &self.prev,
                curr: &self.curr,
                steps,
                alpha: ((at - self.step1) / steps).min(self.max_alpha),
                now,
            }
        }
    }

    /// Most recent snapshot (not interpolated).
    pub fn latest(&self) -> &[f32] {
        &self.curr
    }

    pub fn has_data(&self) -> bool {
        self.has_data
    }
}

/// The answer to a request, as it came.
#[derive(Debug, Clone, PartialEq)]
pub enum Reply {
    Saved(String),
    SocialOptions(Vec<SocialOption>),
    Events(Vec<SocialEvent>),
    Blueprint {
        data: Option<String>,
        error: Option<String>,
    },
    Advanced(f64),
    Shaped,
    WaterMask(WaterMask),
}

/// The water mask the simulation walks (1 m tiles over the ground, `width` x `depth`), as it is now.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterMask {
    pub water: Rle,
    pub width: f64,
    pub depth: f64,
}

#[derive(Default)]
struct Slot {
    value: Option<Result<Reply, String>>,
    waker: Option<Waker>,
}

/// A request's answer, to be awaited: the worker's, or why there is none (it failed, the game stopped, it didn't
/// answer in time).
pub struct Answer<T> {
    slot: Rc<RefCell<Slot>>,
    read: fn(Reply) -> Result<T, String>,
}

impl<T> Future for Answer<T> {
    type Output = Result<T, String>;
    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut slot = self.slot.borrow_mut();
        match slot.value.take() {
            Some(value) => Poll::Ready(value.and_then(self.read)),
            None => {
                slot.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

fn settle(slot: &Rc<RefCell<Slot>>, value: Result<Reply, String>) {
    let mut s = slot.borrow_mut();
    s.value = Some(value);
    if let Some(waker) = s.waker.take() {
        waker.wake();
    }
}

struct Pending {
    slot: Rc<RefCell<Slot>>,
    deadline: f64,
    /// A land stroke's meta, merged into the world once the simulation took it.
    shaped: Option<ShapeLandMeta>,
}

/// The game opened: what it said as it did.
pub struct Ready {
    pub layout: SnapshotLayout,
    /// Careers and build/buy rules, as the simulation expanded them.
    pub catalog: Catalog,
    /// The game's own speed as it opened (a save's: the one it was saved at), before `start`'s held it.
    pub saved_speed: f64,
}

/// Where a game is.
#[derive(Debug, Clone, PartialEq)]
pub enum Status {
    Starting,
    Running,
    /// It didn't start: the save's problem (the simulation refused it), and why.
    Refused {
        problem: Option<SaveProblem>,
        message: String,
    },
    /// It stopped for good (it failed, or the game ended): why.
    Gone(String),
}

/// What changed since the last frame, in the TS's order of delivery (lamps and curtains before the world, which is
/// built with them). Each part comes once; the bridge keeps the latest for whoever asks later.
#[derive(Default)]
pub struct Delivery {
    pub lamps: Option<Rc<BTreeSet<i64>>>,
    pub curtains: Option<Rc<BTreeSet<i64>>>,
    pub items: Option<Rc<Vec<ItemPlacement>>>,
    pub world: Option<Rc<World>>,
    /// UI updates in order (changes only; after a resync, a whole one).
    pub ui: Vec<UiUpdate>,
    /// A command's error, to tell the player.
    pub errors: Vec<String>,
    /// The simulation stopped for good: what went wrong.
    pub fatal: Option<String>,
}

/// The message's binary parts, read into the client's memory.
#[derive(Default)]
pub struct Parts {
    pub rooms: Option<Vec<u16>>,
    pub meshes: Option<WorldMeshes>,
    pub save: Option<String>,
}

/// Everything but the browser: the messages heard, the world, the requests, the watchdog, the frames.
pub struct Core {
    pub status: Status,
    pub ready: Option<Ready>,
    pub frames: Option<Frames>,
    /// Messages for the worker (sent by `SimBridge` after each call).
    pub outbox: Vec<ToWorker>,
    started: f64,
    /// The world as the worker's messages built it up, and as it was last handed out (equal when nothing came since).
    world: Option<World>,
    shown: Option<Rc<World>>,
    world_due: bool,
    /// The view (`set_view`'s `seq`) `world` was built for, and the latest view asked for: a world for an older one
    /// waits for the newer.
    world_view: f64,
    view_seq: f64,
    items: Option<Rc<Vec<ItemPlacement>>>,
    items_due: bool,
    lamps_off: Option<Rc<BTreeSet<i64>>>,
    lamps_due: bool,
    curtains_shut: Option<Rc<BTreeSet<i64>>>,
    curtains_due: bool,
    ui: Vec<UiUpdate>,
    errors: Vec<String>,
    fatal: Option<String>,
    /// The worker's latest report on how it keeps up (None until the first, after a second).
    pub thread_stats: Option<SimThreadStats>,
    next_request: f64,
    requests: HashMap<u64, Pending>,
    /// The watchdog: when the worker last said anything, and when it last looked.
    last_heard: f64,
    last_watch: f64,
}

impl Core {
    pub fn new(now: f64) -> Core {
        Core {
            status: Status::Starting,
            ready: None,
            frames: None,
            outbox: Vec::new(),
            started: now,
            world: None,
            shown: None,
            world_due: false,
            world_view: 0.0,
            view_seq: 0.0,
            items: None,
            items_due: false,
            lamps_off: None,
            lamps_due: false,
            curtains_shut: None,
            curtains_due: false,
            ui: Vec::new(),
            errors: Vec::new(),
            fatal: None,
            thread_stats: None,
            next_request: 1.0,
            requests: HashMap::new(),
            last_heard: now,
            last_watch: now,
        }
    }

    pub fn alive(&self) -> bool {
        matches!(self.status, Status::Starting | Status::Running)
    }

    /// A message from the worker, at `now` (the watchdog's clock).
    pub fn hear(&mut self, message: FromWorker, parts: Parts, now: f64) {
        self.last_heard = now;
        if !self.alive() {
            return;
        }
        if self.status == Status::Starting {
            match message {
                FromWorker::Starting {} => self.started = now,
                FromWorker::Ready {
                    layout,
                    catalog,
                    speed,
                } => match read_layout(&layout.to_string()) {
                    Ok(layout) => {
                        self.frames = Some(Frames::new(
                            layout.capacity as usize,
                            1000.0 / layout.ticks_per_second,
                        ));
                        self.ready = Some(Ready {
                            layout,
                            catalog: *catalog,
                            saved_speed: speed,
                        });
                        self.status = Status::Running;
                    }
                    Err(message) => self.refuse(None, message),
                },
                FromWorker::Error {
                    message, problem, ..
                } => self.refuse(problem, message),
                _ => {}
            }
            return;
        }
        match message {
            FromWorker::World { view, world } => {
                let current = self.world.get_or_insert_with(World::default);
                merge_world(current, *world, parts.rooms, parts.meshes);
                self.world_view = view;
                self.world_due = true;
            }
            FromWorker::Items { items } => {
                self.items = Some(Rc::new(items));
                self.items_due = true;
            }
            FromWorker::Lamps { off } => {
                self.lamps_off = Some(Rc::new(off.into_iter().map(|id| id as i64).collect()));
                self.lamps_due = true;
            }
            FromWorker::Curtains { shut } => {
                self.curtains_shut = Some(Rc::new(shut.into_iter().map(|id| id as i64).collect()));
                self.curtains_due = true;
            }
            FromWorker::Ui { ui } => {
                if self.ui.len() >= UI_BACKLOG {
                    // (Nobody has taken them for seconds: a whole update instead of the changes.)
                    self.ui.clear();
                    self.outbox.push(ToWorker::Resync);
                }
                self.ui.push(*ui);
            }
            FromWorker::Saved { request_id } => {
                let save = parts.save.unwrap_or_default();
                self.resolve(request_id, Reply::Saved(save));
            }
            FromWorker::SocialOptions {
                request_id,
                options,
            } => {
                self.resolve(request_id, Reply::SocialOptions(options));
            }
            FromWorker::Events { request_id, events } => {
                self.resolve(request_id, Reply::Events(events))
            }
            FromWorker::Blueprint {
                request_id,
                data,
                error,
            } => self.resolve(request_id, Reply::Blueprint { data, error }),
            FromWorker::Advanced { request_id, ticks } => {
                self.resolve(request_id, Reply::Advanced(ticks))
            }
            FromWorker::Shaped { request_id } => self.resolve(request_id, Reply::Shaped),
            FromWorker::WaterMask {
                request_id,
                water,
                width,
                depth,
            } => self.resolve(
                request_id,
                Reply::WaterMask(WaterMask {
                    water,
                    width,
                    depth,
                }),
            ),
            FromWorker::Stats { stats } => self.thread_stats = Some(stats),
            FromWorker::Failed {
                request_id,
                message,
            } => self.reject(request_id, message),
            FromWorker::Error { message, fatal, .. } => {
                if fatal {
                    self.fail(message);
                } else {
                    self.errors.push(message);
                }
            }
            FromWorker::Starting {} | FromWorker::Ready { .. } | FromWorker::Checked { .. } => {}
        }
    }

    fn refuse(&mut self, problem: Option<SaveProblem>, message: String) {
        self.status = Status::Refused { problem, message };
        self.reject_all("The game didn't start.");
    }

    /// Asks the worker; the answer comes back by id, and none is waited for forever.
    pub fn request<T>(
        &mut self,
        now: f64,
        message: impl FnOnce(f64) -> ToWorker,
        read: fn(Reply) -> Result<T, String>,
    ) -> Answer<T> {
        let slot = Rc::new(RefCell::new(Slot::default()));
        let answer = Answer {
            slot: slot.clone(),
            read,
        };
        match &self.status {
            Status::Running => {}
            Status::Gone(why) => {
                settle(&slot, Err(why.clone()));
                return answer;
            }
            _ => {
                settle(&slot, Err("The game isn't running.".into()));
                return answer;
            }
        }
        let id = self.next_request;
        self.next_request += 1.0;
        let shaped = match message(id) {
            ToWorker::ShapeLand {
                command: Command::ShapeLand(c),
                request_id,
            } => {
                let meta = c.meta.clone();
                self.outbox.push(ToWorker::ShapeLand {
                    request_id,
                    command: Command::ShapeLand(c),
                });
                Some(meta)
            }
            m => {
                self.outbox.push(m);
                None
            }
        };
        self.requests.insert(
            id as u64,
            Pending {
                slot,
                deadline: now + REQUEST_LIMIT_MS,
                shaped,
            },
        );
        answer
    }

    fn resolve(&mut self, request_id: f64, reply: Reply) {
        let Some(pending) = self.requests.remove(&(request_id as u64)) else {
            return;
        };
        if let Some(meta) = &pending.shaped
            && let Some(world) = &mut self.world
        {
            // Taken: the world's `meta` with the stroke merged in (a new `meta`, the rest the same parts).
            world.meta = merge_shape_land(world.meta.as_deref(), meta).map(Rc::new);
            self.world_due = true;
        }
        settle(&pending.slot, Ok(reply));
    }

    fn reject(&mut self, request_id: f64, message: String) {
        if let Some(pending) = self.requests.remove(&(request_id as u64)) {
            settle(&pending.slot, Err(message));
        }
    }

    fn reject_all(&mut self, message: &str) {
        for (_, pending) in self.requests.drain() {
            settle(&pending.slot, Err(message.to_string()));
        }
    }

    /// The simulation failed for good: every request fails, and the game is told (`Delivery::fatal`).
    pub fn fail(&mut self, message: String) {
        if !self.alive() {
            return;
        }
        #[cfg(target_arch = "wasm32")]
        web_sys::console::error_1(&format!("[sim] the game stopped: {message}").into());
        self.end(STOPPED);
        self.fatal = Some(message);
    }

    pub fn end(&mut self, message: &str) {
        self.status = Status::Gone(message.to_string());
        self.reject_all(message);
    }

    /// Once a second: no word from the worker for too long while the page runs normally, it has hung; a request
    /// past its time is given up; a start that stalled fails. `hidden`: the page is hidden (its timers throttled).
    pub fn watch(&mut self, now: f64, hidden: bool) {
        // A late look (a hidden tab's throttled timers, the thread busy): the worker's messages may still be queued
        // behind it, so start counting again.
        if hidden || now - self.last_watch > 2.0 * WATCHDOG_MS {
            self.last_heard = now;
        }
        self.last_watch = now;
        if self.status == Status::Starting && now - self.started > START_STALL_MS {
            self.refuse(None, "The game took too long to start.".into());
            return;
        }
        if self.alive() && now - self.last_heard > SILENCE_LIMIT_MS {
            self.fail("The game stopped responding.".into());
            return;
        }
        let late: Vec<u64> = self
            .requests
            .iter()
            .filter(|(_, p)| now >= p.deadline)
            .map(|(&id, _)| id)
            .collect();
        for id in late {
            self.reject(id as f64, "The game didn't answer.".into());
        }
    }

    /// Hands out what changed since the last call: the lamps, curtains, food, then the world (a world built for a
    /// view before the latest waits: the latest view's comes next), the UI updates and errors.
    pub fn deliver(&mut self) -> Delivery {
        let mut d = Delivery {
            ui: std::mem::take(&mut self.ui),
            errors: std::mem::take(&mut self.errors),
            fatal: self.fatal.take(),
            ..Delivery::default()
        };
        if !self.alive() {
            return d;
        }
        if std::mem::take(&mut self.lamps_due) {
            d.lamps = self.lamps_off.clone();
        }
        if std::mem::take(&mut self.curtains_due) {
            d.curtains = self.curtains_shut.clone();
        }
        if std::mem::take(&mut self.items_due) {
            d.items = self.items.clone();
        }
        if self.world_due && self.world_view == self.view_seq {
            if let Some(world) = &self.world {
                // (A shallow copy: the parts are shared with the next update, which copies what it changes.)
                let shown = Rc::new(world.clone());
                self.shown = Some(shown.clone());
                d.world = Some(shown);
            }
            self.world_due = false;
        }
        d
    }

    /// A view asked for: a world built for an older one waits for this one's.
    pub fn view(&mut self, region: Option<Region>) {
        self.view_seq += 1.0;
        self.outbox.push(ToWorker::View {
            region,
            seq: self.view_seq,
        });
    }

    /// The world as last handed out.
    pub fn world(&self) -> Option<&Rc<World>> {
        self.shown.as_ref()
    }

    pub fn items(&self) -> Option<&Rc<Vec<ItemPlacement>>> {
        self.items.as_ref()
    }
}

/// The content files merged as the simulation merges them (`base.json` first, then its includes in order, by name):
/// the text `start` takes. (protocol.ts's `mergeContent` mirror is not ported: sim-core's merge is the one.)
pub fn merge_content(files: &[(&str, &str)]) -> Result<String, String> {
    sim_core::pack::merge_named(files).map_err(|e| e.message)
}

/// How a game starts: a fresh lot (with the household placed, and a seed) or a save (protocol.ts `GameSource`).
pub enum Source<'a> {
    Lot { lot: &'a str, seed: f64 },
    Save(&'a str),
}

/// The browser's side of the bridge: the port's handler, the shared snapshot's reader, the watchdog's timer.
struct Inner {
    core: Core,
    reader: Option<Reader<Shared>>,
    hidden: Cell<bool>,
}

/// Main-thread side of the simulation, in the client's thread (bridge.ts `SimBridge`). Wakes the client (`wake`)
/// when a message came: the client then takes its frame and calls `sync`.
pub struct SimBridge {
    inner: Rc<RefCell<Inner>>,
    port: MessagePort,
    watchdog: i32,
}

/// Sends what the core has for the worker.
fn flush(port: &MessagePort, core: &mut Core) {
    for message in core.outbox.drain(..) {
        // (Numbers as JavaScript writes them: sim-core reads a whole number as an integer, and `1.0` is not one.)
        let _ = sab::post(port, client_base::js::stringify(&message).as_bytes(), &[]);
    }
}

/// A message's JSON and parts read: the parts in the client's memory, the shared snapshot's reader made.
fn read_message(data: &JsValue) -> Option<(FromWorker, Parts, Option<js_sys::SharedArrayBuffer>)> {
    let (json, parts) = sab::open(data)?;
    let message: FromWorker = match serde_json::from_slice(&json) {
        Ok(m) => m,
        Err(e) => {
            web_sys::console::error_1(&format!("[sim] a message could not be read: {e}").into());
            return None;
        }
    };
    let mut out = Parts::default();
    let mut shared = None;
    match &message {
        FromWorker::World { .. } => {
            out.rooms = parts
                .first()
                .and_then(|p| p.dyn_ref::<js_sys::Uint16Array>())
                .map(|a| a.to_vec());
            if parts.len() >= 13 {
                let f = |i: usize| parts[i].unchecked_ref::<js_sys::Float32Array>().to_vec();
                let mesh = |k: usize| MeshArrays {
                    positions: f(1 + 4 * k),
                    normals: f(2 + 4 * k),
                    uvs: f(3 + 4 * k),
                    indices: parts[4 + 4 * k]
                        .unchecked_ref::<js_sys::Uint32Array>()
                        .to_vec(),
                };
                out.meshes = Some(WorldMeshes {
                    walls: mesh(0),
                    walls_low: mesh(1),
                    floors: mesh(2),
                });
            }
        }
        FromWorker::Saved { .. } => out.save = parts.first().and_then(sab::text),
        FromWorker::Ready { .. } => shared = parts.first().and_then(|p| p.dyn_ref().cloned()),
        _ => {}
    }
    Some((message, out, shared))
}

impl SimBridge {
    /// Starts a game in the sim worker behind `port`. `speed`: the clock's speed from the first step (0: paused).
    /// `wake`: called when a message came (the client asks for a frame).
    pub fn start(
        port: MessagePort,
        content: &str,
        source: Source,
        speed: Option<f64>,
        wake: Rc<dyn Fn()>,
    ) -> SimBridge {
        Self::start_in_view(port, content, source, speed, None, wake)
    }

    /// `start`, with the lot in view already known (`ToWorker::Init`'s `view`): its first world comes with the lot's
    /// meshes, as if `set_view(view)` had been asked and answered (no other view counted).
    pub fn start_in_view(
        port: MessagePort,
        content: &str,
        source: Source,
        speed: Option<f64>,
        view: Option<Region>,
        wake: Rc<dyn Fn()>,
    ) -> SimBridge {
        let inner = Rc::new(RefCell::new(Inner {
            core: Core::new(worker::now()),
            reader: None,
            hidden: Cell::new(false),
        }));
        let heard = inner.clone();
        let (out, woken) = (port.clone(), wake.clone());
        let on_message =
            Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
                let Some((message, parts, shared)) = read_message(&event.data()) else {
                    return;
                };
                let mut inner = heard.borrow_mut();
                let inner = &mut *inner;
                inner.core.hear(message, parts, worker::now());
                if inner.reader.is_none()
                    && let (Some(buffer), Some(ready)) = (shared, &inner.core.ready)
                {
                    let layout = &ready.layout;
                    inner.reader = Some(Reader::new(
                        Shared::over(&buffer, layout.capacity as usize),
                        Rows::of(layout),
                    ));
                }
                flush(&out, &mut inner.core);
                woken();
            });
        port.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
        // (Unreadable messages: the game can't be trusted to go on.)
        let failed = inner.clone();
        let (out, woken) = (port.clone(), wake.clone());
        let on_error = Closure::<dyn Fn()>::new(move || {
            let mut inner = failed.borrow_mut();
            inner
                .core
                .fail("A message from the game couldn't be read.".into());
            flush(&out, &mut inner.core);
            woken();
        });
        port.set_onmessageerror(Some(on_error.as_ref().unchecked_ref()));
        // (The port's handlers live as long as the port; a new game sets its own.)
        on_message.forget();
        on_error.forget();
        let watched = inner.clone();
        let tick = Closure::<dyn Fn()>::new(move || {
            let mut inner = watched.borrow_mut();
            let hidden = inner.hidden.get();
            let alive = inner.core.alive();
            inner.core.watch(worker::now(), hidden);
            if alive != inner.core.alive() || inner.core.fatal.is_some() {
                wake();
            }
        });
        let watchdog = set_interval(&tick, WATCHDOG_MS);
        tick.forget();
        let (seed, lot_or_save) = match source {
            Source::Lot { lot, seed } => (Some(seed), lot),
            Source::Save(save) => (None, save),
        };
        let init: ToWorker = ToWorker::Init { seed, speed, view };
        let _ = sab::post(
            &port,
            client_base::js::stringify(&init).as_bytes(),
            &[
                sab::bytes(content.as_bytes()).into(),
                sab::bytes(lot_or_save.as_bytes()).into(),
            ],
        );
        SimBridge {
            inner,
            port,
            watchdog,
        }
    }

    fn with<R>(&self, f: impl FnOnce(&mut Core) -> R) -> R {
        let mut inner = self.inner.borrow_mut();
        let out = f(&mut inner.core);
        flush(&self.port, &mut inner.core);
        out
    }

    pub fn status(&self) -> Status {
        self.inner.borrow().core.status.clone()
    }

    /// The simulation runs (it hasn't failed, and the game hasn't ended): it can answer and be saved.
    pub fn alive(&self) -> bool {
        self.inner.borrow().core.alive()
    }

    /// The layout, catalog and saved speed, once the game is running.
    pub fn ready<R>(&self, f: impl FnOnce(&Ready) -> R) -> Option<R> {
        self.inner.borrow().core.ready.as_ref().map(f)
    }

    /// The running sim's rates (the TS set its module-level `tickRates` from them).
    pub fn rates(&self) -> Option<TickRates> {
        self.ready(|r| TickRates {
            ticks_per_second: r.layout.ticks_per_second,
            ticks_per_minute: r.layout.ticks_per_minute,
            drive_scale: r.layout.drive_scale,
        })
    }

    pub fn thread_stats(&self) -> Option<SimThreadStats> {
        self.inner.borrow().core.thread_stats.clone()
    }

    /// The page is hidden (the watchdog doesn't count a throttled tab's silence).
    pub fn set_hidden(&self, hidden: bool) {
        self.inner.borrow().hidden.set(hidden);
    }

    pub fn send(&self, command: Command) {
        self.with(|c| c.outbox.push(ToWorker::Command { command }));
    }

    /// Limits wall/floor geometry to a tile rectangle (the lot being viewed); None = all. (Worlds still on their way,
    /// built for the last view, wait for this one's.)
    pub fn set_view(&self, region: Option<Region>) {
        self.with(|c| c.view(region));
    }

    /// The tile rectangle the camera streams in: the sim's full-detail area (None = the view's again).
    pub fn set_watch(&self, region: Option<Region>) {
        self.with(|c| c.outbox.push(ToWorker::Watch { region }));
    }

    /// Fixed-step playback (benchmarks): the worker's clock stops, ticks run only as `advance` asks, and every frame
    /// shows the newest snapshot as it is; false: back to real time.
    pub fn pace(&self, frames: bool) {
        self.with(|c| {
            if let Some(f) = &mut c.frames {
                f.paced = frames;
            }
            c.outbox.push(ToWorker::Pace { frames });
        });
    }

    /// Fixed-step playback: runs `ticks` ticks; answers with the ticks run once their snapshot and what they changed
    /// have come.
    pub fn advance(&self, ticks: f64) -> Answer<f64> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::Advance { request_id, ticks },
                |r| match r {
                    Reply::Advanced(t) => Ok(t),
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// The game state, taken between two sim steps.
    pub fn request_save(&self) -> Answer<String> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::Save { request_id },
                |r| match r {
                    Reply::Saved(s) => Ok(s),
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// What `actor` can do with `target`, with success chances.
    pub fn request_social_options(&self, actor: f64, target: f64) -> Answer<Vec<SocialOption>> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::SocialOptions {
                    request_id,
                    actor,
                    target,
                },
                |r| match r {
                    Reply::SocialOptions(o) => Ok(o),
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// The whole story log, oldest first.
    pub fn request_events(&self) -> Answer<Vec<SocialEvent>> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::Events { request_id },
                |r| match r {
                    Reply::Events(e) => Ok(e),
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// The household's home as a blueprint (JSON); an error if it has no home.
    pub fn request_blueprint(&self, household: f64) -> Answer<String> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::Blueprint {
                    request_id,
                    household,
                },
                |r| match r {
                    Reply::Blueprint { data: Some(d), .. } => Ok(d),
                    Reply::Blueprint { error, .. } => {
                        Err(error.unwrap_or_else(|| "no blueprint".into()))
                    }
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// Shapes the land: answers once the simulation took the stroke (charged it, changed the water), else with why it
    /// refused (nothing changed). Taken, the world's `meta` has the stroke merged in (`merge_shape_land`), handed
    /// out at the next `sync` as any changed world is; the funds come with the next UI update, and new or dried
    /// water with the next world.
    pub fn shape_land(&self, command: ShapeLandCommand) -> Answer<()> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::ShapeLand {
                    request_id,
                    command: Command::ShapeLand(command),
                },
                |r| match r {
                    Reply::Shaped => Ok(()),
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// The water mask the simulation walks, as it is now: what Build mode's Land tab lays its strokes' water over.
    pub fn water_mask(&self) -> Answer<WaterMask> {
        self.with(|c| {
            c.request(
                worker::now(),
                |request_id| ToWorker::WaterMask { request_id },
                |r| match r {
                    Reply::WaterMask(m) => Ok(m),
                    _ => Err("an answer of another kind".into()),
                },
            )
        })
    }

    /// `?debug`'s `__crash`: the simulation fails on purpose.
    pub fn debug_crash(&self, what: Crash) {
        self.with(|c| c.outbox.push(ToWorker::DebugCrash { what }));
    }

    /// The next UI update carries everything (the client lost track, or starts over).
    pub fn resync_ui(&self) {
        self.with(|c| c.outbox.push(ToWorker::Resync));
    }

    /// The resident whose panel is open: their details and relationships come with UI updates.
    pub fn inspect(&self, sim: Option<f64>) {
        self.with(|c| c.outbox.push(ToWorker::Inspect { sim }));
    }

    /// Pulls the newest snapshot and hands out what changed. Call once per rendered frame, before `frame`.
    pub fn sync(&self, now: f64) -> Delivery {
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        let delivery = inner.core.deliver();
        if let (Some(reader), Some(frames)) = (&mut inner.reader, &mut inner.core.frames)
            && reader.read(frames.scratch())
        {
            frames.arrived(f64::from(reader.step), now);
        }
        flush(&self.port, &mut inner.core);
        delivery
    }

    /// Interpolation state for rendering (`f` gets it, borrowed for the call): one step behind the sim. None before
    /// the game runs.
    pub fn frame<R>(
        &self,
        now: f64,
        f: impl FnOnce(&FrameState, &SnapshotLayout) -> R,
    ) -> Option<R> {
        let inner = self.inner.borrow();
        let (frames, ready) = (inner.core.frames.as_ref()?, inner.core.ready.as_ref()?);
        Some(f(&frames.frame(now), &ready.layout))
    }

    /// The sim step of the newest snapshot read (None before the first).
    pub fn latest_step(&self) -> Option<f64> {
        let inner = self.inner.borrow();
        let frames = inner.core.frames.as_ref().filter(|f| f.has_data())?;
        Some(frames.step0)
    }

    /// Whether a snapshot has arrived (the first one can be later than the start).
    pub fn has_snapshot(&self) -> bool {
        self.inner
            .borrow()
            .core
            .frames
            .as_ref()
            .is_some_and(Frames::has_data)
    }

    /// The world as last handed out.
    pub fn world(&self) -> Option<Rc<World>> {
        self.inner.borrow().core.world().cloned()
    }

    /// The item `id` as last sent.
    pub fn item(&self, id: f64) -> Option<ItemPlacement> {
        let inner = self.inner.borrow();
        inner.core.items()?.iter().find(|it| it.id == id).cloned()
    }

    /// Whether lamp `id` is switched off, as last sent.
    pub fn lamp_off(&self, id: i64) -> bool {
        self.inner
            .borrow()
            .core
            .lamps_off
            .as_ref()
            .is_some_and(|s| s.contains(&id))
    }

    /// Whether curtains `id` are drawn shut, as last sent.
    pub fn curtain_shut(&self, id: i64) -> bool {
        self.inner
            .borrow()
            .core
            .curtains_shut
            .as_ref()
            .is_some_and(|s| s.contains(&id))
    }

    /// Another game took the worker over (New game's stage made again for an edited town, U-07D): this one is let go
    /// here without ending the worker's game, which is the other's now.
    pub fn let_go(&self) {
        self.inner
            .borrow_mut()
            .core
            .end("Another game took the worker.");
    }

    /// The game ended: the worker lets it go (the page keeps the worker for the next game).
    pub fn dispose(&self) {
        let mut inner = self.inner.borrow_mut();
        if inner.core.alive() {
            inner.core.outbox.push(ToWorker::End);
            inner.core.end("The game has ended.");
            flush(&self.port, &mut inner.core);
        }
    }
}

impl Drop for SimBridge {
    fn drop(&mut self) {
        self.dispose();
        clear_interval(self.watchdog);
    }
}

fn set_interval(f: &Closure<dyn Fn()>, ms: f64) -> i32 {
    let global = js_sys::global();
    let set: js_sys::Function = worker::get(&global, "setInterval").unchecked_into();
    set.call2(&global, f.as_ref(), &ms.into())
        .ok()
        .and_then(|v| v.as_f64())
        .map_or(0, |v| v as i32)
}

fn clear_interval(id: i32) {
    let global = js_sys::global();
    let clear: js_sys::Function = worker::get(&global, "clearInterval").unchecked_into();
    let _ = clear.call1(&global, &id.into());
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::protocol_build::ObjectPlacement;

    // tickRates "the frame clock keeps to real time at any step rate, as it was at 20 steps a second".
    #[test]
    fn the_frame_clock_keeps_to_real_time_at_any_step_rate() {
        assert_eq!(clock_gain(50.0), 0.05);
        assert_eq!(max_alpha(50.0), 1.3);
        let g = clock_gain(1000.0 / 60.0);
        assert!((1.0 - (1.0 - g).powi(3) - 0.05).abs() < 0.5e-12);
        assert!(((max_alpha(1000.0 / 60.0) - 1.0) * (1000.0 / 60.0) - 15.0).abs() < 0.5e-9);
    }

    fn thing(id: f64, open: bool) -> ObjectPlacement {
        serde_json::from_value(
            serde_json::json!({ "id": id, "def": "door", "x": id, "z": 0, "rot": 0, "w": 1,
            "d": 1, "quality": 0, "sellValue": null, "open": open }),
        )
        .unwrap()
    }

    fn meshes() -> WorldMeshes {
        let m = || MeshArrays {
            positions: vec![0.0; 3],
            normals: vec![0.0; 3],
            uvs: vec![0.0; 2],
            indices: vec![0; 3],
        };
        WorldMeshes {
            walls: m(),
            walls_low: m(),
            floors: m(),
        }
    }

    fn update(json: serde_json::Value) -> WorldUpdate {
        serde_json::from_value(json).unwrap()
    }

    fn first() -> WorldUpdate {
        let mut u = update(
            serde_json::json!({ "version": 1, "lotVersion": 1, "mode": "living", "width": 4,
            "depth": 4, "sims": [], "households": [], "plots": [], "exits": [], "walls": [], "openings": [],
            "meta": null, "garages": [{ "plot": 0, "x0": 0, "z0": 0, "x1": 1, "z1": 1 }] }),
        );
        u.objects = Some(vec![
            thing(1.0, false),
            thing(2.0, false),
            thing(3.0, false),
        ]);
        u
    }

    fn shown() -> World {
        let mut w = World::default();
        merge_world(&mut w, first(), Some(vec![0; 16]), Some(meshes()));
        w
    }

    fn changes(version: f64, changes: Vec<(f64, ObjectPlacement)>) -> WorldUpdate {
        let mut u = update(serde_json::json!({ "version": version, "lotVersion": 1 }));
        u.object_changes = Some(changes);
        u
    }

    // workerProtocol "mergeWorld": the first update is the whole world, its rooms and meshes beside it.
    #[test]
    fn the_first_update_is_the_whole_world() {
        let w = shown();
        assert_eq!(w.objects.len(), 3);
        assert_eq!(w.rooms.len(), 16);
        assert_eq!(w.meshes.as_ref().unwrap().walls.indices.len(), 3);
    }

    // What an update leaves out stays the same part; changed things by index.
    #[test]
    fn what_an_update_leaves_out_stays_the_same_part() {
        let shown = Rc::new(shown());
        let mut next = (*shown).clone();
        merge_world(
            &mut next,
            changes(2.0, vec![(1.0, thing(2.0, true))]),
            None,
            None,
        );
        assert_eq!(next.version, 2.0);
        assert!(Rc::ptr_eq(&next.walls, &shown.walls));
        assert!(Rc::ptr_eq(&next.rooms, &shown.rooms));
        assert!(Rc::ptr_eq(
            next.meshes.as_ref().unwrap(),
            shown.meshes.as_ref().unwrap()
        ));
        assert_eq!(next.meta.is_none(), shown.meta.is_none());
        assert!(Rc::ptr_eq(&next.sims, &shown.sims));
        // The shown world's list is left as it was; the unchanged things are the same.
        assert!(!Rc::ptr_eq(&next.objects, &shown.objects));
        assert_eq!(shown.objects[1].open, Some(false));
        assert_eq!(next.objects[1].open, Some(true));
        assert!(Rc::ptr_eq(&next.objects[0], &shown.objects[0]));
        assert!(Rc::ptr_eq(&next.objects[2], &shown.objects[2]));
    }

    // Updates nobody has seen yet add up in place.
    #[test]
    fn updates_nobody_has_seen_add_up_in_place() {
        let shown = Rc::new(shown());
        let mut a = (*shown).clone();
        merge_world(
            &mut a,
            changes(2.0, vec![(0.0, thing(1.0, true))]),
            None,
            None,
        );
        let list = Rc::as_ptr(&a.objects);
        merge_world(
            &mut a,
            changes(3.0, vec![(2.0, thing(3.0, true))]),
            None,
            None,
        );
        assert_eq!(
            Rc::as_ptr(&a.objects),
            list,
            "the same list, changed in place"
        );
        assert_eq!(a.version, 3.0);
        let open = |w: &World| {
            w.objects
                .iter()
                .map(|o| o.open == Some(true))
                .collect::<Vec<_>>()
        };
        assert_eq!(open(&a), [true, false, true]);
        assert_eq!(open(&shown), [false, false, false]);
    }

    // A part unset is gone; a new view brings meshes only.
    #[test]
    fn a_part_unset_is_gone_a_new_view_brings_meshes_only() {
        let shown = shown();
        let mut sold = shown.clone();
        let mut u = update(serde_json::json!({ "version": 2, "lotVersion": 1 }));
        u.unset = Some(vec!["garages".into()]);
        merge_world(&mut sold, u, None, None);
        assert!(sold.garages.is_none());
        assert_eq!(shown.garages.as_ref().unwrap().len(), 1);
        let mut viewed = sold.clone();
        merge_world(
            &mut viewed,
            update(serde_json::json!({ "version": 2, "lotVersion": 1 })),
            None,
            Some(meshes()),
        );
        assert!(!Rc::ptr_eq(
            viewed.meshes.as_ref().unwrap(),
            shown.meshes.as_ref().unwrap()
        ));
        assert!(Rc::ptr_eq(&viewed.walls, &shown.walls));
        assert!(Rc::ptr_eq(&viewed.objects, &shown.objects));
    }

    // A new list of things replaces the old.
    #[test]
    fn a_new_list_of_things_replaces_the_old() {
        let shown = shown();
        let mut next = shown.clone();
        let mut u = update(serde_json::json!({ "version": 2, "lotVersion": 1 }));
        u.objects = Some(vec![thing(1.0, false)]);
        merge_world(&mut next, u, None, None);
        assert_eq!(next.objects.len(), 1);
        assert_eq!(shown.objects.len(), 3);
    }

    // A splice adds and takes away things, the others kept as they were.
    #[test]
    fn a_splice_adds_and_takes_away_things() {
        let shown = shown();
        let mut next = shown.clone();
        // Thing 2 sold, things 4 and 5 bought in its place, then thing 5 (now at index 2) opened.
        let mut u = changes(2.0, vec![(2.0, thing(5.0, true))]);
        u.object_splice = Some((1.0, 1.0, vec![thing(4.0, false), thing(5.0, false)]));
        merge_world(&mut next, u, None, None);
        let ids = |w: &World| w.objects.iter().map(|o| o.id).collect::<Vec<_>>();
        assert_eq!(ids(&next), [1.0, 4.0, 5.0, 3.0]);
        assert_eq!(next.objects[2].open, Some(true));
        assert!(Rc::ptr_eq(&next.objects[0], &shown.objects[0]));
        assert!(Rc::ptr_eq(&next.objects[3], &shown.objects[2]));
        assert_eq!(ids(&shown), [1.0, 2.0, 3.0]);
        // Bought at the end, on a world nobody has seen yet: changed in place.
        let list = Rc::as_ptr(&next.objects);
        let mut u = update(serde_json::json!({ "version": 3, "lotVersion": 1 }));
        u.object_splice = Some((4.0, 0.0, vec![thing(6.0, false)]));
        merge_world(&mut next, u, None, None);
        assert_eq!(Rc::as_ptr(&next.objects), list);
        assert_eq!(ids(&next), [1.0, 4.0, 5.0, 3.0, 6.0]);
    }

    /// A core that has started, with a layout of 8 floats at 20 steps a second.
    fn running() -> Core {
        let mut core = Core::new(0.0);
        let ready: FromWorker = serde_json::from_value(serde_json::json!({ "ready": { "speed": 1,
            "layout": { "capacity": 8, "ticksPerSecond": 20 },
            "catalog": { "grades": [], "categories": [], "careers": [], "workweek": [], "probationLevels": 0,
                "maxSkill": 10, "objectRules": { "maxQuality": 3, "qualityBonus": 0, "upgradeCost": 0,
                "upgradeSkillPerLevel": 0, "resale": 0.5 }, "build": { "wall": 1, "door": 1, "window": 1,
                "remove": 0 } } } }))
        .unwrap();
        core.hear(FromWorker::Starting {}, Parts::default(), 0.0);
        core.hear(ready, Parts::default(), 0.0);
        assert_eq!(core.status, Status::Running);
        core
    }

    fn world_message(view: f64, version: f64) -> FromWorker {
        FromWorker::World {
            view,
            world: Box::new(update(
                serde_json::json!({ "version": version, "lotVersion": 1 }),
            )),
        }
    }

    #[test]
    fn a_world_for_an_older_view_waits_for_the_newer() {
        let mut core = running();
        core.hear(world_message(0.0, 1.0), Parts::default(), 1.0);
        let lamps = FromWorker::Lamps { off: vec![3.0] };
        core.hear(lamps, Parts::default(), 1.0);
        let d = core.deliver();
        assert!(d.lamps.unwrap().contains(&3));
        assert_eq!(d.world.unwrap().version, 1.0);
        assert!(core.deliver().world.is_none(), "once");
        core.view(None);
        core.hear(world_message(0.0, 2.0), Parts::default(), 2.0);
        assert!(core.deliver().world.is_none(), "built for the view before");
        core.hear(world_message(1.0, 3.0), Parts::default(), 3.0);
        assert_eq!(core.deliver().world.unwrap().version, 3.0);
        assert_eq!(core.world().unwrap().version, 3.0);
    }

    fn poll<T>(answer: &mut Answer<T>) -> Option<Result<T, String>> {
        let waker = std::task::Waker::noop();
        match Pin::new(answer).poll(&mut Context::from_waker(waker)) {
            Poll::Ready(v) => Some(v),
            Poll::Pending => None,
        }
    }

    fn save(core: &mut Core, now: f64) -> Answer<String> {
        core.request(
            now,
            |request_id| ToWorker::Save { request_id },
            |r| match r {
                Reply::Saved(s) => Ok(s),
                _ => Err("other".into()),
            },
        )
    }

    #[test]
    fn requests_are_answered_by_id_and_none_waits_for_ever() {
        let mut core = running();
        let mut a = save(&mut core, 0.0);
        let mut b = save(&mut core, 0.0);
        assert_eq!(core.outbox.len(), 2);
        assert!(poll(&mut a).is_none());
        let saved = FromWorker::Saved { request_id: 2.0 };
        let parts = Parts {
            save: Some("two".into()),
            ..Parts::default()
        };
        core.hear(saved, parts, 1.0);
        assert_eq!(poll(&mut b), Some(Ok("two".into())));
        assert!(poll(&mut a).is_none());
        let failed = FromWorker::Failed {
            request_id: 1.0,
            message: "no".into(),
        };
        core.hear(failed, Parts::default(), 1.0);
        assert_eq!(poll(&mut a), Some(Err("no".into())));
        // Unanswered: given up after its time; the worker still talking keeps the game alive.
        let mut c = save(&mut core, 1000.0);
        for t in 2..=16 {
            core.hear(
                FromWorker::Starting {},
                Parts::default(),
                f64::from(t) * 1000.0,
            );
            core.watch(f64::from(t) * 1000.0, false);
        }
        assert_eq!(poll(&mut c), Some(Err("The game didn't answer.".into())));
        assert!(core.alive());
    }

    #[test]
    fn a_silent_worker_has_hung_and_every_request_fails() {
        let mut core = running();
        let mut a = save(&mut core, 0.0);
        for t in 1..=9 {
            core.watch(f64::from(t) * 1000.0, false);
        }
        assert_eq!(core.status, Status::Gone(STOPPED.into()));
        assert_eq!(poll(&mut a), Some(Err(STOPPED.into())));
        assert_eq!(
            core.deliver().fatal.as_deref(),
            Some("The game stopped responding.")
        );
        let mut late = save(&mut core, 10_000.0);
        assert_eq!(poll(&mut late), Some(Err(STOPPED.into())));
        // A hidden page's silence is not a hang.
        let mut core = running();
        for t in 1..=20 {
            core.watch(f64::from(t) * 1000.0, true);
        }
        assert!(core.alive());
    }

    #[test]
    fn a_refused_save_says_its_problem() {
        let mut core = Core::new(0.0);
        let refused: FromWorker = serde_json::from_str(
            r#"{"error":{"message":"too new","fatal":true,"problem":"tooNew"}}"#,
        )
        .unwrap();
        core.hear(refused, Parts::default(), 0.0);
        assert_eq!(
            core.status,
            Status::Refused {
                problem: Some(SaveProblem::TooNew),
                message: "too new".into()
            }
        );
        let mut stalled = Core::new(0.0);
        stalled.hear(FromWorker::Starting {}, Parts::default(), 20_000.0);
        stalled.watch(40_000.0, false);
        assert_eq!(
            stalled.status,
            Status::Starting,
            "progress re-arms the stall timer"
        );
        stalled.watch(51_000.0, false);
        assert!(matches!(
            stalled.status,
            Status::Refused { problem: None, .. }
        ));
    }

    #[test]
    fn ui_updates_kept_without_frames_give_way_to_a_whole_one() {
        let mut core = running();
        let ui: UiUpdate = serde_json::from_str(r#"{"full":false,"day":1,"weekday":0,"minute":480,"speed":1,"quiet":false,"autonomy":true,"lifespan":"normal","playerMoves":false}"#).unwrap();
        for _ in 0..UI_BACKLOG + 1 {
            core.hear(
                FromWorker::Ui {
                    ui: Box::new(ui.clone()),
                },
                Parts::default(),
                0.0,
            );
        }
        assert_eq!(core.outbox, [ToWorker::Resync]);
        assert_eq!(core.deliver().ui.len(), 1);
    }

    #[test]
    fn frames_draw_one_step_behind_and_extrapolate_a_little() {
        let mut f = Frames::new(2, 50.0);
        let put = |f: &mut Frames, step: f64, now: f64| {
            f.scratch().fill(step as f32);
            f.arrived(step, now);
        };
        put(&mut f, 10.0, 1000.0);
        // The clock: step 10 arrived at 1000 ms; a frame then shows step 9 (one behind).
        let s = f.frame(1000.0);
        assert_eq!((s.prev[0], s.curr[0], s.alpha), (10.0, 10.0, 0.0));
        put(&mut f, 11.0, 1050.0);
        let s = f.frame(1075.0);
        assert_eq!((s.prev[0], s.curr[0]), (10.0, 11.0));
        assert!((s.alpha - 0.5).abs() < 1e-9, "{}", s.alpha);
        // A late snapshot: on past the newest by at most 15 ms of a step.
        assert!((f.frame(1500.0).alpha - 1.3).abs() < 1e-12);
        // Published again without a step: the same moment, changed.
        f.scratch().fill(99.0);
        f.arrived(11.0, 1080.0);
        assert_eq!(f.latest()[0], 99.0);
    }
}
