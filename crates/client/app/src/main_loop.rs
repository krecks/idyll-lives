//! The client's loop, the same in the client worker and on the main thread: events come from a
//! queue (the channel to the shell) and the canvas from a handle, so the thread is a start-up choice.
//!
//! A message wakes the loop: it asks for one frame, the frame acts on the events since the last one, and asks for
//! another only while something moves. With nothing to do it asks for no frame (no wake-ups while paused).
//!
//! The renderer (`client_render::frame::Renderer`) comes once the device is made, which starts with the loop; its
//! hold gate decides whether a frame draws and whether another is asked for. A lost device is fatal like a panic.

use client_render::device::{Gpu, Hooks, wgpu};
use client_render::frame::{Diag, Frame, Renderer};
use client_render::pipelines;
use client_web::events::{Held, Input, Queue};
use client_web::worker::{self, Canvas, FromShell, Link, Start, ToClient, ToShell};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use wasm_bindgen::prelude::*;

#[cfg(feature = "bench")]
mod land_hook;
#[cfg(feature = "bench")]
pub(crate) use land_hook::NAMES as LAND_HOOKS;
mod lot_view;
mod setup;
mod shell_ui;
pub(crate) mod sound;

/// The keys whose default the shell prevents until the game pushes its own set: pause, the
/// residents' Tab, the debug keys, the storeys, undo and redo.
const GAME_KEYS: [&str; 8] = [
    " ", "Tab", "F3", "F8", "PageUp", "PageDown", "Ctrl+z", "Ctrl+y",
];

/// Drawn frames whose GPU work may be queued at once, for frames `frame_ms` apart. Without vsync Chrome stops pacing
/// the main thread's frames: a client faster than the GPU ran ~25 frames ahead and then blocked for up to 400 ms in a
/// full queue. Past this the loop sleeps until the oldest is done; the queue's "work done" then calls the
/// frame at once. Slow frames get 4 (more stalls the GPU process's swap: 783 m High interval p99 19 ms at 4, 26 at 5,
/// 35 at 8); cheap ones up to 32, as the work-done round trip needs more of them to keep the GPU busy
/// (Medium orbit 234 fps at 4, 319 at 16, 334 at 32). The square fits both ends.
fn max_in_flight(frame_ms: f64) -> u32 {
    (300.0 / (frame_ms * frame_ms)).clamp(4.0, 32.0) as u32
}

/// The queue's "work done" for what is submitted so far, as something to await (its callback must be `Send`, which
/// nothing of the client's loop is).
pub(crate) fn work_done(queue: &wgpu::Queue) -> impl std::future::Future<Output = ()> + use<> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::task::{Poll, Waker};
    #[derive(Default)]
    struct Done {
        done: AtomicBool,
        waker: Mutex<Option<Waker>>,
    }
    let done = Arc::new(Done::default());
    let told = done.clone();
    queue.on_submitted_work_done(move || {
        told.done.store(true, Ordering::Release);
        if let Some(waker) = told.waker.lock().ok().and_then(|mut w| w.take()) {
            waker.wake();
        }
    });
    std::future::poll_fn(move |cx| {
        if let Ok(mut waker) = done.waker.lock() {
            *waker = Some(cx.waker().clone());
        }
        if done.done.load(Ordering::Acquire) {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
}

/// The canvas as the page shows it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Size {
    /// CSS pixels (pointer places are in these).
    pub width: f64,
    pub height: f64,
    /// Device pixels: the canvas' own size.
    pub device_width: u32,
    pub device_height: u32,
    pub pixel_ratio: f64,
}

/// The client's state between frames: what the shell sent, and what is held down.
pub struct Client {
    pub link: Link,
    pub canvas: Canvas,
    /// The port to the sim worker.
    pub sim: web_sys::MessagePort,
    /// The site's hashed files by plain name, as absolute URLs.
    pub files: js_sys::Object,
    /// The page's URL.
    pub url: String,
    /// In the client worker (not on the main thread).
    pub worker: bool,
    /// `localStorage` (kept up with other tabs' writes, written through the shell) and the game's keys in it: the
    /// settings, the saved houses, the tag filters.
    pub prefs: client_game::persist::Prefs,
    /// The save slots (IndexedDB).
    pub saves: client_game::persist::Saves,
    pub reduced_motion: bool,
    /// The page has had a gesture: sound may start. (Told by the shell: at once on a page that had one already.)
    pub activated: bool,
    /// A frame asked for (the sound's jobs finishing wake the loop).
    pub wake: Option<Rc<dyn Fn()>>,
    /// The client's frame at once, off the refresh (the loop's frame callback without `requestAnimationFrame`).
    pub direct: Option<Rc<dyn Fn()>>,
    /// Drawn frames the GPU has not done yet, and whether the loop sleeps until one is (`max_in_flight`).
    in_flight: Rc<Cell<u32>>,
    behind: Rc<Cell<bool>>,
    /// The time between drawn frames (ms, over the last quarter second or more), and the frames drawn since when.
    frame_ms: f64,
    drawn: (u32, f64),
    pub visible: bool,
    pub focused: bool,
    pub size: Size,
    pub held: Held,
    queue: Queue,
    /// The renderer, once its device is made.
    pub renderer: Option<Renderer>,
    /// The session's pipelines, made in the background from the device's start.
    pub pipelines: Option<(pipelines::Layouts, pipelines::Set)>,
    /// The lot view: the village save's home lot on the bench's and the dev pages; on the game's page the
    /// save the menu opened.
    lot: Option<lot_view::LotView>,
    /// The shell's screens: the menu, loading, pause, Load game, Settings, on the game's page.
    shell: Option<shell_ui::ShellUi>,
    /// The bench's hooks (`window.__bench`...).
    #[cfg(feature = "bench")]
    bench: crate::bench::Bench,
    /// A dev page's labels and buttons over its scene (`dev::labels`), once their font and pipelines are in.
    #[cfg(feature = "dev")]
    dev_words: Option<crate::dev::labels::Overlay>,
}

/// The game's `localStorage` keys from the shell's snapshot; a bench page's settings changes are its own.
fn prefs(start: &Start) -> client_game::persist::Prefs {
    let local = client_web::storage::Local::new(start.storage.clone(), Some(start.link.clone()));
    #[allow(unused_mut)]
    let mut prefs = client_game::persist::Prefs::new(local);
    #[cfg(feature = "bench")]
    if client_logic::bench_flags::bench(start.url.split_once('?').map_or("", |(_, q)| q)).is_some()
    {
        prefs.page_only();
    }
    prefs
}

impl Client {
    fn new(start: Start) -> Client {
        let prefs = prefs(&start);
        // The ML worker's files and the device reports, for the voices.
        lot_view::set_voice_site(lot_view::VoiceSite {
            worker: worker::get(&start.files, "ml-worker.js")
                .as_string()
                .unwrap_or_default(),
            module: worker::get(&start.files, "client-ml.wasm")
                .as_string()
                .unwrap_or_default(),
            reports: prefs.local.get(client_ml::devices::KEY).map(String::from),
        });
        // (Every page with the site's files, the shell's or a bench's: a big world's land is made off this thread.)
        if let Some(script) = worker::get(&start.files, "job-worker.js").as_string() {
            lot_view::land_jobs(&script);
        }
        Client {
            #[cfg(feature = "bench")]
            bench: crate::bench::Bench::new(&start.link, &start.url),
            #[cfg(feature = "dev")]
            dev_words: None,
            prefs,
            saves: client_game::persist::Saves::new(Some(start.link.clone())),
            link: start.link,
            canvas: start.canvas,
            sim: start.sim,
            files: start.files,
            url: start.url,
            worker: !worker::on_main(),
            reduced_motion: start.reduced_motion,
            activated: false,
            wake: None,
            direct: None,
            in_flight: Rc::default(),
            behind: Rc::default(),
            frame_ms: 1000.0 / 60.0,
            drawn: (0, 0.0),
            visible: true,
            focused: true,
            size: Size::default(),
            held: Held::default(),
            queue: Queue::default(),
            renderer: None,
            pipelines: None,
            lot: None,
            shell: None,
        }
    }

    /// A message from the shell: input waits for the frame, state is taken at once (a hidden page has no frames).
    fn hear(&mut self, data: &JsValue) {
        match FromShell::from_js(data) {
            Some(FromShell::Input(event)) => self.queue.push(event),
            Some(FromShell::State(state)) => {
                if self.prefs.heard(&state).is_some() {
                    return;
                }
                match state {
                    ToClient::ReducedMotion(on) => self.reduced_motion = on,
                    ToClient::Activated => self.activated = true,
                    // (The shell's audio context is up: the mixer's ring and stage, and the sounds' job worker.)
                    ToClient::Sound { ring, stage, rate } => {
                        if let Some(wake) = self.wake.clone() {
                            sound::connect(&ring, &stage, rate, &self.files, wake);
                        }
                    }
                    // (The interface's ARIA mirror: the shell's screens'.)
                    ToClient::Aria(event) => {
                        if let Some(shell) = &mut self.shell {
                            shell.hear(&event);
                        }
                    }
                    ToClient::File { id, name, bytes } => {
                        if let Some(shell) = &mut self.shell {
                            shell.file(id, &name, &bytes);
                        }
                    }
                    ToClient::Clipboard { .. } => {}
                    // (The dev play log's last lines go as the page is left.)
                    ToClient::PageHide => {
                        #[cfg(feature = "dev")]
                        crate::debug::devlog::leave();
                    }
                    // (Taken by `prefs`.)
                    ToClient::Storage { .. } | ToClient::StorageRefused { .. } => {}
                    // (The session's hooks are the lot view's; the rest the bench's, with the session's counts.)
                    #[cfg(feature = "bench")]
                    ToClient::Hook { id, name, args } => {
                        if self.debug_hook(id, &name) {
                            return;
                        }
                        // (`__land`: New game's step 1 while its steps are up, else the game's Land tab.)
                        if name.starts_with("__land.") {
                            let a: Vec<serde_json::Value> =
                                serde_json::from_str(&args).unwrap_or_default();
                            let answered = self
                                .shell
                                .as_mut()
                                .is_some_and(|s| s.land_hook(id, &name, &a))
                                || self
                                    .lot
                                    .as_mut()
                                    .is_some_and(|l| l.land_hook(id, &name, &a));
                            if !answered {
                                land_hook::answer(
                                    &self.link,
                                    id,
                                    Err("no land to shape here".into()),
                                );
                            }
                            return;
                        }
                        let lot = self.lot.as_mut();
                        if !lot.is_some_and(|l| l.hook(id, &name, &args)) {
                            if name == "__gameStats" || name == "__osw.stats" {
                                self.bench.session =
                                    self.lot.as_ref().and_then(lot_view::LotView::session_stats);
                                self.bench.sim_memory = self
                                    .lot
                                    .as_ref()
                                    .and_then(|l| l.with_bridge(|b| b.thread_stats()))
                                    .flatten()
                                    .map(|s| s.memory_bytes);
                                // (The HUD's cost rules beside the session's.)
                                if let (Some(shell), Some(stats)) =
                                    (&self.shell, &mut self.bench.session)
                                {
                                    stats["hud"] = shell.hud_stats();
                                }
                            }
                            self.bench.call(id, name, &args);
                        }
                    }
                    #[cfg(not(feature = "bench"))]
                    ToClient::Hook { .. } => {}
                }
            }
            None => {}
        }
    }

    /// The hooks answered off the frame: `__threads()` (what each thread does) and `__llmBench()` (the model's
    /// device test over the game's services, `lot_view/llm_try.rs`). Whether `name` was one of them.
    #[cfg(feature = "bench")]
    fn debug_hook(&mut self, id: u32, name: &str) -> bool {
        let answer = move |link: &Link, r: Result<serde_json::Value, String>| {
            let (ok, json) = match r {
                Ok(v) => (true, v.to_string()),
                Err(e) => (false, e),
            };
            link.to_shell(&ToShell::Answer { id, ok, json });
        };
        match name {
            "__threads" => {
                let (cpu_ms, fps) = self.renderer.as_ref().map_or((0.0, 0.0), |r| {
                    let s = r.stats();
                    (s.cpu_ms, s.fps)
                });
                let sim = self
                    .lot
                    .as_ref()
                    .and_then(|l| l.with_bridge(|b| b.thread_stats()))
                    .flatten();
                let (voice, llm) = lot_view::voice_threads(worker::now() - worker::time_origin());
                let client = crate::debug::threads::Client {
                    cores: crate::debug::navigator().1,
                    isolated: worker::isolated(),
                    cpu_ms,
                    fps,
                    long_tasks: Some(
                        self.bench
                            .long_tasks_recent(worker::now() - worker::time_origin()),
                    ),
                    memory: crate::debug::threads::memory(),
                };
                let mut sim = sim.and_then(|s| serde_json::to_value(s).ok());
                let [ms, most, bytes] = client_game::bridge::take_decode();
                if let Some(s) = &mut sim {
                    s["clientDecodeMs"] = ms.into();
                    s["clientDecodeMaxMs"] = most.into();
                    s["clientDecodeBytes"] = bytes.into();
                }
                answer(
                    &self.link,
                    Ok(crate::debug::threads::json(&client, sim, voice, llm)),
                );
                true
            }
            #[cfg(target_arch = "wasm32")]
            "__llmBench" => {
                let (link, settings, page) = (
                    self.link.clone(),
                    self.prefs.settings.clone(),
                    self.url.clone(),
                );
                let Some(wake) = self.wake.clone() else {
                    return false;
                };
                wasm_bindgen_futures::spawn_local(async move {
                    let r = lot_view::llm_bench(settings, page, link.clone(), wake).await;
                    answer(&link, r);
                });
                true
            }
            _ => false,
        }
    }

    /// A frame at `now` (milliseconds on the frame callback's clock): the events since the last one acted on.
    /// Whether another frame is wanted without waiting for a message.
    fn frame(&mut self, now: f64) -> bool {
        if self.in_flight.get() >= max_in_flight(self.frame_ms) {
            self.behind.set(true);
            return false;
        }
        let start = worker::now();
        #[cfg(feature = "bench")]
        if crate::hooks::FAIL_FRAMES.get() {
            panic!("a frame failed on purpose (__crash)");
        }
        for event in self.queue.drain() {
            self.held.take(&event);
            match event {
                Input::Resize {
                    width,
                    height,
                    device_width,
                    device_height,
                    pixel_ratio,
                } => {
                    self.size = Size {
                        width,
                        height,
                        device_width,
                        device_height,
                        pixel_ratio,
                    };
                    crate::debug::report::standing(
                        "screen",
                        serde_json::json!([width, height, pixel_ratio]),
                    );
                    // (The canvas stays at native pixels; the renderer draws the scene at the resolution setting.)
                    self.canvas
                        .set_size(device_width.max(1), device_height.max(1));
                    if let Some(renderer) = &mut self.renderer {
                        renderer.resize(device_width, device_height);
                    }
                }
                Input::Focus(on) => {
                    self.focused = on;
                    sound::input(&event);
                }
                Input::Visible(on) => {
                    self.visible = on;
                    #[cfg(feature = "dev")]
                    crate::debug::devlog::visibility(on);
                    sound::input(&event);
                    if let (true, Some(renderer)) = (on, &mut self.renderer) {
                        renderer.gate.scene_changed();
                    }
                }
                _ => {}
            }
            // (The shell's screens first: what they take, and all while a menu holds the game, is not the game's.)
            // (The page hidden: the game autosaves as it is left.)
            if let (Input::Visible(false), Some(shell), Some(lot)) =
                (&event, &mut self.shell, &self.lot)
            {
                shell.left(lot);
            }
            let taken = self.shell.as_mut().is_some_and(|shell| shell.event(&event));
            // (A dev page's buttons take the pointer over them.)
            #[cfg(feature = "dev")]
            let taken =
                taken || (self.dev_words.as_mut()).is_some_and(|w| shell_ui::input(w.ui(), &event));
            if let (Some(lot), false) = (&mut self.lot, taken) {
                lot.event(&event);
            }
            #[cfg(feature = "bench")]
            self.bench.event(&event, self.renderer.as_mut());
        }
        let mut more = false;
        // (The game and the interface take their frame here, before the renderer's.)
        let mood = self.shell.as_ref().map_or(
            client_audio::soundtrack::Mood::Silent,
            shell_ui::ShellUi::soundtrack_mood,
        );
        sound::with(|h| h.tick(&self.prefs.settings, mood));
        if let Some(renderer) = &mut self.renderer {
            #[cfg(feature = "bench")]
            let mut draws = self.bench.before(renderer, now);
            // The bench's `load`: its state started as Continue starts a save (the game's page: through its screens).
            #[cfg(feature = "bench")]
            if let (Some(state), Some(wake)) = (self.bench.take_start(), self.wake.clone()) {
                match &mut self.shell {
                    Some(shell) => shell.start_state(now, &mut self.lot, &self.sim, state),
                    None => {
                        let setup = (self.prefs.settings.clone(), self.saves.clone());
                        self.lot = Some(lot_view::LotView::start_with(
                            &self.url,
                            &self.sim,
                            wake,
                            setup,
                            &self.link,
                            Some((client_game::host::Begin::Save(state), None)),
                        ));
                    }
                }
            }
            #[cfg(feature = "bench")]
            if let (Some(speed), Some(lot)) = (self.bench.speed.take(), &mut self.lot) {
                lot.restart_clocks();
                renderer.restart_shown();
                lot.set_speed(speed);
            }
            // Fixed-step playback (`__bench.run`): a counted frame waits for its ticks, then the game and the picture
            // take the clock their time gives.
            #[cfg(feature = "bench")]
            let step = match (&self.lot, &self.wake) {
                (Some(lot), Some(wake)) => lot
                    .with_bridge(|b| self.bench.step_frame(Some(b), wake, now))
                    .unwrap_or(crate::bench::Step::Free),
                _ => crate::bench::Step::Free,
            };
            #[cfg(feature = "bench")]
            let (waiting, game_now) = match step {
                crate::bench::Step::Wait => (true, now),
                crate::bench::Step::At(at) | crate::bench::Step::Hold(at) => (false, at),
                crate::bench::Step::Free => (false, now),
            };
            #[cfg(feature = "bench")]
            {
                // (A held frame is the game's alone: what it was working on goes on, nothing is drawn.)
                draws &= !waiting && !matches!(step, crate::bench::Step::Hold(_));
                renderer.fixed = matches!(step, crate::bench::Step::At(_)).then_some(game_now);
            }
            #[cfg(not(feature = "bench"))]
            let (waiting, game_now) = (false, now);
            // (The client's own part of the frame ends here; the renderer's begins.)
            #[cfg(feature = "bench")]
            let updated = worker::now();
            #[cfg(not(feature = "bench"))]
            let draws = true;
            // The lot's frame: the bench's held pose and hour, if it holds them.
            #[cfg(feature = "bench")]
            let held = (self.bench.view(), self.bench.hour());
            #[cfg(not(feature = "bench"))]
            let held = (None, None);
            // Reduce motion: the system's or the setting (the menus' and bench pages' have the stored one).
            let still = self.reduced_motion || self.prefs.settings.reduced_motion;
            if let Some(lot) = &mut self.lot {
                lot.reduced_motion = still;
            }
            if let Some(shell) = &mut self.shell {
                shell.system_still = self.reduced_motion;
                let had = self.lot.is_some();
                more |= shell.frame(
                    now,
                    &self.size,
                    renderer,
                    &mut self.lot,
                    &self.sim,
                    &mut self.prefs,
                    self.pipelines.as_ref(),
                );
                // (A game opened: the Graphics setting is taken now.)
                if shell.take_opened() {
                    reconfigure(
                        renderer,
                        &mut self.pipelines,
                        &self.url,
                        &self.prefs.settings,
                    );
                }
                // (A game the screens opened came after the canvas' size: it is told it, as its picks and overlays
                // need it.)
                if let (false, Some(lot)) = (had, &mut self.lot) {
                    let s = &self.size;
                    lot.event(&Input::Resize {
                        width: s.width,
                        height: s.height,
                        device_width: s.device_width,
                        device_height: s.device_height,
                        pixel_ratio: s.pixel_ratio,
                    });
                }
            }
            if let (Some(lot), false) = (&mut self.lot, waiting) {
                more |= lot.frame(
                    game_now,
                    renderer,
                    self.pipelines.as_ref(),
                    held,
                    &self.link,
                );
            }
            // A dev page's labels, placed where its camera shows their points (a picture again when they changed).
            #[cfg(feature = "dev")]
            if let (Some(words), Some(lot)) = (&mut self.dev_words, &self.lot)
                && let Some((said, lens)) = lot.dev_words()
            {
                words.set(said.clone());
                let s = &self.size;
                let canvas = client_ui::kit::Canvas {
                    width: s.width as f32,
                    height: s.height as f32,
                    ratio: s.pixel_ratio as f32,
                };
                if words.frame(now, canvas, |p| lens.project(p)) {
                    renderer.gate.scene_changed();
                    more = true;
                }
            }
            // (A button pressed in that frame: the page acts on it in the next.)
            #[cfg(feature = "dev")]
            if let (Some(words), Some(lot)) = (&mut self.dev_words, &mut self.lot)
                && let Some(n) = words.take_pressed()
            {
                lot.dev_press(n);
                renderer.gate.scene_changed();
                more = true;
            }
            // (The game a `load` started is up once its first picture shows and its loading screen is gone.)
            #[cfg(feature = "bench")]
            if self.lot.as_ref().is_some_and(lot_view::LotView::shown)
                && self.shell.as_ref().is_none_or(shell_ui::ShellUi::in_game)
            {
                self.bench.up(renderer);
            }
            #[cfg(feature = "bench")]
            {
                self.bench.busy = self.lot.as_ref().is_some_and(lot_view::LotView::busy);
                self.bench.working = self.lot.as_ref().map_or(0, lot_view::LotView::working);
            }
            let lot = &mut self.lot;
            let shell = &mut self.shell;
            #[cfg(feature = "dev")]
            let dev_words = &mut self.dev_words;
            let (render_width, render_height, _) = renderer.render_size();
            let ratio = self.size.pixel_ratio;
            // (The lot once it is made, with the shell's screens over it, else the screens over the cleared canvas,
            // else the clear.)
            let draw = |frame: &mut Frame| {
                let drawn = match shell.as_mut() {
                    Some(shell) => {
                        let mut top = shell.over((render_width, render_height), ratio);
                        lot.as_mut()
                            .is_some_and(|l| l.draw_top(frame, Some(&mut top)))
                    }
                    #[cfg(feature = "dev")]
                    None if dev_words.is_some() => {
                        let words = dev_words.as_mut().expect("there");
                        let mut top = words.top((render_width, render_height));
                        lot.as_mut()
                            .is_some_and(|l| l.draw_top(frame, Some(&mut top)))
                    }
                    None => lot.as_mut().is_some_and(|l| l.draw(frame)),
                };
                if !drawn {
                    match shell.as_mut() {
                        Some(shell) => shell.draw_alone(frame),
                        None => draw(frame),
                    }
                }
            };
            #[cfg(feature = "dev")]
            let frames = renderer.stats.frames;
            if draws {
                let before = renderer.stats.frames;
                more |= renderer.frame(now, start, draw);
                renderer.fixed = None;
                if renderer.stats.frames != before {
                    if let Some(shell) = &mut self.shell {
                        shell.drawn();
                    }
                    self.in_flight.set(self.in_flight.get() + 1);
                    // (Over a quarter second: a burst of frames after a wait must not raise the cap.)
                    let (count, since) = &mut self.drawn;
                    *count += 1;
                    let at = worker::now();
                    if at - *since >= 250.0 {
                        self.frame_ms = (at - *since) / f64::from(*count);
                        self.drawn = (0, at);
                    }
                    let (in_flight, behind, direct) = (
                        self.in_flight.clone(),
                        self.behind.clone(),
                        self.direct.clone(),
                    );
                    let done = work_done(&renderer.gpu.queue);
                    wasm_bindgen_futures::spawn_local(async move {
                        done.await;
                        in_flight.set(in_flight.get() - 1);
                        // (At once: a refresh asked for now comes up to a display frame later.)
                        if let (true, Some(direct)) = (behind.replace(false), direct) {
                            direct();
                        }
                    });
                }
            }
            // The dev play log: what changed, a stall, a sample of the game every 5 s.
            #[cfg(feature = "dev")]
            {
                let lot = self.lot.as_ref();
                let s = &self.size;
                crate::debug::devlog::frame(
                    now,
                    &crate::debug::devlog::Seen {
                        size: (s.width, s.height, s.pixel_ratio),
                        visible: self.visible,
                        settings: &self.prefs.settings,
                        screen: self.shell.as_ref().map(shell_ui::ShellUi::screen),
                        game: (lot.is_some(), lot.is_some_and(lot_view::LotView::shown)),
                        renderer: Some(renderer),
                        drawn: renderer.stats.frames != frames,
                        game_sample: &|| lot.and_then(lot_view::LotView::devlog_sample),
                        covered: self.shell.as_ref().is_some_and(shell_ui::ShellUi::holds),
                    },
                );
            }
            // (`__bench.draws`: the lot's draw commands, and what the cull of the frame just submitted left of them.)
            #[cfg(feature = "bench")]
            if !self.bench.census_asked.is_empty() {
                let lot = self.lot.as_ref().and_then(|l| l.census(&renderer.gpu));
                let (reads, commands) = lot.unwrap_or_default();
                self.bench.census_start(reads, commands);
            }
            #[cfg(feature = "bench")]
            {
                more |= self.bench.after(renderer, now, start, updated, more);
                // (The next counted frame's ticks asked for at once: the game has read this frame's. A run starting
                // has its speed first.)
                if let (Some(speed), Some(lot)) = (self.bench.speed.take(), &mut self.lot) {
                    lot.restart_clocks();
                    renderer.restart_shown();
                    lot.set_speed(speed);
                }
                if let (Some(lot), Some(wake)) = (&self.lot, &self.wake) {
                    lot.with_bridge(|b| self.bench.step_frame(Some(b), wake, now));
                }
            }
        }
        more
    }
}

/// The Graphics setting taken without a new page (`RESTART_KEYS`: as a game opens, behind its loading screen): the
/// renderer's knobs, and a new pipeline set for another key, made in the background as at the start (the lot is built
/// once it is ready; until then the screens draw with their own). The lot built next makes its targets and buffers
/// with the new knobs.
fn reconfigure(
    renderer: &mut Renderer,
    pipelines: &mut Option<(pipelines::Layouts, pipelines::Set)>,
    url: &str,
    settings: &client_base::settings::Settings,
) {
    let was = renderer.quality.preset;
    if !renderer.set_quality(quality_of(url, settings)) {
        return;
    }
    let key = client_render::post::key(&renderer.gpu, &renderer.quality.settings, renderer.diag);
    let Some((layouts, set)) = pipelines.as_mut().filter(|(_, set)| set.key != key) else {
        return;
    };
    let log: Option<fn(&str)> = renderer
        .diag
        .has("shaders")
        .then_some(|line| web_sys::console::log_1(&line.into()));
    let how = pipelines::How {
        log,
        ..Default::default()
    };
    let (next, fill) = pipelines::Set::start(&renderer.gpu, layouts, key, how);
    let progress = next.progress_cell();
    let now = renderer.gpu.hooks.now;
    let preset = renderer.quality.preset;
    *set = next;
    web_sys::console::log_1(
        &format!("[client] graphics {was:?} -> {preset:?}: a new pipeline set").into(),
    );
    wasm_bindgen_futures::spawn_local(async move {
        let t0 = now();
        fill.await;
        let p = progress();
        web_sys::console::log_1(
            &format!(
                "[client] graphics {preset:?}: {} pipelines, issued in {:.1} ms, first part {:.0} ms, all {:.0} ms ({:.0} ms awaited)",
                p.total,
                p.issue_ms,
                p.first_ms.unwrap_or(f64::NAN),
                p.all_ms.unwrap_or(f64::NAN),
                now() - t0
            )
            .into(),
        );
    });
}

/// The bare frame: the canvas cleared to the day sky's colour, in the pass that will be the present pass (14).
fn draw(frame: &mut Frame) {
    let view = frame.view;
    let _pass = frame.pass(
        "canvas",
        wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.62,
                        g: 0.75,
                        b: 0.88,
                        a: 1.0,
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        },
    );
}

/// The loop's parts, kept for good: the client, the frame callback, and whether a frame is asked for.
struct Loop {
    client: RefCell<Client>,
    frame: OnceCell<js_sys::Function>,
    asked: Cell<bool>,
}

/// A frame asked for, unless one is.
fn wake(looped: &Rc<Loop>) {
    if looped.asked.replace(true) {
        return;
    }
    if let Some(frame) = looped.frame.get() {
        let _ = worker::request_frame(frame);
    }
}

thread_local! {
    /// The channel, for the panic hook, which takes it: without it the client has stopped.
    static LINK: RefCell<Option<Link>> = const { RefCell::new(None) };
}

/// Whether the client panicked. (The module is still there, on the main thread for good: its state was left
/// mid-change, so nothing of it runs again.)
fn stopped() -> bool {
    LINK.with(|kept| kept.borrow().is_none())
}

/// The client stops for good: `why` goes to the shell (the crash screen; it has the game saved). The first is the
/// one reported.
fn fatal(why: &str) {
    LINK.with(|kept| {
        if let Some(link) = kept.borrow_mut().take() {
            crate::debug::log::push("fatal", why);
            #[cfg(feature = "dev")]
            crate::debug::devlog::crash(why);
            link.to_shell(&ToShell::Fatal(
                why.to_string(),
                crate::debug::report::crash_body(why),
            ));
        }
    });
}

/// The device's hooks: a lost device is fatal; an error nothing caught is logged.
const HOOKS: Hooks = Hooks {
    lost: fatal,
    error: |error| web_sys::console::warn_1(&format!("[client] WebGPU: {error}").into()),
    now: worker::now,
};

/// The page draws on the dev pages' stage: the gallery, the residents' sheets, the clips and poses
/// benches (not the previews, which have their own studios).
fn stage_page(query: &str) -> bool {
    query.split(['&', '#']).any(|p| {
        p == "gallery"
            || p.starts_with("gallery=")
            || matches!(p, "dev=characters" | "dev=clips" | "dev=poses")
    })
}

/// The preset's knobs: the Graphics setting, unless the URL names others (`?quality=`, `?shadowrate=`, ...).
fn quality_of(
    url: &str,
    settings: &client_base::settings::Settings,
) -> client_base::quality::RenderQuality {
    let query = url.split_once('?').map_or("", |(_, q)| q);
    let query = query.split_once('#').map_or(query, |(q, _)| q);
    let pairs: Vec<(String, String)> = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (k.to_string(), v.to_string())
        })
        .collect();
    client_base::settings::quality_from_settings(settings, &pairs)
}

/// The device on the client's canvas, then the renderer with the stored settings and the URL's overrides
/// (`?quality=`, `?shadowrate=`, `?snapshot=0`, `?diag=`). No WebGPU: the "WebGPU required" screen (fatal).
async fn start_renderer(looped: Rc<Loop>) {
    let (target, (width, height), url, settings) = {
        let client = looped.client.borrow();
        #[cfg(target_arch = "wasm32")]
        let target = Some(match &client.canvas {
            Canvas::Offscreen(canvas) => wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone()),
            Canvas::Element(canvas) => wgpu::SurfaceTarget::Canvas(canvas.clone()),
        });
        // (Natively there is no canvas: the module runs only in the browser.)
        #[cfg(not(target_arch = "wasm32"))]
        let target = None;
        (
            target,
            client.canvas.size(),
            client.url.clone(),
            client.prefs.settings.clone(),
        )
    };
    let gpu = match Gpu::new(target, width, height, HOOKS).await {
        Ok(gpu) => gpu,
        Err(why) => return fatal(&format!("WebGPU is required: {why}")),
    };
    let query = url.split_once('?').map_or("", |(_, q)| q);
    let query = query.split_once('#').map_or(query, |(q, _)| q);
    let quality = quality_of(&url, &settings);
    let mut diag_names = client_logic::bench_flags::bench_diag(query);
    // The dev pages' stage has no contact shading: only the materials' tone mapping.
    if stage_page(query) {
        diag_names.push("noao");
    }
    let diag = Diag::from_names(diag_names);
    let mut renderer = Renderer::new(gpu, quality, settings.resolution, settings.fps_cap, diag);
    // (A bench build's `?wind=<s>`: the wind's clock held, for the picture tools' pairs.)
    #[cfg(feature = "bench")]
    {
        renderer.held_wind = query
            .split('&')
            .find_map(|p| p.strip_prefix("wind="))
            .and_then(|v| v.parse().ok());
    }
    crate::debug::report::standing("gpu", crate::debug::report::renderer_json(&renderer).0);
    let names: Vec<_> = diag.names().collect();
    web_sys::console::log_1(
        &format!(
            "[client] WebGPU device: {} ({:?}), canvas {:?}, diag {names:?}",
            renderer.gpu.info.name,
            renderer.gpu.format,
            renderer.gpu.size()
        )
        .into(),
    );
    #[cfg(feature = "bench")]
    if query.split('&').any(|p| p == "measure=1") {
        renderer.measure_gpu(true);
    }
    // Every pipeline of the session's set, made while the rest starts (`?diag=shaders` logs each).
    let layouts = pipelines::Layouts::new(&renderer.gpu.device);
    // (The post chain's options take MSAA and the pre-pass away under `?diag=`.)
    let key = client_render::post::key(&renderer.gpu, &renderer.quality.settings, diag);
    let log: Option<fn(&str)> = diag
        .has("shaders")
        .then_some(|line| web_sys::console::log_1(&line.into()));
    // (In a bench build `&salt=<n>`: new code, a cold measure.)
    #[cfg(feature = "bench")]
    let salt = query
        .split('&')
        .find_map(|p| p.strip_prefix("salt=")?.parse().ok())
        .unwrap_or(0);
    #[cfg(not(feature = "bench"))]
    let salt = 0;
    let how = pipelines::How { log, salt };
    let (set, fill) = pipelines::Set::start(&renderer.gpu, &layouts, key, how);
    #[cfg(feature = "bench")]
    let fill = {
        let looped = looped.clone();
        let probe = pipelines_probe::asked(&url);
        async move {
            fill.await;
            if probe {
                pipelines_probe::report(looped).await;
            }
        }
    };
    wasm_bindgen_futures::spawn_local(fill);
    // A dev page's labels: the interface's font (beside the hashed files, `assets/fonts/Inter.ttf`) and a painter.
    #[cfg(feature = "dev")]
    let dev_words = if stage_page(query) {
        let assets = {
            let client = looped.client.borrow();
            let module = worker::get(&client.files, "client.wasm").as_string();
            module
                .as_deref()
                .and_then(|m| m.rsplit_once('/'))
                .map_or(String::new(), |m| m.0.to_string())
        };
        match crate::dev::labels::Overlay::new(&renderer.gpu, &assets).await {
            Ok(o) => Some(o),
            Err(why) => {
                web_sys::console::error_1(&format!("[client] dev page: {why}").into());
                None
            }
        }
    } else {
        None
    };
    // The shell's screens on the game's page: the font, the painter, the backdrop.
    let shell = if shell_ui::asked(&url) || shell_ui::over_bench(&url) {
        let (link, files, settings, saves) = {
            let client = looped.client.borrow();
            (
                client.link.clone(),
                client.files.clone(),
                client.prefs.settings.clone(),
                client.saves.clone(),
            )
        };
        let weak = Rc::downgrade(&looped);
        let woken: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(looped) = weak.upgrade() {
                wake(&looped);
            }
        });
        let keys = GAME_KEYS.map(String::from).to_vec();
        match shell_ui::ShellUi::new(
            &renderer.gpu,
            &link,
            &url,
            &files,
            settings,
            saves,
            woken,
            keys,
        )
        .await
        {
            Ok(shell) => Some(shell),
            Err(why) => return fatal(&why),
        }
    } else {
        None
    };
    if stopped() {
        return;
    }
    let mut client = looped.client.borrow_mut();
    client.pipelines = Some((layouts, set));
    client.shell = shell;
    #[cfg(feature = "dev")]
    {
        client.dev_words = dev_words;
    }
    // (The window's size may have come while the device was being made, and configuring the canvas sets its size.)
    if client.size.device_width > 0 {
        let Size {
            device_width,
            device_height,
            ..
        } = client.size;
        client.canvas.set_size(device_width, device_height);
        renderer.resize(device_width, device_height);
    }
    client.renderer = Some(renderer);
    drop(client);
    wake(&looped);
}

/// The client started with the shell's first message: it says it is alive and whether its thread is isolated, pushes
/// the shell's rules, and from then on wakes on messages.
pub fn run(start: JsValue) -> Result<(), JsValue> {
    let start = Start::from_js(&start)?;
    // The site's data: `bundle.json` by the build's id the page names it with (`cargo site` stamps it; 'dev',
    // the dev server's, means no bundle: every file fetched).
    let bundle = worker::get(&start.files, "bundle.json")
        .as_string()
        .unwrap_or_default();
    let build = bundle
        .split_once("?v=")
        .map(|(_, id)| id.to_string())
        .filter(|id| !id.is_empty() && id != "dev");
    client_web::bundle::init(build.clone(), &start.url, "./", build.is_some());
    // (Asked for at once, beside the GPU's start: every data file waits for its hashes.)
    wasm_bindgen_futures::spawn_local(async {
        client_web::bundle::load().await;
    });
    let link = start.link.clone();
    // (A panic aborts: its message goes to the shell first, which says it on the page and has the game saved.)
    LINK.with(|kept| *kept.borrow_mut() = Some(link.clone()));
    std::panic::set_hook(Box::new(|info| fatal(&info.to_string())));

    let client = Client::new(start);
    crate::debug::report::standing("url", client.url.clone().into());
    crate::debug::report::standing(
        "settings",
        serde_json::to_value(&client.prefs.settings).unwrap_or_default(),
    );
    // The client's warnings and errors kept for debug reports; a dev build's play log.
    crate::debug::log::install();
    // (Not on a built site, `cargo site --bench`'s too: only the dev server takes the log's lines.)
    #[cfg(feature = "dev")]
    if build.is_none() {
        crate::debug::devlog::start(&client.url, client.worker);
    }
    let isolated = worker::isolated();
    let thread = if client.worker {
        "worker"
    } else {
        "main thread"
    };
    web_sys::console::log_1(&format!("[client] alive ({thread}), isolated: {isolated}").into());
    link.to_shell(&ToShell::Alive {
        isolated,
        worker: client.worker,
    });
    link.to_shell(&ToShell::Rules {
        keys: GAME_KEYS.map(String::from).to_vec(),
        text_focused: false,
    });

    let looped = Rc::new(Loop {
        client: RefCell::new(client),
        frame: OnceCell::new(),
        asked: Cell::new(false),
    });
    {
        let weak = Rc::downgrade(&looped);
        let woken: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(looped) = weak.upgrade() {
                wake(&looped);
            }
        });
        let mut client = looped.client.borrow_mut();
        client.wake = Some(woken.clone());
        // The client's frame called at once, off the refresh, on the frame callback's clock (`direct`).
        let weak = Rc::downgrade(&looped);
        client.direct = Some(Rc::new(move || {
            let Some(looped) = weak.upgrade().filter(|_| !stopped()) else {
                return;
            };
            let Ok(mut client) = looped.client.try_borrow_mut() else {
                return wake(&looped);
            };
            let more = client.frame(worker::now() - worker::time_origin());
            drop(client);
            if more {
                wake(&looped);
            }
        }));
        if lot_view::asked(&client.url) && !shell_ui::asked(&client.url) {
            let setup = (client.prefs.settings.clone(), client.saves.clone());
            client.lot = Some(lot_view::LotView::start(
                &client.url,
                &client.sim,
                woken,
                setup,
                &client.link,
            ));
        }
    }
    wasm_bindgen_futures::spawn_local(start_renderer(looped.clone()));
    let framed = looped.clone();
    let frame = Closure::<dyn FnMut(f64)>::new(move |now: f64| {
        if stopped() {
            return;
        }
        framed.asked.set(false);
        let more = framed.client.borrow_mut().frame(now);
        if more {
            wake(&framed);
        }
    });
    // (Kept for good, as the client is.)
    let _ = looped.frame.set(frame.into_js_value().unchecked_into());
    #[cfg(feature = "bench")]
    {
        let mut client = looped.client.borrow_mut();
        // A fixed step's frame, drawn off the refresh (`Bench::direct`).
        client.bench.direct = client.direct.clone();
    }
    let heard = looped.clone();
    let message =
        Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            if stopped() {
                return;
            }
            heard.client.borrow_mut().hear(&event.data());
            wake(&heard);
        });
    link.port()
        .set_onmessage(Some(message.as_ref().unchecked_ref()));
    // (The client lives as long as its thread.)
    message.forget();
    Ok(())
}

/// `?probe=pipelines` in a bench build: the pipeline table made in the browser, read from the page by a bench
/// build's caller. After the session's set is made: its count and times, then every other preset's set, then the compiler's
/// messages on every module, as JSON in the page's title. Validation errors reach the console as warnings
/// (`HOOKS.error`).
#[cfg(feature = "bench")]
mod pipelines_probe {
    use super::Loop;
    use client_base::quality::{GraphicsPreset, quality};
    use client_render::pipelines::{self, Key, Set};
    use client_web::worker::ToShell;
    use serde_json::json;
    use std::rc::Rc;

    pub fn asked(url: &str) -> bool {
        url.split_once('?')
            .is_some_and(|(_, q)| q.split(['&', '#']).any(|p| p == "probe=pipelines"))
    }

    fn progress(key: &Key, set: &Set) -> serde_json::Value {
        let p = set.progress();
        json!({ "samples": key.samples, "scene": format!("{:?}", key.scene), "prepass": key.prepass,
            "lampShadows": key.lamp_shadows, "total": p.total, "first": p.first, "made": p.made,
            "issueMs": p.issue_ms, "firstMs": p.first_ms, "allMs": p.all_ms })
    }

    pub async fn report(looped: Rc<Loop>) {
        let (session, messages, mut keys) = {
            let client = looped.client.borrow();
            let (Some(renderer), Some((_, set))) = (&client.renderer, &client.pipelines) else {
                return;
            };
            let gpu = &renderer.gpu;
            let keys: Vec<Key> = [GraphicsPreset::Low, GraphicsPreset::Medium]
                .iter()
                .map(|&p| Key::new(gpu, &quality(p)))
                .filter(|k| *k != set.key)
                .collect();
            (progress(&set.key, set), set.messages(), keys)
        };
        let mut messages = messages.await;
        let mut others = Vec::new();
        for key in keys.drain(..) {
            let (set, fill) = {
                let client = looped.client.borrow();
                let (Some(renderer), Some((layouts, _))) = (&client.renderer, &client.pipelines)
                else {
                    return;
                };
                Set::start(&renderer.gpu, layouts, key, Default::default())
            };
            fill.await;
            messages.extend(set.messages().await);
            others.push(progress(&key, &set));
        }
        let standins = pipelines::MODULES.iter().filter(|m| m.standin).count();
        let report = json!({
            "session": session,
            "others": others,
            "modules": pipelines::MODULES.len(),
            "standins": standins,
            "rows": pipelines::RENDER.len(),
            "compute": pipelines::COMPUTE.len(),
            "madeInPlay": pipelines::made_in_play(),
            "messages": messages.iter().map(|(m, s)| format!("{m}: {s}")).collect::<Vec<_>>(),
        });
        let client = looped.client.borrow();
        client.link.to_shell(&ToShell::Title(report.to_string()));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn frames_in_flight_follow_the_frame_time() {
        use super::max_in_flight;
        assert_eq!(max_in_flight(1000.0 / 60.0), 4);
        assert_eq!(max_in_flight(9.3), 4);
        assert_eq!(max_in_flight(8.0), 4);
        assert_eq!(max_in_flight(4.3), 16);
        assert_eq!(max_in_flight(3.0), 32);
        assert_eq!(max_in_flight(0.0), 32);
    }
}
