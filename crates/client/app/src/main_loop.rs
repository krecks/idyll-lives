//! The client's loop (RUST-PLAN.md 1.1), the same in the client worker and on the main thread: events come from a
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
use std::collections::BTreeMap;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// The keys whose default the shell prevents (RUST-PLAN.md 1.2a) until the game pushes its own set: pause, the
/// residents' Tab, the debug keys, the storeys, undo and redo.
const GAME_KEYS: [&str; 8] = [
    " ", "Tab", "F3", "F8", "PageUp", "PageDown", "Ctrl+z", "Ctrl+y",
];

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
    /// `localStorage`, kept up with other tabs' writes. Written through `ToShell::StorageSet`.
    pub storage: BTreeMap<String, String>,
    pub reduced_motion: bool,
    /// The page has had a gesture: sound may start. (Told by the shell: at once on a page that had one already.)
    pub activated: bool,
    pub visible: bool,
    pub focused: bool,
    pub size: Size,
    pub held: Held,
    queue: Queue,
    /// The renderer, once its device is made.
    pub renderer: Option<Renderer>,
    /// The session's pipelines (R-03), made in the background from the device's start.
    pub pipelines: Option<(pipelines::Layouts, pipelines::Set)>,
    /// When the last frame was (the frame callback's clock), for the step between frames.
    last: f64,
    #[cfg(feature = "bench")]
    probe: Option<probe::Probe>,
}

impl Client {
    fn new(start: Start) -> Client {
        Client {
            #[cfg(feature = "bench")]
            probe: probe::Probe::asked(&start.url),
            link: start.link,
            canvas: start.canvas,
            sim: start.sim,
            files: start.files,
            url: start.url,
            worker: !worker::on_main(),
            storage: start.storage.into_iter().collect(),
            reduced_motion: start.reduced_motion,
            activated: false,
            visible: true,
            focused: true,
            size: Size::default(),
            held: Held::default(),
            queue: Queue::default(),
            renderer: None,
            pipelines: None,
            last: 0.0,
        }
    }

    /// A message from the shell: input waits for the frame, state is taken at once (a hidden page has no frames).
    fn hear(&mut self, data: &JsValue) {
        match FromShell::from_js(data) {
            Some(FromShell::Input(event)) => self.queue.push(event),
            Some(FromShell::State(state)) => {
                #[cfg(feature = "bench")]
                if let Some(probe) = &mut self.probe {
                    probe.state(&state);
                }
                match state {
                    ToClient::Storage {
                        key: Some(key),
                        value: Some(value),
                    } => {
                        self.storage.insert(key, value);
                    }
                    ToClient::Storage {
                        key: Some(key),
                        value: None,
                    } => {
                        self.storage.remove(&key);
                    }
                    ToClient::Storage { key: None, .. } => self.storage.clear(),
                    ToClient::ReducedMotion(on) => self.reduced_motion = on,
                    ToClient::Activated => self.activated = true,
                    // (Their readers come with the interface and the saves: U-01, A-06.)
                    ToClient::Clipboard { .. } | ToClient::PageHide | ToClient::File { .. } => {}
                }
            }
            None => {}
        }
    }

    /// A frame at `now` (milliseconds on the frame callback's clock): the events since the last one acted on.
    /// Whether another frame is wanted without waiting for a message.
    fn frame(&mut self, now: f64) -> bool {
        let start = worker::now();
        let step = ((now - self.last) / 1000.0).clamp(0.0, 0.1);
        self.last = now;
        for event in self.queue.drain() {
            let pressed = self.held.take(&event);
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
                    // (The canvas stays at native pixels; the renderer draws the scene at the resolution setting.)
                    self.canvas
                        .set_size(device_width.max(1), device_height.max(1));
                    if let Some(renderer) = &mut self.renderer {
                        renderer.resize(device_width, device_height);
                    }
                }
                Input::Focus(on) => self.focused = on,
                Input::Visible(on) => {
                    self.visible = on;
                    if let (true, Some(renderer)) = (on, &mut self.renderer) {
                        renderer.gate.scene_changed();
                    }
                }
                _ => {}
            }
            #[cfg(feature = "bench")]
            if let Some(probe) = &mut self.probe {
                probe.event(&self.link, &event, pressed);
            }
            #[cfg(feature = "bench")]
            if let (Some(renderer), true) = (&mut self.renderer, device_probe::asked(&self.url)) {
                device_probe::event(renderer, &event);
            }
            let _ = pressed;
        }
        let mut more = false;
        #[cfg(feature = "bench")]
        if let Some(mut probe) = self.probe.take() {
            more = probe.frame(self, step);
            self.probe = Some(probe);
        }
        // (The game and the interface take their frame here, before the renderer's.)
        let _ = step;
        if let Some(renderer) = &mut self.renderer {
            #[cfg(feature = "bench")]
            let drawn = renderer.stats.frames;
            more |= renderer.frame(now, start, draw);
            #[cfg(feature = "bench")]
            if renderer.stats.frames != drawn && device_probe::asked(&self.url) {
                more |= device_probe::report(&self.link, renderer);
            }
        }
        more
    }
}

/// The M0 frame: the canvas cleared to the day sky's colour, in the pass that will be the present pass (14).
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
            link.to_shell(&ToShell::Fatal(why.to_string()));
        }
    });
}

/// The device's hooks: a lost device is fatal; an error nothing caught is logged.
const HOOKS: Hooks = Hooks {
    lost: fatal,
    error: |error| web_sys::console::warn_1(&format!("[client] WebGPU: {error}").into()),
    now: worker::now,
};

/// The device on the client's canvas, then the renderer with the stored settings and the URL's overrides
/// (`?quality=`, `?shadowrate=`, `?snapshot=0`, `?diag=`). No WebGPU: the "WebGPU required" screen (fatal).
async fn start_renderer(looped: Rc<Loop>) {
    let (target, (width, height), url, stored) = {
        let client = looped.client.borrow();
        #[cfg(target_arch = "wasm32")]
        let target = Some(match &client.canvas {
            Canvas::Offscreen(canvas) => wgpu::SurfaceTarget::OffscreenCanvas(canvas.clone()),
            Canvas::Element(canvas) => wgpu::SurfaceTarget::Canvas(canvas.clone()),
        });
        // (Natively there is no canvas: the module runs only in the browser.)
        #[cfg(not(target_arch = "wasm32"))]
        let target = None;
        let stored = client
            .storage
            .get(client_base::settings::STORAGE_KEY)
            .cloned();
        (target, client.canvas.size(), client.url.clone(), stored)
    };
    let gpu = match Gpu::new(target, width, height, HOOKS).await {
        Ok(gpu) => gpu,
        Err(why) => return fatal(&format!("WebGPU is required: {why}")),
    };
    let settings = client_base::settings::load(stored.as_deref());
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
    let quality = client_base::settings::quality_from_settings(&settings, &pairs);
    let diag = Diag::from_names(client_logic::bench_flags::bench_diag(query));
    let mut renderer = Renderer::new(gpu, quality, settings.resolution, settings.fps_cap, diag);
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
    if device_probe::asked(&url) {
        renderer.measure_gpu(true);
    }
    // Every pipeline of the session's set, made in parallel while the rest starts (`?diag=shaders` logs each).
    let layouts = pipelines::Layouts::new(&renderer.gpu.device);
    let key = pipelines::Key::new(&renderer.gpu, &renderer.quality.settings);
    let log: Option<fn(&str)> = diag
        .has("shaders")
        .then_some(|line| web_sys::console::log_1(&line.into()));
    // (In a bench build `&serial=1`: one at a time, to measure one's cost; `&salt=<n>`: new code, a cold measure.)
    #[cfg(feature = "bench")]
    let (serial, salt) = (
        query.split('&').any(|p| p == "serial=1"),
        query.split('&').find_map(|p| p.strip_prefix("salt=")?.parse().ok()).unwrap_or(0),
    );
    #[cfg(not(feature = "bench"))]
    let (serial, salt) = (false, 0);
    let how = pipelines::How { serial, log, salt };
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
    if stopped() {
        return;
    }
    let mut client = looped.client.borrow_mut();
    client.pipelines = Some((layouts, set));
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
    let link = start.link.clone();
    // (A panic aborts: its message goes to the shell first, which says it on the page and has the game saved.)
    LINK.with(|kept| *kept.borrow_mut() = Some(link.clone()));
    std::panic::set_hook(Box::new(|info| fatal(&info.to_string())));

    let client = Client::new(start);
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

/// `?probe=input` in a bench build: a stand-in for the screens that are not there yet, to check the threads from a
/// browser (`tools/bench/rs-threads.mjs`). It acts on input the way `ui/kit/TownStage.svelte` does (a camera moved
/// by held keys frame by frame, a stroke under the left button that a right press cancels), asks the shell for
/// each main-thread service on a digit key, and says what the client knows as JSON in the page's title.
#[cfg(feature = "bench")]
mod probe {
    use super::Client;
    use client_web::events::{Input, LEFT, PointerKind, RIGHT};
    use client_web::worker::{Link, ToClient, ToShell};
    use serde_json::{Value, json};

    /// The camera's held keys, as TownStage's: a share of the view a second, radians a second.
    const PAN_RATE: f64 = 0.9;
    const TURN_RATE: f64 = 1.4;
    const TILT_RATE: f64 = 0.9;

    pub struct Probe {
        pan: [f64; 2],
        turn: f64,
        tilt: f64,
        stroke: &'static str,
        counts: [u32; 3],
        last: Value,
        clipboard: Value,
        file: Value,
        page_hide: bool,
        frames: u32,
        /// From a pointer event made by the browser to the frame that acts on it, in milliseconds: how many, their
        /// sum, the longest.
        waits: [f64; 3],
    }

    impl Probe {
        pub fn asked(url: &str) -> Option<Probe> {
            let query = url.split_once('?')?.1;
            query
                .split('&')
                .any(|p| p == "probe=input")
                .then_some(Probe {
                    pan: [0.0; 2],
                    turn: 0.0,
                    tilt: 0.0,
                    stroke: "none",
                    counts: [0; 3],
                    last: Value::Null,
                    clipboard: Value::Null,
                    file: Value::Null,
                    page_hide: false,
                    frames: 0,
                    waits: [0.0; 3],
                })
        }

        pub fn state(&mut self, state: &ToClient) {
            match state {
                ToClient::Clipboard { id, text } => self.clipboard = json!([id, text]),
                ToClient::File { id, name, bytes } => {
                    self.file = json!([id, name, bytes.byte_length()]);
                }
                ToClient::PageHide => self.page_hide = true,
                _ => {}
            }
        }

        pub fn event(&mut self, link: &Link, event: &Input, pressed: u8) {
            match event {
                Input::Pointer {
                    kind,
                    x,
                    y,
                    button,
                    buttons,
                    mods,
                    pointer_type,
                    clicks,
                    time,
                    ..
                } => {
                    self.counts[0] += 1;
                    let wait = client_web::worker::now() - time;
                    self.waits = [
                        self.waits[0] + 1.0,
                        self.waits[1] + wait,
                        self.waits[2].max(wait),
                    ];
                    self.last = json!({ "pointer": format!("{kind:?}"), "x": x, "y": y, "button": button,
                        "buttons": buttons, "mods": mods, "type": format!("{pointer_type:?}"), "clicks": clicks });
                    let held = self.stroke == "held";
                    match kind {
                        _ if held && pressed & RIGHT != 0 => self.stroke = "cancelled",
                        PointerKind::Down if pressed & LEFT != 0 => self.stroke = "held",
                        PointerKind::Up if held && *button == 0 => self.stroke = "done",
                        PointerKind::Cancel if held => self.stroke = "cancelled",
                        _ => {}
                    }
                }
                Input::Wheel {
                    dx,
                    dy,
                    delta_mode,
                    mods,
                    ..
                } => {
                    self.counts[2] += 1;
                    self.last = json!({ "wheel": [dx, dy], "deltaMode": delta_mode, "mods": mods });
                }
                Input::Key {
                    down,
                    key,
                    code,
                    repeat,
                    mods,
                    editable,
                    ..
                } => {
                    self.counts[1] += 1;
                    self.last = json!({ "key": key, "code": code, "down": down, "repeat": repeat, "mods": mods,
                        "editable": editable });
                    if *down && !*repeat {
                        self.ask(link, key);
                    }
                }
                Input::Focus(false) if self.stroke == "held" => self.stroke = "cancelled",
                _ => {}
            }
        }

        /// The main thread's services, one a digit key.
        fn ask(&self, link: &Link, key: &str) {
            match key {
                "1" => link.to_shell(&ToShell::StorageSet {
                    key: "ll.probe".into(),
                    value: "written".into(),
                }),
                "2" => link.to_shell(&ToShell::StorageRemove("ll.probe".into())),
                "3" => {
                    link.to_shell(&ToShell::ClipboardWrite("from the client".into()));
                    link.to_shell(&ToShell::ClipboardRead(7));
                }
                "4" => link.to_shell(&ToShell::Cursor("grabbing".into())),
                "5" => link.to_shell(&ToShell::PickFile {
                    id: 9,
                    accept: ".txt".into(),
                }),
                "9" => panic!("the probe's panic"),
                _ => {}
            }
        }

        /// The held keys' frame; the report; whether the camera is moving (another frame wanted).
        pub fn frame(&mut self, client: &Client, step: f64) -> bool {
            let axis = |plus: [&str; 2], minus: [&str; 2]| {
                let held = |codes: [&str; 2]| codes.iter().any(|c| client.held.key(c));
                f64::from(i8::from(held(plus)) - i8::from(held(minus)))
            };
            let right = axis(["KeyD", "ArrowRight"], ["KeyA", "ArrowLeft"]);
            let forward = axis(["KeyW", "ArrowUp"], ["KeyS", "ArrowDown"]);
            let turn = axis(["KeyQ", ""], ["KeyE", ""]);
            let tilt = axis(["KeyF", ""], ["KeyR", ""]);
            self.pan[0] += right * PAN_RATE * step;
            self.pan[1] += forward * PAN_RATE * step;
            self.turn += turn * TURN_RATE * step;
            self.tilt += tilt * TILT_RATE * step;
            self.frames += 1;
            let (width, height) = client.canvas.size();
            let report = json!({
                "thread": if client.worker { "worker" } else { "main" },
                "isolated": client_web::worker::isolated(),
                "canvas": [width, height],
                "css": [client.size.width, client.size.height],
                "ratio": client.size.pixel_ratio,
                "visible": client.visible,
                "focused": client.focused,
                "activated": client.activated,
                "reducedMotion": client.reduced_motion,
                "stored": client.storage.get("ll.probe.seed"),
                "held": client.held.keys(),
                "buttons": client.held.buttons(),
                "pan": self.pan,
                "turn": self.turn,
                "tilt": self.tilt,
                "stroke": self.stroke,
                "pointers": self.counts[0],
                "keys": self.counts[1],
                "wheels": self.counts[2],
                "last": self.last,
                "clipboard": self.clipboard,
                "file": self.file,
                "pageHide": self.page_hide,
                "frames": self.frames,
                "waits": self.waits,
            });
            client.link.to_shell(&ToShell::Title(report.to_string()));
            right != 0.0 || forward != 0.0 || turn != 0.0 || tilt != 0.0
        }
    }
}

/// `?probe=device` in a bench build: the renderer's numbers for the browser check (`tools/bench/rs-device.mjs`), as
/// JSON in the page's title after each drawn frame (never on a held refresh: the report must not wake the loop).
/// Keys: C changes the scene once, U the interface once, R moves the scene for 60 frames, L loses the device.
#[cfg(feature = "bench")]
mod device_probe {
    use client_render::frame::Renderer;
    use client_web::events::Input;
    use client_web::worker::{Link, ToShell};
    use serde_json::json;
    use std::cell::Cell;

    thread_local! {
        /// Frames the scene still moves for (R).
        static RUNNING: Cell<u32> = const { Cell::new(0) };
    }

    pub fn asked(url: &str) -> bool {
        url.split_once('?')
            .is_some_and(|(_, q)| q.split(['&', '#']).any(|p| p == "probe=device"))
    }

    pub fn event(renderer: &mut Renderer, event: &Input) {
        let Input::Key {
            down: true,
            repeat: false,
            code,
            ..
        } = event
        else {
            return;
        };
        match code.as_str() {
            "KeyC" => renderer.gate.scene_changed(),
            "KeyU" => renderer.gate.interface_changed(),
            "KeyR" => {
                RUNNING.set(60);
                renderer.gate.scene_changed();
            }
            "KeyL" => renderer.gpu.lose(),
            _ => {}
        }
    }

    /// The report after a drawn frame; whether the scene moves on (another frame wanted).
    pub fn report(link: &Link, renderer: &mut Renderer) -> bool {
        let running = RUNNING.get();
        if running > 0 {
            RUNNING.set(running - 1);
            renderer.gate.scene_changed();
        }
        let s = renderer.stats();
        let gpu = &renderer.gpu;
        let report = json!({
            "frames": renderer.stats.frames,
            "submits": renderer.stats.submits,
            "held": renderer.stats.held,
            "running": running,
            "stats": {
                "backend": s.backend, "preset": s.preset, "fps": s.fps, "frameMs": s.frame_ms, "cpuMs": s.cpu_ms,
                "drawCalls": s.draw_calls, "holdStillFrames": s.hold_still_frames, "renderWidth": s.render_width,
                "renderHeight": s.render_height, "renderScale": s.render_scale, "refreshHz": s.refresh_hz,
                "refreshDivisor": s.refresh_divisor, "gpuMs": s.gpu_ms, "residentsMs": s.residents_ms,
                "vram": s.vram.map(|v| json!({ "tex": v.tex, "geom": v.geom, "total": v.total })),
            },
            "passes": renderer.timing.passes().iter().map(|(n, ms)| json!([n, ms])).collect::<Vec<_>>(),
            "coarse": renderer.timing.coarse(),
            "timing": format!("{:?}", renderer.timing.mode),
            "last": { "draws": renderer.stats.last.draws, "passes": renderer.stats.last.passes,
                "writes": renderer.stats.last.writes, "submits": renderer.stats.last.submits },
            "diag": renderer.diag.names().collect::<Vec<_>>(),
            "shownMs": renderer.shown_ms(),
            "canvas": gpu.size(),
            "format": format!("{:?}", gpu.format),
            "adapter": gpu.info.name,
            "features": format!("{:?}", gpu.features),
            "limits": { "maxBufferSize": gpu.limits.max_buffer_size,
                "maxStorageBufferBindingSize": gpu.limits.max_storage_buffer_binding_size,
                "maxTextureArrayLayers": gpu.limits.max_texture_array_layers },
        });
        link.to_shell(&ToShell::Title(report.to_string()));
        running > 1
    }
}

/// `?probe=pipelines` in a bench build: the pipeline table made in the browser, for `tools/render/check-pipelines.mjs`
/// (R-03). After the session's set is made: its count and times, then every other preset's set, then the compiler's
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
