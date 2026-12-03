//! The bench bridge (D-01, `render-plan/hooks.md`): `window.__bench` and the measuring hooks of a bench build, answered
//! in the client's thread. The shell puts up what `HOOKS` names; every call comes as `ToClient::Hook` and is answered
//! by id once done (`settle`, `counts`, `run` after the frames they wait for), so the tools act and then read. Every
//! time is taken here (frame callbacks, `worker::now`), never on the page.
//!
//! What a hook drives that is not there yet (the camera, the light's hour, the game a state starts) is held as the
//! value the tools gave, for its package to read: `view`, `hour`, `ticks`, `state`.

mod measure;
pub mod report;

use client_base::lens::DEFAULT_ORBIT;
use client_base::noise::{Mulberry32, mulberry32};
use client_game::bridge::SimBridge;
use client_logic::bench_flags::{self, BenchCamera, BenchFlags, BenchOver, BenchWalls};
use client_render::frame::Renderer;
use client_web::events::{Input, PointerKind};
use client_web::worker::{self, Link, ToShell};
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

thread_local! {
    /// The playback's dice in a fixed-step run (None: the browser's).
    static DICE: RefCell<Option<Mulberry32>> = const { RefCell::new(None) };
}

/// The playback's dice (`restartDice`): what the game's life draws by chance (the birds, the director) takes the same
/// numbers from each fixed-step run's start; else `Math.random`.
pub fn dice() -> f64 {
    DICE.with_borrow_mut(|d| {
        d.as_mut()
            .map_or_else(js_sys::Math::random, Mulberry32::next)
    })
}

/// The dice from their start (`on`, the TS's `mulberry32(1)`), or the browser's again.
fn restart_dice(on: bool) {
    DICE.set(on.then(|| mulberry32(1.0)));
}

/// The hooks put up on the page (`ToShell::Hooks`); the last two are answered by `main_loop` (D-02).
const HOOKS: [&str; 23] = [
    "__bench.pose",
    "__bench.hour",
    "__bench.freeze",
    "__bench.settle",
    "__bench.counts",
    "__bench.walls",
    "__bench.view",
    "__bench.release",
    "__bench.reset",
    "__bench.idle",
    "__bench.load",
    "__bench.step",
    "__bench.run",
    "__bench.state",
    "__bench.input",
    "__bench.draws",
    "__gameStats",
    "__osw.stats",
    "__memCensus",
    "__perfReport",
    "__camera",
    "__threads",
    "__llmBench",
];

/// `benchTime.ts`: frames `run` settles for at most, and how long (ms and frames) they must draw the same.
const SETTLE_FRAMES: u32 = 2000;
const STEADY_MS: f64 = 3000.0;
const STEADY_FRAMES: u32 = 10;
/// The frames `settle` ends with.
const SETTLE: u32 = 3;
/// `settle`'s and `load`'s limit when none is given (ms).
const SETTLE_LIMIT_MS: f64 = 60_000.0;
/// How long (ms) a run holds its clock for work not done before it goes on without it.
const HOLD_LIMIT_MS: f64 = 5000.0;
/// A frame callback this long after one that asked for the next is a dropped frame (`perf.ts` `DROP_MS`).
const DROP_MS: f64 = 20.0;
/// A client frame longer than this is a long task of the client's thread (the browser's long-task entries exist
/// only on the main thread).
const LONG_TASK_MS: f64 = 50.0;
/// Dropped frames and long tasks kept, at most (`perf.ts`).
const KEPT: usize = 200;

/// What a call waits for before it is answered.
enum Wait {
    /// Until `until` frames are drawn (`settle`, `hour`, `reset`, `load`), or `deadline`: answered with `value`
    /// (with `settledMs` from `since`, for `load`). `calm` (`settle`): the frames count once nothing streams in
    /// or builds (`Bench::busy`), as the TS bench's `settle` waits for the street and the builds.
    Frames {
        id: u32,
        until: u64,
        calm: bool,
        deadline: f64,
        value: Option<Value>,
        since: Option<f64>,
    },
    /// `counts(frames)`: each drawn frame's draws.
    Counts { id: u32, left: u32, draws: Vec<f64> },
    /// `run(frames)`: frames drawn with the clock held until they draw the same, then each frame's counts.
    Run(Box<Run>),
}

struct Run {
    id: u32,
    frames: u32,
    settling: bool,
    settle_frames: u32,
    steady_from: f64,
    steady: u32,
    last: f64,
    was_frozen: bool,
    t0: f64,
    draws: Vec<f64>,
    /// Of each frame's draws: those into the sun's map, the lamps' layers, the depth pre-pass and the mirrors.
    views: [Vec<f64>; 4],
    /// The client thread's time on the counted frames (ms).
    cpu: f64,
    /// The sun's map drawn again in each frame (`Counts::sun`: 0 not, 1 what moves, 2 + why the picture too).
    sun: Vec<u8>,
    /// The frames before which the run held its clock for work not done (`Bench::working`): [frame, what, ms]; since
    /// when and for what it holds now; and that it held to the limit once, and holds no more.
    held: Vec<[f64; 3]>,
    holding: Option<(f64, u8)>,
    gave_up: bool,
    /// The game's speed for the run (`speed`, 1 by default).
    speed: f64,
    /// Fixed-step playback: where the run's frame clock starts (ms; NaN until its first frame), the ticks asked
    /// for so far and the ticks the simulation ran.
    from: f64,
    tick: f64,
    ran: f64,
}

/// A frame in fixed-step playback (`Bench::step_frame`).
pub enum Step {
    /// Not a run's counted frame: drawn as any.
    Free,
    /// Its ticks asked for and not yet run: nothing is drawn.
    Wait,
    /// Its ticks run: drawn at this clock (ms).
    At(f64),
    /// Work the frames before started is not done: the game's frame at the last frame's clock, nothing drawn, no
    /// ticks asked for.
    Hold(f64),
}

/// The queue's "work done" as something to await: its callback must be `Send`, which nothing of the client's loop is.
#[derive(Default)]
struct Done {
    done: AtomicBool,
    waker: Mutex<Option<Waker>>,
}

struct WhenDone(Arc<Done>);

impl Future for WhenDone {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if let Ok(mut waker) = self.0.waker.lock() {
            *waker = Some(cx.waker().clone());
        }
        if self.0.done.load(Ordering::Acquire) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }
}

/// What a fetch was for.
enum Fetched {
    /// `load(state)`: the call, when it started.
    Load { id: u32, t0: f64, settle: bool },
    /// The `?bench=` page's scene.
    Scene,
}

/// Fetches done off the frame, taken at the next one.
type Inbox = Rc<RefCell<Vec<(Fetched, Result<String, String>)>>>;

/// The input-to-picture probe (`__bench.input`): from the browser making a pointer event to the frame that drew its
/// effect, and to the GPU having done that frame, for every drag move that changed the picture.
#[derive(Default)]
struct InputProbe {
    on: bool,
    /// The newest drag move's time (`timeOrigin + now`) not yet in a drawn frame.
    pending: Option<f64>,
    /// To the end of the client's frame that drew it (ms).
    acted: Vec<f64>,
    /// To the queue's "work done" for that frame (ms), filled by its callback.
    done: Arc<Mutex<Vec<f64>>>,
}

pub struct Bench {
    link: Link,
    url: String,
    origin: String,
    /// The page's flags: its `?bench=`, or a `?debug` page's defaults.
    flags: BenchFlags,
    /// A `?bench=` page (measured from the start).
    page: bool,
    view: Value,
    /// The pose is the bench's (not the player's).
    held: bool,
    /// The scene still streams in or builds (the lot view says each frame): `settle` waits.
    pub busy: bool,
    /// What the lot view is still working on (`LotView::working`): a run's next frame waits for it.
    pub working: u8,
    /// The session's counts, taken as `__gameStats` is called (G-10).
    pub session: Option<Value>,
    hour: Option<f64>,
    ticks: Option<f64>,
    frozen: bool,
    idle: bool,
    /// The state `load` brought (`__bench.state`), and the one still to start as Continue does (`take_start`).
    state: Option<String>,
    start: Option<String>,
    /// `load`s answered once the game is up: id, its start, whether it settles after, the state's tick.
    ups: Vec<(u32, f64, bool, f64)>,
    /// Fixed-step playback: the simulation paced (its clock stopped), and the frame's ticks asked for (what came
    /// back: the ticks run).
    paced: bool,
    /// A game the bench loaded stands still until stepped, so a run's frames start from the state as saved (`step(null)`
    /// lets it run in real time).
    hold: bool,
    step: Option<Rc<Cell<Option<f64>>>>,
    /// A counted frame drawn off the refresh, at once (the client's frame, called as soon as what the frame waits for
    /// is there); None: at the next refresh.
    pub direct: Option<Rc<dyn Fn()>>,
    /// The last counted frame's work is still with the GPU: the next one waits for it, so a run draws as fast as the
    /// machine draws its frames and no faster.
    gpu_busy: Rc<Cell<bool>>,
    /// A run's waits so far (ms): for the simulation's ticks, for the GPU.
    waited: [Rc<Cell<f64>>; 2],
    /// `__bench.draws` calls to answer, and the census on its way back (`Lot::census`).
    pub census_asked: Vec<u32>,
    census: Option<Census>,
    /// A run's counted frames or fixed steps start: the game's speed for them, for the client to give the game (with
    /// its clocks started again).
    pub speed: Option<f64>,
    camera: Value,
    pixel_ratio: f64,
    gpustats: bool,
    calls: Vec<(u32, String, Vec<Value>)>,
    waits: Vec<Wait>,
    inbox: Inbox,
    fetching: u32,
    input: InputProbe,
    long_tasks: Vec<Value>,
    dropped: Vec<Value>,
    /// Allocations at the frame's start, and the frames' mean and most (`hooks::spans`).
    alloc_mark: u64,
    allocs: (f64, u64, u64),
    last_frame: Option<(f64, bool)>,
    seen: u64,
    measure: Option<measure::Measure>,
    started: bool,
}

/// The camera's name in the URL (`cam=`).
fn cam_name(cam: BenchCamera) -> &'static str {
    match cam {
        BenchCamera::Orbit => "orbit",
        BenchCamera::Wide => "wide",
        BenchCamera::Build => "build",
        BenchCamera::Dusk => "dusk",
        BenchCamera::Mirror => "mirror",
        BenchCamera::MirrorStill => "mirror-still",
        BenchCamera::Roam => "roam",
        BenchCamera::Street => "street",
        BenchCamera::Town => "town",
        BenchCamera::Over => "over",
        BenchCamera::Zoom => "zoom",
    }
}

/// `BenchView` of the page's flags.
fn flags_view(f: &BenchFlags) -> Value {
    json!({
        "cam": cam_name(f.cam), "at": f.at, "hold": f.hold,
        "orbit": { "radius": f.orbit.radius, "beta": f.orbit.beta, "tx": f.orbit.tx, "tz": f.orbit.tz,
            "town": f.orbit.town },
        "alpha": Value::Null,
        "over": if f.over == BenchOver::Centre { "centre" } else { "home" },
        "walls": f.walls.map(|w| match w {
            BenchWalls::Up => "up",
            BenchWalls::Cutaway => "cutaway",
            BenchWalls::Down => "down",
        }),
    })
}

/// `BenchView` of a `BenchPose`: what it leaves out is the flags' default (an orbit from the path's start over the
/// home, the game's own walls), so one pose never carries over into the next.
fn pose_view(pose: &Value, hold: bool) -> Value {
    let or = |key: &str, default: Value| {
        pose.get(key)
            .filter(|v| !v.is_null())
            .cloned()
            .unwrap_or(default)
    };
    json!({
        "cam": or("cam", json!("orbit")), "at": or("at", json!(0)), "hold": hold,
        "orbit": { "radius": or("radius", Value::Null), "beta": or("beta", Value::Null), "tx": or("tx", json!(0)),
            "tz": or("tz", json!(0)), "town": or("townCentre", json!(false)) },
        "alpha": or("alpha", Value::Null),
        "over": if pose.get("over").and_then(Value::as_str) == Some("centre") { "centre" } else { "home" },
        "walls": or("walls", Value::Null),
    })
}

impl Bench {
    /// The bench of a page at `url`: its hooks put up, and on a `?bench=` page its scene asked for.
    pub fn new(link: &Link, url: &str) -> Bench {
        let query = url.split_once('?').map_or("", |(_, q)| q);
        let measured = bench_flags::bench(query);
        let page = measured.is_some();
        let flags = measured.unwrap_or_else(|| {
            // (`installDebugBench`'s: no scene, nothing measured, the pose held at the path's start.)
            let mut f = bench_flags::bench("bench=debug&hold=1&secs=0&warmup=0")
                .expect("the debug page's flags");
            f.scene = String::new();
            f
        });
        link.to_shell(&ToShell::Hooks(HOOKS.map(String::from).to_vec()));
        let origin = url
            .split_once("://")
            .map(|(scheme, rest)| format!("{scheme}://{}", rest.split('/').next().unwrap_or("")))
            .unwrap_or_default();
        let mut bench = Bench {
            link: link.clone(),
            url: url.to_string(),
            origin,
            view: flags_view(&flags),
            held: page,
            busy: false,
            working: 0,
            session: None,
            hour: flags.hour,
            ticks: None,
            frozen: flags.diag.contains(&"freeze"),
            idle: false,
            state: None,
            start: None,
            ups: Vec::new(),
            paced: false,
            hold: false,
            step: None,
            direct: None,
            gpu_busy: Rc::default(),
            waited: Default::default(),
            census_asked: Vec::new(),
            census: None,
            speed: None,
            camera: json!({ "alpha": DEFAULT_ORBIT.alpha, "beta": DEFAULT_ORBIT.beta, "radius": DEFAULT_ORBIT.radius,
                "target": [0, 0, 0] }),
            pixel_ratio: 1.0,
            gpustats: query
                .split(['&', '#'])
                .any(|p| p == "gpustats" || p.starts_with("gpustats=")),
            calls: Vec::new(),
            waits: Vec::new(),
            inbox: Rc::default(),
            fetching: 0,
            input: InputProbe::default(),
            long_tasks: Vec::new(),
            dropped: Vec::new(),
            alloc_mark: 0,
            allocs: (0.0, 0, 0),
            last_frame: None,
            seen: 0,
            measure: None,
            started: false,
            page,
            flags,
        };
        if page {
            bench.measure = Some(measure::Measure::new());
            let scene = match bench.flags.scene.as_str() {
                // (The big world is the village's, tiled for the renderer.)
                "bigworld" => "village".to_string(),
                scene => scene.to_string(),
            };
            bench.fetch(Fetched::Scene, &scene);
        }
        bench
    }

    /// A hook called (`ToClient::Hook`): done at the next frame, with the renderer.
    pub fn call(&mut self, id: u32, name: String, args: &str) {
        match serde_json::from_str::<Vec<Value>>(args) {
            Ok(args) => self.calls.push((id, name, args)),
            Err(err) => self.answer(id, Err(format!("{name}: arguments: {err}"))),
        }
    }

    /// Something to do at the next refresh.
    fn busy(&self) -> bool {
        !self.calls.is_empty()
            || self.fetching > 0
            || self
                .measure
                .as_ref()
                .is_some_and(measure::Measure::wants_frames)
            || !self.census_asked.is_empty()
            || self.census.is_some()
    }

    fn answer(&self, id: u32, result: Result<Option<Value>, String>) {
        let (ok, json) = match result {
            Ok(value) => (true, value.map(|v| v.to_string()).unwrap_or_default()),
            Err(why) => (false, why),
        };
        self.link.to_shell(&ToShell::Answer { id, ok, json });
    }

    fn mirror(&self, name: &str, value: &Value) {
        self.link.to_shell(&ToShell::Mirror {
            name: name.into(),
            json: value.to_string(),
        });
    }

    /// A state's JSON fetched off the frame (`state_text`), taken at a later frame.
    fn fetch(&mut self, what: Fetched, state: &str) {
        let inbox = self.inbox.clone();
        let (origin, state) = (self.origin.clone(), state.to_string());
        self.fetching += 1;
        wasm_bindgen_futures::spawn_local(async move {
            let text = state_text(&origin, &state).await;
            inbox.borrow_mut().push((what, text));
        });
    }

    /// An input event, before the frame acts on it. With the input probe on, a drag move changes the picture (it
    /// stands for the orbit drag until the camera's controls are there).
    pub fn event(&mut self, event: &Input, renderer: Option<&mut Renderer>) {
        match (event, renderer) {
            (Input::Resize { pixel_ratio, .. }, _) => self.pixel_ratio = *pixel_ratio,
            (
                Input::Pointer {
                    kind: PointerKind::Move,
                    buttons,
                    time,
                    ..
                },
                Some(renderer),
            ) if self.input.on && *buttons != 0 => {
                renderer.gate.scene_changed();
                self.input.pending = Some(*time);
            }
            _ => {}
        }
    }

    /// Before the renderer's frame at `now` (the frame callback's clock): the fetches and calls done, the waits'
    /// frames asked for. Whether the renderer draws (not while idle).
    pub fn before(&mut self, renderer: &mut Renderer, now: f64) -> bool {
        if !self.started {
            self.started = true;
            if self.gpustats {
                renderer.measure_gpu(true);
            }
            if self.page {
                measure::start(self, renderer);
            }
        }
        self.alloc_mark = crate::hooks::spans::allocs();
        let fetched = std::mem::take(&mut *self.inbox.borrow_mut());
        for (what, text) in fetched {
            self.fetching -= 1;
            self.fetched(renderer, what, text);
        }
        for (id, name, args) in std::mem::take(&mut self.calls) {
            if let Some(result) = self.hook(renderer, id, &name, &args) {
                self.answer(id, result);
            }
        }
        if let Some(mut m) = self.measure.take()
            && !m.before(self, renderer, now)
        {
            self.measure = Some(m);
        }
        if self.wants_frame(renderer.stats.frames) {
            renderer.gate.force(1);
        }
        !self.idle
    }

    fn wants_frame(&self, frames: u64) -> bool {
        self.waits.iter().any(|w| match w {
            Wait::Frames { until, .. } => frames < *until,
            Wait::Counts { .. } | Wait::Run(_) => true,
        })
    }

    /// After the renderer's frame: a drawn frame counted for the waits and the measurement; the long tasks and the
    /// dropped frames. `start`: the client's frame start, `updated` its own work done (both `worker::now`); `more`:
    /// the loop asks for another frame already. Whether the bench wants another.
    pub fn after(
        &mut self,
        renderer: &mut Renderer,
        now: f64,
        start: f64,
        updated: f64,
        more: bool,
    ) -> bool {
        let end = worker::now();
        let drew = renderer.stats.frames != self.seen;
        self.seen = renderer.stats.frames;
        if drew {
            let n = crate::hooks::spans::allocs() - self.alloc_mark;
            let (mean, most, frames) = self.allocs;
            self.allocs = (
                mean + (n as f64 - mean) / (frames + 1) as f64,
                most.max(n),
                frames + 1,
            );
        }
        if let Some((last, true)) = self.last_frame
            && now - last >= DROP_MS
        {
            keep(
                &mut self.dropped,
                json!({ "at": last, "gap": now - last, "phase": "" }),
            );
        }
        if end - start > LONG_TASK_MS {
            keep(
                &mut self.long_tasks,
                json!({ "start": now, "ms": end - start, "phase": "frame" }),
            );
        }
        if drew {
            self.drawn(renderer, end, end - start);
        }
        self.expire(end);
        if let Some(value) = self.census.as_ref().and_then(Census::take) {
            for id in self.census.take().map(|c| c.ids).unwrap_or_default() {
                self.answer(id, Ok(Some(value.clone())));
            }
        }
        if let Some(m) = &mut self.measure {
            m.after(renderer, start, updated, end, drew);
        }
        let want = self.busy() || self.wants_frame(renderer.stats.frames);
        self.last_frame = Some((now, more || want));
        want
    }

    /// A drawn frame: the waits it ends, the input probe's times.
    fn drawn(&mut self, renderer: &mut Renderer, end: f64, cpu: f64) {
        if let Some(time) = self.input.pending.take() {
            self.input.acted.push(end - time);
            let done = self.input.done.clone();
            renderer.gpu.queue.on_submitted_work_done(move || {
                if let Ok(mut done) = done.lock() {
                    done.push(worker::now() - time);
                }
            });
        }
        let last = renderer.stats.last;
        let draws = f64::from(last.draws);
        let views = [
            last.shadow_draws,
            last.lamp_draws,
            last.pre_draws,
            last.mirror_draws,
        ];
        let frames = renderer.stats.frames;
        let mut counted = false;
        let mut answers = Vec::new();
        let mut frozen = None;
        let mut speed = None;
        // (A fixed step's frame drawn: its ticks are the run's.)
        let stepped = self
            .step
            .take_if(|s| s.get().is_some())
            .and_then(|s| s.get());
        let ticks = self.ticks.unwrap_or(1.0);
        let busy = self.busy;
        self.waits.retain_mut(|wait| match wait {
            Wait::Frames {
                until, calm: true, ..
            } if busy => {
                *until = renderer.want_frames(3);
                true
            }
            Wait::Frames { until, .. } if frames < *until => true,
            Wait::Frames {
                id, value, since, ..
            } => {
                answers.push((*id, Ok(settled(value.take(), *since, end))));
                false
            }
            Wait::Counts {
                id,
                left,
                draws: all,
            } => {
                all.push(draws);
                *left -= 1;
                if *left > 0 {
                    return true;
                }
                answers.push((*id, Ok(Some(counts_of(all)))));
                false
            }
            Wait::Run(run) if run.settling => {
                run.settle_frames += 1;
                if draws == run.last {
                    run.steady += 1;
                } else {
                    run.last = draws;
                    run.steady_from = end;
                    run.steady = 0;
                }
                let steady = run.steady >= STEADY_FRAMES && end - run.steady_from >= STEADY_MS;
                if steady || run.settle_frames >= SETTLE_FRAMES {
                    // (However long settling took, the run starts alike.)
                    run.settling = false;
                    frozen = Some(run.was_frozen);
                    speed = Some(run.speed);
                    run.t0 = end;
                    restart_dice(true);
                    for w in &self.waited {
                        w.set(0.0);
                    }
                }
                true
            }
            Wait::Run(run) => {
                if let Some(ran) = stepped {
                    run.tick += ticks;
                    run.ran += ran;
                }
                run.draws.push(draws);
                for (list, n) in run.views.iter_mut().zip(views) {
                    list.push(f64::from(n));
                }
                run.cpu += cpu;
                run.sun.push(last.sun);
                counted = true;
                if (run.draws.len() as u32) < run.frames {
                    return true;
                }
                let waited = [self.waited[0].get(), self.waited[1].get()];
                answers.push((run.id, Ok(Some(run_of(run, end, waited)))));
                false
            }
        });
        // (A counted frame's work with the GPU: the next one waits until it is done, and is then drawn at once.)
        if let (true, Some(direct)) = (counted, self.direct.clone()) {
            let (busy, waited) = (self.gpu_busy.clone(), self.waited[1].clone());
            busy.set(true);
            let done = Arc::new(Done::default());
            let told = done.clone();
            renderer.gpu.queue.on_submitted_work_done(move || {
                told.done.store(true, Ordering::Release);
                if let Some(waker) = told.waker.lock().ok().and_then(|mut w| w.take()) {
                    waker.wake();
                }
            });
            wasm_bindgen_futures::spawn_local(async move {
                WhenDone(done).await;
                busy.set(false);
                waited.set(waited.get() + worker::now() - end);
                direct();
            });
        }
        if let Some(on) = frozen {
            self.frozen = on;
            renderer.set_frozen(on);
        }
        if speed.is_some() {
            self.speed = speed;
        }
        for (id, result) in answers {
            self.answer(id, result);
        }
    }

    /// Frame waits past their deadline answered as they are (`settle`'s limit).
    fn expire(&mut self, end: f64) {
        let mut answers = Vec::new();
        self.waits.retain_mut(|wait| match wait {
            Wait::Frames {
                id,
                deadline,
                value,
                since,
                ..
            } if end >= *deadline => {
                answers.push((*id, settled(value.take(), *since, end)));
                false
            }
            _ => true,
        });
        for (id, value) in answers {
            self.answer(id, Ok(value));
        }
    }

    /// Answered once `n` more frames are drawn, or after `limit_ms`.
    fn after_frames(
        &mut self,
        renderer: &mut Renderer,
        id: u32,
        n: u32,
        limit_ms: f64,
        value: Option<Value>,
        since: Option<f64>,
    ) {
        self.waits.push(Wait::Frames {
            id,
            until: renderer.want_frames(n),
            calm: n == SETTLE,
            deadline: worker::now() + limit_ms,
            value,
            since,
        });
    }

    fn set_frozen(&mut self, renderer: &mut Renderer, on: bool) {
        self.frozen = on;
        renderer.set_frozen(on);
    }

    fn fetched(&mut self, renderer: &mut Renderer, what: Fetched, text: Result<String, String>) {
        match what {
            Fetched::Load { id, t0, settle } => {
                match text.and_then(|text| Ok((tick_of(&text)?, text))) {
                    Ok((tick, text)) => {
                        // (Started by the client as Continue starts a save, in this page; answered once it is up.)
                        self.state = Some(text.clone());
                        self.start = Some(text);
                        self.ups.push((id, t0, settle, tick));
                        // (A new game is not in fixed steps: `stepMode(null)` first.)
                        (self.ticks, self.paced, self.step, self.hold) = (None, false, None, true);
                        // (And it opens with its own camera, as in a new page: a pose held from the game before
                        // streams that game's part of town in first, which the simulation keeps in full detail
                        // meanwhile, and the run after it starts from another town.)
                        self.view = flags_view(&self.flags);
                        self.held = self.page;
                        renderer.gate.scene_changed();
                    }
                    Err(why) => self.answer(id, Err(why)),
                }
            }
            Fetched::Scene => {
                if let Some(m) = &mut self.measure {
                    m.scene(text.and_then(|text| tick_of(&text)));
                }
            }
        }
    }

    /// One hook's call: its answer now, or None (answered when its frames are drawn or its fetch is in).
    fn hook(
        &mut self,
        renderer: &mut Renderer,
        id: u32,
        name: &str,
        args: &[Value],
    ) -> Option<Result<Option<Value>, String>> {
        let arg = args.first().cloned().unwrap_or(Value::Null);
        let value = match name {
            "__bench.pose" => {
                self.view = pose_view(&arg, self.view["hold"].as_bool().unwrap_or(true));
                self.held = true;
                renderer.gate.scene_changed();
                None
            }
            "__bench.hour" => {
                self.hour = arg.as_f64();
                renderer.gate.scene_changed();
                self.after_frames(renderer, id, 1, SETTLE_LIMIT_MS, None, None);
                return None;
            }
            "__bench.freeze" => {
                self.set_frozen(renderer, arg.as_bool() == Some(true));
                None
            }
            "__bench.settle" => {
                let limit = arg
                    .get("limitMs")
                    .and_then(Value::as_f64)
                    .unwrap_or(SETTLE_LIMIT_MS);
                // (The three frames the TS bench ends `settle` with, once the street is streamed in and nothing builds.)
                self.after_frames(renderer, id, SETTLE, limit, None, None);
                return None;
            }
            "__bench.counts" => {
                let frames = arg.as_f64().unwrap_or(0.0).max(1.0) as u32;
                self.waits.push(Wait::Counts {
                    id,
                    left: frames,
                    draws: Vec::with_capacity(frames as usize),
                });
                return None;
            }
            "__bench.walls" => {
                self.view["walls"] = arg;
                renderer.gate.scene_changed();
                None
            }
            "__bench.view" => Some(self.view.clone()),
            "__bench.release" => {
                self.held = false;
                None
            }
            "__bench.reset" => {
                self.view = flags_view(&self.flags);
                self.held = self.page;
                let frozen = self.flags.diag.contains(&"freeze");
                self.set_frozen(renderer, frozen);
                self.hour = self.flags.hour;
                renderer.gate.scene_changed();
                self.after_frames(renderer, id, 1, SETTLE_LIMIT_MS, None, None);
                return None;
            }
            "__bench.idle" => {
                self.idle = arg.as_bool() == Some(true);
                if !self.idle {
                    renderer.gate.scene_changed();
                }
                None
            }
            "__bench.load" => {
                let Some(state) = arg.as_str() else {
                    return Some(Err("__bench.load: a state's JSON or name".into()));
                };
                let settle = args
                    .get(1)
                    .and_then(|o| o.get("settle"))
                    .and_then(Value::as_bool)
                    != Some(false);
                let t0 = worker::now();
                self.fetch(Fetched::Load { id, t0, settle }, state);
                return None;
            }
            "__bench.step" => {
                self.ticks = arg.as_f64();
                self.hold &= self.ticks.is_some();
                // (`benchTime.ts` `step`: the game at normal speed first unless `speed` says, the clocks from 0.)
                if self.ticks.is_some() {
                    self.speed = Some(args.get(1).and_then(Value::as_f64).unwrap_or(1.0));
                }
                if self.ticks.is_none() {
                    restart_dice(false);
                }
                None
            }
            "__bench.run" => {
                let frames = arg.as_f64().unwrap_or(0.0).max(1.0) as u32;
                let options = args.get(1).cloned().unwrap_or(Value::Null);
                let pose = options.get("pose").filter(|p| p.is_object());
                if let Some(pose) = pose {
                    // (`benchTime.ts` `poseOf`: over the home or the town's centre, from the game's opening angle and
                    // tilt.)
                    let mut pose = pose.clone();
                    if let Some(over) = pose.get("over").cloned() {
                        pose["townCentre"] = json!(over == "centre");
                        if pose["beta"].is_null() {
                            pose["beta"] = json!(DEFAULT_ORBIT.beta);
                        }
                    }
                    self.view = pose_view(&pose, true);
                    self.held = true;
                    renderer.gate.scene_changed();
                }
                let settle =
                    pose.is_some() || options.get("settle").and_then(Value::as_bool) == Some(true);
                self.ticks = Some(options.get("ticks").and_then(Value::as_f64).unwrap_or(1.0));
                let (now, was_frozen) = (worker::now(), self.frozen);
                let speed = options.get("speed").and_then(Value::as_f64).unwrap_or(1.0);
                if settle {
                    // (The clock held while it settles.)
                    renderer.set_frozen(true);
                } else {
                    self.speed = Some(speed);
                    restart_dice(true);
                    for w in &self.waited {
                        w.set(0.0);
                    }
                }
                self.waits.push(Wait::Run(Box::new(Run {
                    id,
                    frames,
                    settling: settle,
                    settle_frames: 0,
                    steady_from: now,
                    steady: 0,
                    last: -2.0,
                    was_frozen,
                    t0: now,
                    draws: Vec::with_capacity(frames as usize),
                    views: Default::default(),
                    cpu: 0.0,
                    sun: Vec::with_capacity(frames as usize),
                    held: Vec::new(),
                    holding: None,
                    gave_up: false,
                    speed,
                    from: f64::NAN,
                    tick: 0.0,
                    ran: 0.0,
                })));
                return None;
            }
            "__bench.state" => match &self.state {
                // (The state as loaded: nothing plays it on yet, G-01.)
                Some(state) => Some(Value::String(state.clone())),
                None => return Some(Err("No game is being played.".into())),
            },
            "__bench.input" => {
                let report = self.input_report();
                if arg.as_bool() == Some(true) {
                    self.input = InputProbe {
                        on: true,
                        ..InputProbe::default()
                    };
                } else {
                    self.input.on = false;
                }
                Some(report)
            }
            "__bench.draws" => {
                // (Answered once the lot's census is back from the GPU: `census_start`, `after`.)
                self.census_asked.push(id);
                renderer.gate.scene_changed();
                return None;
            }
            "__gameStats" | "__osw.stats" => {
                let mut stats = report::render_stats(renderer);
                // (Allocations a drawn frame made, the client thread's: the counting allocator, D-02.)
                stats["frameAllocs"] = json!({ "mean": self.allocs.0, "most": self.allocs.1, "frames": self.allocs.2 });
                stats["gpuPasses"] = report::gpu_passes(renderer);
                // (Frames drawn and render bundles recorded so far: how often a view's bundles are made again.)
                stats["framesDrawn"] = json!(renderer.stats.frames);
                stats["bundlesRecorded"] = json!(renderer.stats.bundles);
                // (The sim worker's memory comes with its reports, A-03.)
                stats["simMemoryBytes"] = Value::Null;
                // The session's cost rules, each with its count (G-10).
                stats["session"] = self.session.take().unwrap_or(Value::Null);
                Some(stats)
            }
            "__memCensus" => {
                let mut census = report::census(renderer, wasm_bytes());
                census["alloc"] = crate::hooks::spans::alloc_json();
                Some(census)
            }
            "__perfReport" => {
                // (The job workers' spans, A-04, with the client's own, D-02: `hooks::spans`.)
                let jobs =
                    client_web::jobs::spans()
                        .into_iter()
                        .map(|s| crate::hooks::spans::Span {
                            name: s.name,
                            start: s.start,
                            ms: s.ms,
                            detail: Some(s.detail),
                        });
                let (entries, slowest) = crate::hooks::spans::report(worker::time_origin(), jobs);
                Some(
                    json!({ "entries": entries, "longTasks": self.long_tasks, "droppedFrames": self.dropped, "slowest": slowest }),
                )
            }
            "__camera" => {
                if let Some(pose) = arg.as_object() {
                    for key in ["alpha", "beta", "radius", "target"] {
                        if let Some(value) = pose.get(key) {
                            self.camera[key] = value.clone();
                        }
                    }
                    if let Some(y) = pose.get("y") {
                        self.camera["target"][1] = y.clone();
                    }
                    renderer.gate.scene_changed();
                }
                Some(self.camera.clone())
            }
            _ => return Some(Err(format!("{name}: no such hook in this build"))),
        };
        Some(Ok(value))
    }

    /// Frames over 50 ms in the ten seconds before `now` (the frame callbacks' clock), and the longest (`__threads`).
    pub fn long_tasks_recent(&self, now: f64) -> (usize, f64) {
        let recent = self
            .long_tasks
            .iter()
            .filter(|t| t["start"].as_f64().is_some_and(|s| s >= now - 10_000.0));
        recent.fold((0, 0.0), |(n, most), t| {
            (n + 1, f64::max(most, t["ms"].as_f64().unwrap_or(0.0)))
        })
    }

    /// The input probe's times so far.
    fn input_report(&self) -> Value {
        let done = self
            .input
            .done
            .lock()
            .map(|d| d.clone())
            .unwrap_or_default();
        json!({ "on": self.input.on, "moves": self.input.acted.len(), "toFrame": report::stats(&self.input.acted),
            "toGpuDone": report::stats(&done) })
    }

    /// The state a `load` brought, to start as Continue starts a save.
    pub fn take_start(&mut self) -> Option<String> {
        self.start.take()
    }

    /// The game a `load` started is up (its first picture shown, the loading screen gone): `upMs`, then its
    /// settling (`settledMs`: what it streams in and builds come, three frames drawn).
    pub fn up(&mut self, renderer: &mut Renderer) {
        for (id, t0, settle, tick) in std::mem::take(&mut self.ups) {
            let up = worker::now() - t0;
            let loaded = json!({ "tick": tick, "upMs": up, "settledMs": up });
            if settle {
                self.after_frames(
                    renderer,
                    id,
                    SETTLE,
                    SETTLE_LIMIT_MS,
                    Some(loaded),
                    Some(t0),
                );
            } else {
                self.answer(id, Ok(Some(loaded)));
            }
        }
    }

    /// Fixed-step playback's share of a frame at `now`, before the game's (`GameSession.stepMode`, `step`): the
    /// simulation paced while stepping (`step(ticks)`, `run`); in a run's counted frames, each frame's ticks asked
    /// for first and the frame drawn once they ran, at the clock their time gives (from a second past the frames
    /// before: whatever they held back by its rate is due).
    pub fn step_frame(
        &mut self,
        bridge: Option<&SimBridge>,
        wake: &Rc<dyn Fn()>,
        now: f64,
    ) -> Step {
        let Some(bridge) = bridge else {
            return Step::Free;
        };
        // (Once the game runs: a bridge paced before its first snapshot would read them by the clock.)
        let paced = self.ticks.is_some() || self.hold;
        if paced != self.paced && bridge.status() == client_game::bridge::Status::Running {
            self.paced = paced;
            bridge.pace(self.paced);
            // (No super speed in quiet hours meanwhile: it would run the steps' ticks by the wall clock.)
            // shortcut: not set back after `step(null)`; a new game (`load`) takes the setting again.
            if self.paced {
                bridge.send(client_base::protocol_command::Command::SetAutoFast { enabled: false });
            }
        }
        let ticks = self.ticks.unwrap_or(1.0);
        let Some(run) = self.waits.iter_mut().find_map(|w| match w {
            Wait::Run(run) if !run.settling => Some(&mut **run),
            _ => None,
        }) else {
            return Step::Free;
        };
        if run.from.is_nan() {
            // (On a whole second: the renderer's budgeted jobs keep slots on phases of the clock (`budget.rs`), so a
            // run's frames meet them alike whenever it starts.)
            run.from = (now / 1000.0).ceil() * 1000.0 + 1000.0;
        }
        let tps = bridge.ready(|r| r.layout.ticks_per_second).unwrap_or(60.0);
        match &self.step {
            // What the frames before started and has not landed (a build, the street planned in slices of the
            // thread's time, a resident's look from a job) is waited for with the clock held, as the TS's run waits
            // for its template builds: the next frame then draws it whenever the machine got it done.
            None if self.working != 0
                && !run.gave_up
                && run
                    .holding
                    .is_none_or(|(since, _)| worker::now() - since < HOLD_LIMIT_MS) =>
            {
                run.holding.get_or_insert_with(|| (worker::now(), 0)).1 |= self.working;
                Step::Hold(run.from + (run.tick * 1000.0 / tps).floor())
            }
            None => {
                if let Some((since, what)) = run.holding.take() {
                    let frame = run.draws.len() as f64;
                    run.held
                        .push([frame, f64::from(what), worker::now() - since]);
                    // (Work that never ends is not waited for again: the run goes on as the machine has it.)
                    run.gave_up = self.working != 0;
                }
                // (Its frame is drawn as soon as the ticks have run: off the refresh, which would hold a run to the
                // screen's rate.)
                let (got, answer, woken) = (
                    Rc::new(Cell::new(None)),
                    bridge.advance(ticks),
                    self.direct.clone().unwrap_or_else(|| wake.clone()),
                );
                let (into, waited, asked) = (got.clone(), self.waited[0].clone(), worker::now());
                wasm_bindgen_futures::spawn_local(async move {
                    into.set(Some(answer.await.unwrap_or(0.0)));
                    waited.set(waited.get() + worker::now() - asked);
                    woken();
                });
                self.step = Some(got);
                Step::Wait
            }
            Some(got) if got.get().is_none() => Step::Wait,
            Some(_) if self.gpu_busy.get() => Step::Wait,
            Some(_) => Step::At(run.from + ((run.tick + ticks) * 1000.0 / tps).floor()),
        }
    }

    /// The lot's census, asked for by `__bench.draws`, is on its way back.
    pub fn census_start(
        &mut self,
        reads: Vec<client_render::gpu::Readback>,
        commands: Vec<[u32; 7]>,
    ) {
        let ids = std::mem::take(&mut self.census_asked);
        self.census = Some(Census {
            ids,
            reads,
            commands,
        });
    }

    /// The pose the bench holds (None: the player's camera), for the camera's package.
    pub fn view(&self) -> Option<&Value> {
        self.held.then_some(&self.view)
    }

    /// The hour the light is held at (None: the game's clock), for the light's package.
    pub fn hour(&self) -> Option<f64> {
        self.hour
    }

    /// Fixed-step playback's ticks a frame (None: real time), for the game layer.
    pub fn ticks(&self) -> Option<f64> {
        self.ticks
    }
}

/// `__bench.draws`: the lot's draw commands (`Lot::census`) and the indirect arguments on their way back.
struct Census {
    ids: Vec<u32>,
    reads: Vec<client_render::gpu::Readback>,
    commands: Vec<[u32; 7]>,
}

impl Census {
    /// Once the arguments are back: a row a (core, view, phase, kind) with the commands issued, those the cull left
    /// something to draw (`live`), the instances they draw and the regions they come from; and of both counts those
    /// of regions drawn whole (`whole`), and those whose bounds are only near the view (`near`) or have left it
    /// since the bundle was recorded (`gone`): [issued, live] each.
    fn take(&self) -> Option<Value> {
        let words: Vec<Vec<u32>> = self
            .reads
            .iter()
            .map(|r| Some(r.take()?.0))
            .collect::<Option<_>>()?;
        type Row = (
            u32,
            u32,
            u64,
            std::collections::BTreeSet<u32>,
            [[u32; 2]; 4],
        );
        let mut rows: std::collections::BTreeMap<[u32; 4], Row> = std::collections::BTreeMap::new();
        for &[core, view, phase, pipeline, region, row, why] in &self.commands {
            let instances = words
                .get(core as usize)
                .and_then(|w| w.get(row as usize * 5 + 1))
                .copied()
                .unwrap_or(0);
            let e = rows.entry([core, view, phase, pipeline]).or_default();
            e.0 += 1;
            e.1 += u32::from(instances > 0);
            e.2 += u64::from(instances);
            e.3.insert(region);
            e.4[why as usize % 4][0] += 1;
            e.4[why as usize % 4][1] += u32::from(instances > 0);
        }
        let rows: Vec<Value> = rows
            .into_iter()
            .map(|([core, view, phase, pipeline], (issued, live, instances, regions, why))| {
                let (view, kind) = client_render::lot::Lot::census_names(view, pipeline);
                json!({ "core": if core == 0 { "lot" } else { "side" }, "view": view, "phase": phase, "kind": kind,
                    "issued": issued, "live": live, "instances": instances, "regions": regions.len(),
                    "whole": why[0], "near": why[2], "gone": why[3] })
            })
            .collect();
        Some(json!({ "rows": rows }))
    }
}

/// A `load` answer with `settledMs` taken now.
fn settled(value: Option<Value>, since: Option<f64>, end: f64) -> Option<Value> {
    match (value, since) {
        (Some(mut loaded), Some(t0)) => {
            loaded["settledMs"] = json!(end - t0);
            Some(loaded)
        }
        (value, _) => value,
    }
}

/// A game state's tick (and that it is one).
fn tick_of(text: &str) -> Result<f64, String> {
    #[derive(serde::Deserialize)]
    struct Head {
        #[serde(default)]
        tick: f64,
    }
    serde_json::from_str::<Head>(text)
        .map(|h| h.tick)
        .map_err(|e| format!("not a game state: {e}"))
}

fn keep(list: &mut Vec<Value>, entry: Value) {
    if list.len() >= KEPT {
        list.remove(0);
    }
    list.push(entry);
}

/// The client's wasm memory, bytes.
fn wasm_bytes() -> f64 {
    use wasm_bindgen::JsCast;
    wasm_bindgen::memory()
        .dyn_into::<js_sys::WebAssembly::Memory>()
        .map(|m| {
            f64::from(
                m.buffer()
                    .unchecked_into::<js_sys::ArrayBuffer>()
                    .byte_length(),
            )
        })
        .unwrap_or(0.0)
}

/// `BenchCounts` over the frames' draws (shadow, mirror and triangle counts are 0 until their passes count them).
fn counts_of(draws: &[f64]) -> Value {
    let n = draws.len().max(1) as f64;
    let sum: f64 = draws.iter().sum();
    let mut sorted = draws.to_vec();
    sorted.sort_by(f64::total_cmp);
    let of = |draws: f64| {
        json!({ "draws": draws, "shadowDraws": 0, "mirrorDraws": 0, "triangles": 0, "shadowTriangles": 0,
            "mirrorTriangles": 0 })
    };
    json!({
        "frames": draws.len(),
        "sum": of(sum),
        "mean": of(sum / n),
        "medianDraws": sorted.get(sorted.len() / 2).copied().unwrap_or(0.0),
        "sun": { "whole": 0, "moving": 0, "why": {}, "by": {} },
    })
}

/// `StepRun & { settleFrames }` of a finished run.
fn run_of(run: &Run, end: f64, waited: [f64; 2]) -> Value {
    let draws = &run.draws;
    let zeros = vec![0.0; draws.len()];
    let [shadow, lamp, pre, mirror] = &run.views;
    // The frames in which the sun's picture of the still casters was drawn again, and why.
    let name = |s: u8| client_render::policy::sun::Still::ALL[usize::from(s - 2).min(7)].name();
    let whole: Vec<(usize, u8)> = run
        .sun
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, s)| *s >= 2)
        .collect();
    let still: Vec<Value> = whole
        .iter()
        .map(|(f, s)| json!({ "frame": f, "why": [name(*s)] }))
        .collect();
    let moving = run.sun.iter().filter(|s| **s == 1).count();
    let mut why = serde_json::Map::new();
    for (_, s) in &whole {
        let n = why.entry(name(*s)).or_insert(json!(0));
        *n = json!(n.as_u64().unwrap_or(0) + 1);
    }
    json!({
        "frames": draws.len(),
        "ticks": run.ran,
        "ms": end - run.t0,
        // (Where the run's time went: the client thread's frames, and its waits for the simulation's ticks and for
        // the GPU, which overlap.)
        "split": { "cpuMs": run.cpu, "simWaitMs": waited[0], "gpuWaitMs": waited[1] },
        "draws": draws, "shadowDraws": shadow, "mirrorDraws": mirror, "lampDraws": lamp, "preDraws": pre,
        "triangles": zeros,
        "sunStill": still, "sunShadows": { "whole": whole.len(), "moving": moving, "why": why, "by": {} },
        // (Frames the run held its clock before: [frame, what was not done (`LotView::working`), ms].)
        "held": run.held,
        "drawsMean": draws.iter().sum::<f64>() / draws.len().max(1) as f64,
        "drawsMin": draws.iter().copied().fold(f64::INFINITY, f64::min),
        "drawsMax": draws.iter().copied().fold(f64::NEG_INFINITY, f64::max),
        "hash": report::fingerprint(&[draws, shadow, &zeros]),
        "building": ["", ""],
        // (The frames that held for a build past the limit, and were drawn without it.)
        "lateBuilds": run.held.iter().filter(|h| h[2] >= HOLD_LIMIT_MS).map(|h| h[0]).collect::<Vec<_>>(),
        "settleFrames": run.settle_frames,
    })
}

/// A state's JSON: as given (`{…}`), from the dev server's `debug-states/`, or `bench/<name>.json(.gz)` (gunzipped
/// here when the server sent it as a file). What is not JSON is not the file (a dev server answers a missing one
/// with its page).
async fn state_text(origin: &str, state: &str) -> Result<String, String> {
    use client_web::fetch;
    let json = |text: String| text.trim_start().starts_with('{').then_some(text);
    if let Some(text) = json(state.to_string()) {
        return Ok(text);
    }
    if let Some(text) = fetch::fetch_text(&format!("{origin}/__debug/states/{state}"))
        .await
        .ok()
        .and_then(json)
    {
        return Ok(text);
    }
    let base = format!("{origin}/bench/{state}.json");
    if let Ok(bytes) = fetch::fetch_bytes(&format!("{base}.gz")).await {
        let bytes = if bytes.starts_with(&[0x1f, 0x8b]) {
            fetch::gunzip(&bytes)
                .await
                .map_err(|e| format!("{state}: {e:?}"))?
        } else {
            bytes
        };
        if let Some(text) = String::from_utf8(bytes).ok().and_then(json) {
            return Ok(text);
        }
    }
    fetch::fetch_text(&base)
        .await
        .ok()
        .and_then(json)
        .ok_or_else(|| format!("No game state \"{state}\" (debug-states/ or public/bench/)"))
}
