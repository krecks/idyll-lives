//! The client's loop (RUST-PLAN.md 1.1), the same in the client worker and on the main thread: events come from a
//! queue (the channel to the shell) and the canvas from a handle, so the thread is a start-up choice.
//!
//! A message wakes the loop: it asks for one frame, the frame acts on the events since the last one, and asks for
//! another only while something moves. With nothing to do it asks for no frame (no wake-ups while paused).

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
                    // (R-01 puts the resolution setting between the window's size and the canvas'.)
                    self.canvas
                        .set_size(device_width.max(1), device_height.max(1));
                }
                Input::Focus(on) => self.focused = on,
                Input::Visible(on) => self.visible = on,
                _ => {}
            }
            #[cfg(feature = "bench")]
            if let Some(probe) = &mut self.probe {
                probe.event(&self.link, &event, pressed);
            }
            let _ = pressed;
        }
        #[cfg(feature = "bench")]
        if let Some(mut probe) = self.probe.take() {
            let moving = probe.frame(self, step);
            self.probe = Some(probe);
            return moving;
        }
        // (The game, the interface and the renderer take their frame here.)
        let _ = step;
        false
    }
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

/// The client started with the shell's first message: it says it is alive and whether its thread is isolated, pushes
/// the shell's rules, and from then on wakes on messages.
pub fn run(start: JsValue) -> Result<(), JsValue> {
    let start = Start::from_js(&start)?;
    let link = start.link.clone();
    // (A panic aborts: its message goes to the shell first, which says it on the page and has the game saved.)
    LINK.with(|kept| *kept.borrow_mut() = Some(link.clone()));
    std::panic::set_hook(Box::new(|info| {
        LINK.with(|kept| {
            if let Some(link) = kept.borrow_mut().take() {
                link.to_shell(&ToShell::Fatal(info.to_string()));
            }
        });
    }));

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
