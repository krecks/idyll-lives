//! The sim worker: sim-core stepped `TICKS_PER_SECOND` (20) times a second, whatever the frame rate. Publishes:
//! - a render snapshot every step, into the shared triple buffer (`client_web::sab`),
//! - a UI view at ~10 Hz,
//! - world structure (geometry, placements) when it changes: what changed, at most every `WORLD_INTERVAL_MS`
//!   (`view::StructureSync`).
//!
//! It hears the client on the port the shell gave it (`client_base::protocol_worker::ToWorker`) and the shell on its
//! own scope (`{ type: "saveNow", why }`: the page is going, or the client stopped). The page keeps one sim worker:
//! an `init` replaces the game, `end` lets it go.
//!
//! Failures: a panic (the build aborts) ends the game for good: the panic hook tells the client what
//! panicked (a save that panicked as it loaded is `failed`, kept), and nothing calls into the simulation again. Any
//! other error fails just its request, or is told to the player.

pub mod game;

use client_base::protocol_worker::{Crash, SimThreadStats, ToWorker};
use client_base::snapshot_layout::{SnapshotLayout, read_layout};
use client_web::sab::{self, Shared, Writer};
use game::{Game, Mesh};
use js_sys::{Float32Array, Reflect, Uint16Array, Uint32Array};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use web_sys::{DedicatedWorkerGlobalScope, MessagePort};

const UI_INTERVAL_MS: f64 = 100.0;
/// The structure (and the lamps and food that go with it) is sent at most this often as time goes by: a busy town
/// changes it every few steps at speed 3, and the client applies each message. A command's or a new view's is sent
/// at once, and so is one with a thing a resident already uses in the snapshots (`sent_object`).
const WORLD_INTERVAL_MS: f64 = 100.0;
const STATS_INTERVAL_MS: f64 = 1000.0;
/// The most real time (ms) the steps catch up on, run back to back, after one ran late. A longer backlog (a slow
/// step, the debugger, a busy machine) is dropped rather than run as a burst, which the renderer would show as a
/// jump; if steps keep taking longer than their share, the game runs slower than its speed (the stats say so).
const MAX_BACKLOG_MS: f64 = 50.0;
/// At super speed, the share of a step's time its ticks may take: the rest is left for the snapshot, the UI view
/// and the client's messages, so the game answers the player at once however slow the machine.
const SUPER_SHARE: f64 = 0.8;
/// A timer set from a timer's callback waits at least this long (browsers clamp nested timers), so a super-speed
/// step that is due, or nearly, goes at once (`soon`) rather than idling for it.
const TIMER_FLOOR_MS: f64 = 4.0;
/// Fixed-step playback's UI view, every this many ticks (a tenth of a second of the game's time at normal speed).
const PACED_UI_TICKS: u32 = sim_core::TICKS_PER_SECOND / 10;

/// What was under way when a panic came (it says so to the client): a save loading, a save checked.
#[derive(Clone, Copy, PartialEq)]
enum Doing {
    Other,
    LoadingSave,
    Checking,
}

thread_local! {
    static PORT: RefCell<Option<MessagePort>> = const { RefCell::new(None) };
    /// The simulation failed for good: nothing calls into it again.
    static STOPPED: Cell<bool> = const { Cell::new(false) };
    static DOING: Cell<Doing> = const { Cell::new(Doing::Other) };
    static PERFORMANCE: web_sys::Performance = js_sys::global()
        .unchecked_into::<web_sys::WorkerGlobalScope>()
        .performance()
        .expect("a worker has performance");
    static SIM: RefCell<Sim> = RefCell::new(Sim::default());
    /// The step's callback (for timers and `soon`), and `soon`'s channel: a message to itself runs it as the next
    /// task without a timer's least wait (the client's messages are tasks too, and get their turn).
    static STEP: RefCell<Option<(js_sys::Function, web_sys::MessageChannel)>> = const { RefCell::new(None) };
    /// The bench builds' timing over the stats' second (`stats`).
    #[cfg(feature = "bench")]
    static WIRE: Cell<Wire> = Cell::default();
}

/// Of the steps' busy time: the ticks', and what went to the client after them (snapshot, world, items, ui) with its
/// worst; the lot meshes' build ms and worst; the JSON bytes said (what a binary wire would be judged by).
#[cfg(feature = "bench")]
#[derive(Clone, Copy, Default)]
struct Wire {
    tick_ms: f64,
    wire_ms: f64,
    wire_max_ms: f64,
    mesh_ms: f64,
    mesh_max_ms: f64,
    bytes: f64,
}

#[cfg(feature = "bench")]
fn note(f: impl FnOnce(&mut Wire)) {
    WIRE.with(|w| {
        let mut v = w.get();
        f(&mut v);
        w.set(v);
    });
}

fn now() -> f64 {
    PERFORMANCE.with(|p| p.now())
}

fn scope() -> DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

/// Says `json` (and `parts`) to the client.
fn say(json: &str, parts: &[JsValue]) {
    PORT.with(|port| {
        #[cfg(feature = "bench")]
        note(|w| w.bytes += json.len() as f64);
        if let Some(port) = &*port.borrow()
            && let Err(err) = sab::post(port, json.as_bytes(), parts)
        {
            web_sys::console::error_2(&"[sim] a message did not go:".into(), &err);
        }
    });
}

/// A message as the client reads it (`FromWorker`, externally tagged: serde reads the variant straight from the
/// text, where an internally tagged `{ type, ... }` would have it buffer the whole world first): `head` written as
/// `{"type": kind, ...}` becomes `{kind: {...}}`, with `fields` added, each a JSON text the simulation
/// wrote (not parsed again here).
pub fn wire(mut head: Value, fields: &[(&str, &str)]) -> String {
    let kind = head
        .as_object_mut()
        .and_then(|o| o.remove("type"))
        .and_then(|t| t.as_str().map(String::from))
        .expect("a message has a type");
    let mut out = head.to_string();
    out.pop();
    for (key, raw) in fields {
        if out.len() > 1 {
            out.push(',');
        }
        out.push_str(&format!("\"{key}\":{raw}"));
    }
    format!("{{\"{kind}\":{out}}}}}")
}

fn error(message: &str, fatal: bool, problem: Option<&str>) {
    let mut m = json!({ "type": "error", "message": message, "fatal": fatal });
    if let Some(problem) = problem {
        m["problem"] = problem.into();
    }
    say(&wire(m, &[]), &[]);
}

fn failed(request_id: f64, message: &str) {
    say(
        &wire(
            json!({ "type": "failed", "requestId": request_id, "message": message }),
            &[],
        ),
        &[],
    );
}

fn stats(stats: SimThreadStats) {
    let stats = serde_json::to_value(stats).expect("stats are numbers");
    say(&wire(json!({ "type": "stats", "stats": stats }), &[]), &[]);
}

fn memory_bytes() -> f64 {
    let memory: js_sys::WebAssembly::Memory = wasm_bindgen::memory().unchecked_into();
    memory
        .buffer()
        .unchecked_into::<js_sys::ArrayBuffer>()
        .byte_length() as f64
}

/// The loop's clock and its counts over the last second.
struct Clock {
    step_ms: f64,
    next: f64,
    last_ui: f64,
    last_stats: f64,
    steps: u32,
    ticks: u32,
    busy_ms: f64,
    max_ms: f64,
}

enum Next {
    After(f64),
    Soon,
}

/// The worker's state. The view's and the watch's outlive a game (the client's camera is where it was).
#[derive(Default)]
struct Sim {
    game: Option<Game>,
    layout: SnapshotLayout,
    writer: Option<Writer<Shared>>,
    clock: Option<Clock>,
    /// A step is waiting on a timer or `soon` (one chain of steps at a time).
    looping: bool,
    last_structure: Option<u32>,
    last_items: Option<u32>,
    last_lights: Option<u32>,
    last_curtains: Option<u32>,
    /// Lot version and region the client last got the lot (walls, rooms, meshes) for.
    last_lot: Option<u32>,
    last_region: Option<Option<[i32; 4]>>,
    /// The view's `seq`: echoed with each world, so the client knows which view it was built for.
    view_seq: f64,
    /// When the structure, and the food, were last sent.
    world_at: f64,
    items_at: f64,
    /// The highest object id the client has had a world with: a resident using a newer one (just bought) would
    /// otherwise use a thing that isn't there yet.
    sent_object: f64,
    /// Tile rectangle whose walls and floors are sent to the renderer (None = whole town).
    region: Option<[i32; 4]>,
    /// The client has said which region it views. Till then no meshes go: a big world's whole town is 34 MB of them.
    viewed: bool,
    /// Tile rectangle the camera streams in: the sim's full-detail area (None: the view's).
    watched: Option<[i32; 4]>,
    /// `__crash('panic')`: the next step panics.
    panic_next: bool,
    /// Sim steps run so far: published with each snapshot (the renderer's clock counts steps, not snapshots).
    sim_steps: i32,
    /// Fixed-step playback: the clock is stopped and ticks run only as `advance` asks.
    frame_paced: bool,
    paced_ticks: u32,
}

/// The sim worker's entry: the generated `sim-worker` script calls it with the shell's first message, whose `client`
/// is the `MessagePort` to the client. Says it is alive and whether its thread is isolated (to the console and the
/// shell), then hears the client and the shell.
#[wasm_bindgen]
pub fn sim_main(start: JsValue) -> Result<(), JsValue> {
    let scope = scope();
    let isolated = Reflect::get(&scope, &"crossOriginIsolated".into())?.as_bool() == Some(true);
    web_sys::console::log_1(&format!("[sim] alive, isolated: {isolated}").into());
    std::panic::set_hook(Box::new(|info| {
        STOPPED.set(true);
        let message = info.to_string();
        web_sys::console::error_1(&format!("[sim] {message}").into());
        match DOING.get() {
            Doing::Checking => say(
                &wire(
                    json!({ "type": "checked", "problem": "failed", "message": message }),
                    &[],
                ),
                &[],
            ),
            Doing::LoadingSave => error(&message, true, Some("failed")),
            Doing::Other => error(&message, true, None),
        }
    }));
    let port: MessagePort = Reflect::get(&start, &"client".into())?.dyn_into()?;
    let heard = Closure::<dyn Fn(web_sys::MessageEvent)>::new(|event: web_sys::MessageEvent| {
        if !STOPPED.get() {
            hear(&event.data());
        }
    });
    port.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    heard.forget();
    PORT.with(|p| *p.borrow_mut() = Some(port));

    let shell = Closure::<dyn Fn(web_sys::MessageEvent)>::new(|event: web_sys::MessageEvent| {
        let field = |name: &str| {
            Reflect::get(&event.data(), &name.into())
                .ok()
                .and_then(|v| v.as_string())
        };
        if field("type").as_deref() == Some("saveNow") {
            let why = field("why").unwrap_or_default();
            web_sys::console::log_1(&format!("[sim] save now ({why})").into());
            // (Never after a panic: the state may be half changed, and the last good save must not be overwritten
            // with it.) With a slot's details (the crash screen's "Save and reload": the client stopped) the save is
            // written into that slot here, and the shell told; else it is taken and its size said.
            let save = if STOPPED.get() {
                Err("The game itself stopped: your last save is safe.".to_string())
            } else {
                SIM.with(|s| s.borrow().game.as_ref().map(Game::save))
                    .ok_or_else(|| "No game is running.".to_string())
            };
            let meta = field("meta");
            if let Ok(data) = &save {
                web_sys::console::log_1(
                    &format!("[sim] the save taken: {} bytes", data.len()).into(),
                );
            }
            let Some(meta) = meta else {
                return;
            };
            wasm_bindgen_futures::spawn_local(async move {
                let written = match (save, js_sys::JSON::parse(&meta)) {
                    (Ok(data), Ok(meta)) => {
                        let _ = Reflect::set(&meta, &"savedAt".into(), &js_sys::Date::now().into());
                        client_web::idb::write_js(meta, &data).await
                    }
                    (Err(e), _) => Err(e),
                    (_, Err(_)) => Err("the game's details could not be read".into()),
                };
                let said = js_sys::Object::new();
                let _ = Reflect::set(&said, &"type".into(), &"saved".into());
                let _ = Reflect::set(&said, &"why".into(), &why.into());
                if let Err(e) = written {
                    let _ = Reflect::set(&said, &"error".into(), &e.into());
                }
                let scope: DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
                let _ = scope.post_message(&said);
            });
        }
    });
    scope.set_onmessage(Some(shell.as_ref().unchecked_ref()));
    shell.forget();
    // An error nothing caught (in a callback): the game can't be trusted to go on.
    let uncaught = Closure::<dyn Fn(web_sys::ErrorEvent)>::new(|event: web_sys::ErrorEvent| {
        if !STOPPED.replace(true) {
            error(&event.message(), true, None);
        }
    });
    scope.set_onerror(Some(uncaught.as_ref().unchecked_ref()));
    uncaught.forget();

    let step = Closure::<dyn Fn()>::new(step)
        .into_js_value()
        .unchecked_into::<js_sys::Function>();
    let soon = web_sys::MessageChannel::new()?;
    soon.port1().set_onmessage(Some(&step));
    STEP.with(|s| *s.borrow_mut() = Some((step, soon)));

    let said = js_sys::Object::new();
    Reflect::set(&said, &"alive".into(), &true.into())?;
    Reflect::set(&said, &"isolated".into(), &isolated.into())?;
    scope.post_message(&said)
}

fn region(r: Option<[f64; 4]>) -> Option<[i32; 4]> {
    r.map(|r| r.map(|v| v as i32))
}

/// A message from the client. A panic ends the game (the hook); anything else fails just that request (a
/// command's error is told to the player).
fn hear(data: &JsValue) {
    let Some((json, parts)) = sab::open(data) else {
        return;
    };
    let message = match serde_json::from_slice::<ToWorker<Value>>(&json) {
        Ok(m) => m,
        Err(e) => {
            let id = serde_json::from_slice::<Value>(&json)
                .ok()
                .and_then(|v| v["requestId"].as_f64());
            let message = format!("The game could not read a message: {e}");
            match id {
                Some(id) => failed(id, &message),
                None => error(&message, false, None),
            }
            return;
        }
    };
    let part = |i: usize| parts.get(i).and_then(sab::text).unwrap_or_default();
    match message {
        ToWorker::Init { seed, speed, view } => start(&part(0), &part(1), seed, speed, view),
        ToWorker::Check => check(&part(0), &part(1)),
        ToWorker::DebugCrash { what } => debug_crash(what),
        message => SIM.with(|s| s.borrow_mut().hear(message)),
    }
}

impl Sim {
    fn hear(&mut self, message: ToWorker<Value>) {
        let request = match &message {
            ToWorker::Save { request_id }
            | ToWorker::SocialOptions { request_id, .. }
            | ToWorker::Events { request_id }
            | ToWorker::Blueprint { request_id, .. }
            | ToWorker::ShapeLand { request_id, .. }
            | ToWorker::WaterMask { request_id }
            | ToWorker::Advance { request_id, .. } => Some(*request_id),
            _ => None,
        };
        if let (Some(id), None) = (request, &self.game) {
            return failed(id, "The game isn't running.");
        }
        match message {
            ToWorker::View { region: r, seq } => {
                self.region = region(r);
                self.viewed = true;
                self.view_seq = seq;
                if self.game.is_some() {
                    self.watch();
                    self.post_world();
                }
            }
            ToWorker::Watch { region: r } => {
                self.watched = region(r);
                self.watch();
            }
            ToWorker::Pace { frames } => {
                self.frame_paced = frames;
                self.paced_ticks = 0;
            }
            ToWorker::End => {
                self.game = None;
                self.writer = None;
            }
            ToWorker::Save { request_id } => {
                let save = self.game().save();
                say(
                    &wire(json!({ "type": "saved", "requestId": request_id }), &[]),
                    &[sab::bytes(save.as_bytes()).into()],
                );
            }
            ToWorker::Inspect { sim } => {
                if let Some(g) = &mut self.game {
                    // (Their details at once, so the panel opens with them.)
                    g.inspect(sim.map(|s| s as u32));
                    self.post_ui();
                }
            }
            ToWorker::Resync => {
                if let Some(g) = &mut self.game {
                    g.resync_ui();
                    self.post_ui();
                }
            }
            ToWorker::Events { request_id } => {
                let events = self.game().events();
                say(
                    &wire(
                        json!({ "type": "events", "requestId": request_id }),
                        &[("events", &events)],
                    ),
                    &[],
                );
            }
            ToWorker::Blueprint {
                request_id,
                household,
            } => {
                let m = match self.game().blueprint(household as u32) {
                    Ok(data) => {
                        json!({ "type": "blueprint", "requestId": request_id, "data": data })
                    }
                    Err(e) => {
                        json!({ "type": "blueprint", "requestId": request_id, "data": null, "error": e })
                    }
                };
                say(&wire(m, &[]), &[]);
            }
            ToWorker::SocialOptions {
                request_id,
                actor,
                target,
            } => {
                let options = self.game().social_options(actor as u32, target as u32);
                say(
                    &wire(
                        json!({ "type": "socialOptions", "requestId": request_id }),
                        &[("options", &options)],
                    ),
                    &[],
                );
            }
            ToWorker::ShapeLand {
                request_id,
                command,
            } => match self.game().command(&command.to_string()) {
                // (Refused: answered as `failed`, not told to the player as other commands' errors are.)
                Err(e) => failed(request_id, &e),
                Ok(()) => {
                    self.publish(true);
                    self.post_ui();
                    say(
                        &wire(json!({ "type": "shaped", "requestId": request_id }), &[]),
                        &[],
                    );
                }
            },
            ToWorker::WaterMask { request_id } => {
                let mask = self.game().water_mask();
                let head = wire(json!({ "type": "waterMask", "requestId": request_id }), &[]);
                // (The mask's own fields beside the id.)
                say(
                    &format!("{},{}}}", &head[..head.len() - 2], &mask[1..]),
                    &[],
                );
            }
            ToWorker::Advance { request_id, ticks } => {
                let ran = self.advance(ticks as u32);
                say(
                    &wire(
                        json!({ "type": "advanced", "requestId": request_id, "ticks": ran }),
                        &[],
                    ),
                    &[],
                );
            }
            ToWorker::Command { command } => {
                let Some(g) = &mut self.game else { return };
                match g.command(&command.to_string()) {
                    Err(e) => error(&e, false, None),
                    Ok(()) => {
                        // (What the player did shows at once.)
                        self.publish(true);
                        self.post_ui();
                    }
                }
            }
            ToWorker::Init { .. } | ToWorker::Check | ToWorker::DebugCrash { .. } => {}
        }
    }

    /// The game, for a request (answered `failed` above when there is none).
    fn game(&mut self) -> &mut Game {
        self.game
            .as_mut()
            .expect("a request is answered only with a game")
    }

    /// What the camera streams in (`watched`; until the renderer says: the viewed lot) is simulated in full detail,
    /// lots nobody watches in less (`sim_core::lod`). The view (the focus lot's structure) and the watch are apart.
    fn watch(&mut self) {
        if let Some(g) = &mut self.game {
            g.set_view(self.region);
            g.set_watch(self.watched);
        }
    }

    fn post_ui(&mut self) {
        if let Some(g) = &mut self.game {
            let ui = g.ui_update();
            say(&wire(json!({ "type": "ui" }), &[("ui", &ui)]), &[]);
        }
    }

    /// `at_once`: send what changed now (a command's effect, the first world), not waiting for `WORLD_INTERVAL_MS`.
    fn publish(&mut self, at_once: bool) {
        let Some(g) = &mut self.game else { return };
        let version = g.structure_version();
        let changed = self.last_structure != Some(version);
        // A thing the client hasn't heard of, used already (one just bought, walked to at once): its world goes
        // now, not up to `WORLD_INTERVAL_MS` after the snapshots that name it.
        let newest = if changed {
            client_base::storeys::newest_object_used(g.snapshot(), &self.layout)
        } else {
            -1.0
        };
        if let Some(writer) = &mut self.writer {
            writer.write(g.snapshot(), self.sim_steps);
        }
        let at = now();
        let due = at_once || at - self.world_at >= WORLD_INTERVAL_MS || newest > self.sent_object;
        // (Before the world, which the renderer builds with them.)
        let lights = g.lights_version();
        // (A light that follows a use, a hood over a hob, bumps the version as it comes on or goes off.)
        if due && (changed || self.last_lights != Some(lights)) {
            self.last_lights = Some(lights);
            self.world_at = at;
            say(
                &wire(json!({ "type": "lamps" }), &[("off", &g.lamps_off())]),
                &[],
            );
        }
        let curtains = g.curtains_version();
        if due && (changed || self.last_curtains != Some(curtains)) {
            self.last_curtains = Some(curtains);
            self.world_at = at;
            say(
                &wire(
                    json!({ "type": "curtains" }),
                    &[("shut", &g.curtains_shut())],
                ),
                &[],
            );
        }
        if due && changed {
            self.post_world();
            // (Once for each: an id the world doesn't list doesn't send every change at once.)
            self.sent_object = self.sent_object.max(newest);
        }
        let g = self.game.as_mut().expect("a game");
        let items = g.items_version();
        if self.last_items != Some(items) && (at_once || at - self.items_at >= WORLD_INTERVAL_MS) {
            let json = wire(json!({ "type": "items" }), &[("items", &g.items())]);
            self.last_items = Some(items);
            self.items_at = at;
            say(&json, &[]);
        }
    }

    /// What changed of the structure since the last world sent: the lot (walls, openings, floors, and the rooms as a
    /// typed array) only when it changed, and of it only what did; its meshes when it or the viewed region did (once
    /// the client has said which it views). Most changes are a door opened or a thing moved: the client keeps the rest.
    fn post_world(&mut self) {
        let (region, viewed) = (self.region, self.viewed);
        let g = self.game.as_mut().expect("a game");
        let version = g.structure_version();
        let lot = g.lot_version();
        let world = g.structure_update(self.last_lot != Some(lot));
        self.last_structure = Some(version);
        self.world_at = now();
        let lot_changed = self.last_lot != Some(lot);
        let meshes_due = viewed && (lot_changed || self.last_region != Some(region));
        self.last_lot = Some(lot);
        self.sent_object = self.sent_object.max(newest_listed(&world));
        let g = self.game.as_mut().expect("a game");
        // (Only when they changed: a big world's are megabytes, and a fence or a floor leaves them.)
        let rooms = if lot_changed { g.rooms_changed() } else { None };
        let mut parts: Vec<JsValue> =
            vec![rooms.map_or(JsValue::NULL, |r| Uint16Array::from(&r[..]).into())];
        if meshes_due {
            let r = region.unwrap_or([0, 0, 1 << 16, 1 << 16]);
            for kind in 0..3 {
                let Mesh {
                    positions,
                    normals,
                    uvs,
                    indices,
                } = {
                    #[cfg(feature = "bench")]
                    let at = now();
                    let mesh = g.build_mesh(kind, r);
                    #[cfg(feature = "bench")]
                    note(|w| {
                        let ms = now() - at;
                        w.mesh_ms += ms;
                        w.mesh_max_ms = w.mesh_max_ms.max(ms);
                    });
                    mesh
                };
                parts.push(Float32Array::from(&positions[..]).into());
                parts.push(Float32Array::from(&normals[..]).into());
                parts.push(Float32Array::from(&uvs[..]).into());
                parts.push(Uint32Array::from(&indices[..]).into());
            }
            self.last_region = Some(region);
        }
        say(
            &wire(
                json!({ "type": "world", "view": self.view_seq }),
                &[("world", &world)],
            ),
            &parts,
        );
    }

    /// Fixed-step playback's ticks: `ticks` of them, a step each at normal speed, then the snapshot and everything
    /// they changed sent at once, and a UI view every `PACED_UI_TICKS`. The ticks run: fewer once the game is paused.
    fn advance(&mut self, ticks: u32) -> u32 {
        let g = self.game();
        let mut ran = 0;
        let mut steps = 0;
        while ran < ticks {
            let t = g.start_step();
            g.end_step();
            if t == 0 {
                break;
            }
            ran += t;
            steps += t as i32;
        }
        self.sim_steps += steps;
        self.publish(true);
        self.paced_ticks += ran;
        if self.paced_ticks >= PACED_UI_TICKS {
            self.paced_ticks %= PACED_UI_TICKS;
            self.post_ui();
        }
        ran
    }

    /// One step of the loop; when the next is due (None: no game, the loop ends).
    fn step(&mut self) -> Option<Next> {
        let (true, Some(mut clock)) = (self.game.is_some(), self.clock.take()) else {
            self.looping = false;
            return None;
        };
        let next = self.step_with(&mut clock);
        self.clock = Some(clock);
        Some(next)
    }

    fn step_with(&mut self, clock: &mut Clock) -> Next {
        let step_ms = clock.step_ms;
        // (Fixed-step playback: `advance` runs the ticks; the clock only waits to go on again, and says once a second
        // that the worker is there, as its stats do: the client takes a long silence for a hang.)
        if self.frame_paced {
            let at = now();
            if at - clock.last_stats >= STATS_INTERVAL_MS {
                stats(SimThreadStats {
                    target_per_second: 1000.0 / step_ms,
                    memory_bytes: memory_bytes(),
                    ..Default::default()
                });
                clock.last_stats = at;
                (clock.steps, clock.ticks, clock.busy_ms, clock.max_ms) = (0, 0, 0.0, 0.0);
            }
            clock.next = at + step_ms;
            return Next::After(step_ms);
        }
        let start = now();
        if self.panic_next {
            panic!("a panic on purpose (__crash)");
        }
        let g = self.game();
        // The speed's ticks; at super speed as many as fit in the step's share of time (none when it isn't super
        // speed, or no longer quiet at home).
        clock.ticks += g.start_step();
        let before = clock.ticks;
        while now() - start < step_ms * SUPER_SHARE && g.advance_more() {
            clock.ticks += 1;
        }
        let super_step = clock.ticks > before;
        g.end_step();
        #[cfg(feature = "bench")]
        let ticked = now();
        self.sim_steps += 1;
        self.publish(false);
        let mut at = now();
        if at - clock.last_ui >= UI_INTERVAL_MS {
            clock.last_ui = at;
            self.post_ui();
            at = now();
        }
        clock.steps += 1;
        clock.busy_ms += at - start;
        clock.max_ms = clock.max_ms.max(at - start);
        #[cfg(feature = "bench")]
        note(|w| {
            w.tick_ms += ticked - start;
            w.wire_ms += at - ticked;
            w.wire_max_ms = w.wire_max_ms.max(at - ticked);
        });
        if at - clock.last_stats >= STATS_INTERVAL_MS {
            let span = at - clock.last_stats;
            let steps = f64::from(clock.steps);
            let s = SimThreadStats {
                steps_per_second: steps * 1000.0 / span,
                target_per_second: 1000.0 / step_ms,
                ticks_per_second: f64::from(clock.ticks) * 1000.0 / span,
                step_ms: clock.busy_ms / steps,
                step_max_ms: clock.max_ms,
                busy: clock.busy_ms / span,
                memory_bytes: memory_bytes(),
                ..Default::default()
            };
            #[cfg(feature = "bench")]
            let s = {
                let w = WIRE.with(Cell::take);
                SimThreadStats {
                    tick_ms: w.tick_ms / steps,
                    wire_ms: w.wire_ms / steps,
                    wire_max_ms: w.wire_max_ms,
                    mesh_ms: w.mesh_ms / steps,
                    mesh_max_ms: w.mesh_max_ms,
                    wire_bytes: w.bytes * 1000.0 / span,
                    ..s
                }
            };
            stats(s);
            clock.last_stats = at;
            (clock.steps, clock.ticks, clock.busy_ms, clock.max_ms) = (0, 0, 0.0, 0.0);
        }
        clock.next += step_ms;
        // (Steps due by now run at once: those of at most MAX_BACKLOG_MS.)
        clock.next = clock.next.max(at - MAX_BACKLOG_MS);
        // (At super speed a step's ticks are what the time allows: the next goes at once rather than wait out a
        // timer's floor. At the other speeds the timer keeps the game to its speed's real time.)
        let delay = (clock.next - at).max(0.0);
        if delay == 0.0 || (super_step && delay < TIMER_FLOOR_MS) {
            Next::Soon
        } else {
            Next::After(delay)
        }
    }
}

/// The highest object id a world update lists (its things, or the ones spliced in), -1 if none.
fn newest_listed(world: &str) -> f64 {
    #[derive(serde::Deserialize)]
    struct Id {
        id: f64,
    }
    #[derive(serde::Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Listed {
        objects: Option<Vec<Id>>,
        object_splice: Option<(f64, f64, Vec<Id>)>,
    }
    let listed: Option<Listed> = serde_json::from_str(world).ok();
    let ids = listed.and_then(|l| l.objects.or(l.object_splice.map(|s| s.2)));
    ids.into_iter().flatten().fold(-1.0, |m, o| m.max(o.id))
}

fn schedule(next: Next) {
    STEP.with(|s| {
        let s = s.borrow();
        let Some((step, soon)) = &*s else { return };
        match next {
            Next::Soon => {
                let _ = soon.port2().post_message(&JsValue::from(0));
            }
            // (A timer's delay is a whole number of milliseconds, as the browser takes it.)
            Next::After(ms) => {
                let _ =
                    scope().set_timeout_with_callback_and_timeout_and_arguments_0(step, ms as i32);
            }
        }
    });
}

fn step() {
    if STOPPED.get() {
        return;
    }
    if let Some(next) = SIM.with(|s| s.borrow_mut().step()) {
        schedule(next);
    }
}

/// A game starts: each phase says it is under way (the client gives up on a start only when it stalls).
fn start(
    content: &str,
    source: &str,
    seed: Option<f64>,
    speed: Option<f64>,
    view: Option<[f64; 4]>,
) {
    say(&wire(json!({ "type": "starting" }), &[]), &[]);
    DOING.set(if seed.is_none() {
        Doing::LoadingSave
    } else {
        Doing::Other
    });
    let made = match seed {
        Some(seed) => Game::new(content, source, seed as u32).map_err(|message| (None, message)),
        None => {
            Game::from_save(content, source).map_err(|e| (e.problem.map(|p| p.name()), e.message))
        }
    };
    DOING.set(Doing::Other);
    let mut game = match made {
        Ok(game) => game,
        Err((problem, message)) => return error(&message, true, problem),
    };
    let layout_json = game.snapshot_layout();
    let layout = match read_layout(&layout_json) {
        Ok(layout) => layout,
        Err(message) => return error(&message, true, None),
    };
    // The first UI view is taken before the start's speed holds the game: it carries the game's own speed (a
    // save's), which play resumes at.
    let saved_speed = game.world.speed;
    let ui = game.ui_update();
    // (Before the first step: a game that starts paused runs none.)
    if let Some(speed) = speed
        && let Err(e) = game.command(&client_base::js::stringify(
            &json!({ "type": "setSpeed", "speed": speed }),
        ))
    {
        return error(&e, true, None);
    }
    let (buffer, shared) = Shared::create(layout.capacity as usize);
    let catalog = game.catalog();
    let step_ms = 1000.0 / layout.ticks_per_second;
    let loop_now = SIM.with(|s| {
        let mut s = s.borrow_mut();
        let old = std::mem::take(&mut *s);
        // (Everything is the new game's, its view and its watch too: its client says them once its first world has
        // come, as a page's first game hears them. The last game's watch on the new one put that game's part of
        // town in full detail first, and the same save then played on differently by what was played before it.
        // Its views are counted from 0 again: a new game's bridge counts its own, and holds back a world told for
        // another count, so a second game in the page would never see its first world.)
        *s = Sim {
            view_seq: 0.0,
            region: region(view),
            viewed: view.is_some(),
            looping: true,
            sent_object: -1.0,
            world_at: f64::NEG_INFINITY,
            items_at: f64::NEG_INFINITY,
            layout,
            writer: Some(Writer::new(shared)),
            game: Some(game),
            ..Sim::default()
        };
        s.watch();
        say(
            &wire(
                json!({ "type": "ready", "speed": saved_speed }),
                &[("layout", &layout_json), ("catalog", &catalog)],
            ),
            &[buffer.into()],
        );
        s.publish(true);
        // (The next update says the speed it's held at.)
        say(&wire(json!({ "type": "ui" }), &[("ui", &ui)]), &[]);
        let at = now();
        s.clock = Some(Clock {
            step_ms,
            next: at + step_ms,
            last_ui: 0.0,
            last_stats: at,
            steps: 0,
            ticks: 0,
            busy_ms: 0.0,
            max_ms: 0.0,
        });
        !old.looping
    });
    if loop_now {
        schedule(Next::After(step_ms));
    }
}

/// Opens a save only to see whether it can be played (an imported file), then lets it go.
fn check(content: &str, save: &str) {
    DOING.set(Doing::Checking);
    let checked = Game::from_save(content, save);
    DOING.set(Doing::Other);
    let m = match checked {
        Ok(_) => json!({ "type": "checked", "problem": null, "message": "" }),
        Err(e) => match e.problem {
            Some(p) => json!({ "type": "checked", "problem": p.name(), "message": e.message }),
            None => return error(&e.message, true, None),
        },
    };
    say(&wire(m, &[]), &[]);
}

/// `?debug`'s `__crash`: fails on purpose, to see how the game copes.
fn debug_crash(what: Crash) {
    match what {
        Crash::Panic => SIM.with(|s| s.borrow_mut().panic_next = true),
        Crash::Throw => {
            let throw = Closure::once_into_js(|| -> () {
                wasm_bindgen::throw_str("an error nothing caught, on purpose (__crash)")
            });
            let _ = scope()
                .set_timeout_with_callback_and_timeout_and_arguments_0(throw.unchecked_ref(), 0);
        }
        Crash::Hang => loop {
            std::hint::spin_loop();
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_its_kind_and_its_fields() {
        assert_eq!(
            wire(json!({ "type": "ui" }), &[("ui", r#"{"full":true}"#)]),
            r#"{"ui":{"ui":{"full":true}}}"#
        );
        assert_eq!(
            wire(json!({ "type": "a", "b": 1 }), &[("c", "[]"), ("d", "2")]),
            r#"{"a":{"b":1,"c":[],"d":2}}"#
        );
        assert_eq!(
            wire(json!({ "type": "starting" }), &[]),
            r#"{"starting":{}}"#
        );
    }

    #[test]
    fn the_newest_thing_listed() {
        assert_eq!(
            newest_listed(r#"{"version":1,"objects":[{"id":4},{"id":9},{"id":2}]}"#),
            9.0
        );
        assert_eq!(
            newest_listed(r#"{"version":1,"objectSplice":[0,1,[{"id":12}]]}"#),
            12.0
        );
        assert_eq!(newest_listed(r#"{"version":1}"#), -1.0);
    }
}
