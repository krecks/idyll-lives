//! Threads, and what crosses between the shell and the client.
//!
//! The client runs in the client worker, or on the main thread beside the shell (`?thread=main`): the same module
//! started by the same generated script, which calls `client_main` with its first message. That message is the
//! `Start`: the channel to the shell (a `MessagePort` in both modes, so the client has one way of hearing and
//! saying), the canvas (an `OffscreenCanvas` in the worker; the page's canvas on the main thread), the port to the
//! sim worker, and what only the main thread can read at start.
//!
//! On the channel an input event is a bare `Float64Array` (`events::Input::pack`); every other message is an array
//! `[tag, ...]` (`ToClient`, `ToShell`).

use crate::events::Input;
use js_sys::{Array, ArrayBuffer, Float64Array, Function, Object, Promise, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{HtmlCanvasElement, MessagePort, OffscreenCanvas, Worker};

/// The id of the page's canvas (made by the shell).
pub const CANVAS_ID: &str = "view";

/// A property of a message (undefined when it is not there).
pub fn get(of: &JsValue, key: &str) -> JsValue {
    Reflect::get(of, &key.into()).unwrap_or(JsValue::UNDEFINED)
}

/// A property set on a message being made.
pub fn set(on: &Object, key: &str, value: &JsValue) {
    // (Setting a property of a plain object does not fail.)
    let _ = Reflect::set(on, &key.into(), value);
}

/// Whether this thread is cross-origin isolated (every thread says so at its start; web-sys has no getter).
pub fn isolated() -> bool {
    get(&js_sys::global(), "crossOriginIsolated").as_bool() == Some(true)
}

/// Whether this is the main thread.
pub fn on_main() -> bool {
    js_sys::global().has_type::<web_sys::Window>()
}

fn performance() -> web_sys::Performance {
    get(&js_sys::global(), "performance").unchecked_into()
}

/// What this thread's event and frame times start from, on the clock the threads share (`now`).
pub fn time_origin() -> f64 {
    performance().time_origin()
}

/// Milliseconds on the clock every thread shares (each thread's `performance.now()` starts at its own origin).
pub fn now() -> f64 {
    let performance = performance();
    performance.time_origin() + performance.now()
}

/// The next frame asked for, on the main thread or in a worker.
pub fn request_frame(callback: &Function) -> Result<i32, JsValue> {
    let global = js_sys::global();
    match global.dyn_ref::<web_sys::Window>() {
        Some(window) => window.request_animation_frame(callback),
        None => global
            .unchecked_ref::<web_sys::DedicatedWorkerGlobalScope>()
            .request_animation_frame(callback),
    }
}

/// The module at `url`, compiled while it downloads (main thread: the compile that V8's code cache keeps). The
/// download starts with the call.
pub fn compile(url: &str) -> Promise {
    let fetch: Function = get(&js_sys::global(), "fetch").unchecked_into();
    match fetch.call1(&js_sys::global(), &url.into()) {
        Ok(response) => js_sys::WebAssembly::compile_streaming(&response.unchecked_into()),
        Err(err) => Promise::reject(&err),
    }
}

/// A worker running the generated `script`, with `start` as its first message (its `module` is the compiled module
/// the script starts; the entry gets the whole message).
pub fn spawn(script: &str, start: &Object, transfer: &Array) -> Result<Worker, JsValue> {
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    let worker = Worker::new_with_options(script, &options)?;
    worker.post_message_with_transfer(start, transfer)?;
    Ok(worker)
}

/// The same `script` run on this thread, the main one, instead of in a worker: loaded as a module of the page,
/// then handed `start` the way a worker gets it.
pub async fn run_here(script: &str, start: &Object, transfer: &Array) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    let element: web_sys::HtmlScriptElement = document.create_element("script")?.unchecked_into();
    element.set_type("module");
    element.set_src(script);
    let loaded = Promise::new(&mut |resolve, reject| {
        element.set_onload(Some(&resolve));
        element.set_onerror(Some(&reject));
    });
    document.head().ok_or("no head")?.append_child(&element)?;
    JsFuture::from(loaded).await?;
    window.post_message_with_transfer(start, &window.location().origin()?, transfer)
}

/// The canvas the client draws on.
#[derive(Debug, Clone)]
pub enum Canvas {
    /// In the client worker: the page's canvas, its control transferred.
    Offscreen(OffscreenCanvas),
    /// On the main thread.
    Element(HtmlCanvasElement),
}

impl Canvas {
    /// The canvas' size in pixels.
    pub fn size(&self) -> (u32, u32) {
        match self {
            Canvas::Offscreen(c) => (c.width(), c.height()),
            Canvas::Element(c) => (c.width(), c.height()),
        }
    }

    /// The canvas resized (setting a size clears a canvas, so only when it differs).
    pub fn set_size(&self, width: u32, height: u32) {
        if self.size() == (width, height) {
            return;
        }
        match self {
            Canvas::Offscreen(c) => {
                c.set_width(width);
                c.set_height(height);
            }
            Canvas::Element(c) => {
                c.set_width(width);
                c.set_height(height);
            }
        }
    }
}

/// Main-thread state and answers, shell to client.
#[derive(Debug, Clone, PartialEq)]
pub enum ToClient {
    /// Another tab changed `localStorage`: `key` written (`value` `None`: removed); no `key`: all of it cleared.
    Storage {
        key: Option<String>,
        value: Option<String>,
    },
    /// The browser refused this tab's `ToShell::StorageSet` of `key` (full, blocked): what is stored there now.
    StorageRefused { key: String, value: Option<String> },
    /// The system's "reduce motion" changed.
    ReducedMotion(bool),
    /// The page had its first gesture: sound may start.
    Activated,
    /// The shell's audio context is made and the mixer's node connected: the ring and
    /// the stage (`audio`'s, both `SharedArrayBuffer`s) the client writes records and samples into, and the context's sample rate. The
    /// context's state and latency are in the ring's header (`audio::CTX`, `LATENCY`).
    Sound {
        ring: JsValue,
        stage: JsValue,
        rate: f64,
    },
    /// The clipboard's text for `ToShell::ClipboardRead(id)`; `None` when the browser refused.
    Clipboard { id: u32, text: Option<String> },
    /// The page is going away (`pagehide`); the shell has told the sim worker to save.
    PageHide,
    /// A file's bytes: picked for `ToShell::PickFile { id }`, or dropped on the page (`id` 0). No name: the picker
    /// was closed without a file.
    File {
        id: u32,
        name: String,
        bytes: ArrayBuffer,
    },
    /// Bench builds: a call of a `window.__*` hook (`ToShell::Hooks`), answered by `ToShell::Answer` with this id.
    /// `name` as installed (`__bench.pose`, `__gameStats`); `args` the call's arguments as a JSON array.
    Hook { id: u32, name: String, args: String },
    /// What happened on an element of the ARIA mirror (the shell's `mirror.rs` says the forms): a keyboard or
    /// assistive click, a form element's new value, the focus, a composition.
    Aria(Array),
}

/// Client to shell: what only the main thread can do.
#[derive(Debug, Clone, PartialEq)]
pub enum ToShell {
    /// The client runs: whether its thread is isolated, and whether it is the client worker.
    Alive {
        isolated: bool,
        worker: bool,
    },
    /// What the shell decides inside its DOM handlers: the keys whose default it prevents
    /// (`KeyboardEvent.key` values, with `Ctrl+` before one that needs Ctrl or Cmd) and whether a text field of
    /// the interface has the focus (then none is prevented).
    Rules {
        keys: Vec<String>,
        text_focused: bool,
    },
    /// The canvas' CSS cursor.
    Cursor(String),
    /// The page's title.
    Title(String),
    StorageSet {
        key: String,
        value: String,
    },
    StorageRemove(String),
    ClipboardWrite(String),
    /// Answered by `ToClient::Clipboard` with this id.
    ClipboardRead(u32),
    /// The file picker opened (inside a gesture's few seconds); answered by `ToClient::File` with this id.
    PickFile {
        id: u32,
        accept: String,
    },
    /// The client cannot go on (a panic's message, and the crash screen's debug report as the dev server takes it): the
    /// shell says so and has the game saved.
    Fatal(String, String),
    /// Bench builds: the `window.__*` hooks to put up, each returning a Promise (`__bench.pose`: a method of
    /// `window.__bench`; `__gameStats`: a function). Calls come as `ToClient::Hook`.
    Hooks(Vec<String>),
    /// The answer to `ToClient::Hook { id }`: its value as JSON (empty: `undefined`), or the error's message.
    Answer {
        id: u32,
        ok: bool,
        json: String,
    },
    /// Bench builds: `window[name]` set to the JSON value (empty: deleted), for the tools' argument-free polls
    /// (`__benchReady`, `__benchResult`, `__ready`).
    Mirror {
        name: String,
        json: String,
    },
    /// The interface's changes for the ARIA mirror and its real form elements, an array each (the shell's
    /// `mirror.rs` says the forms).
    Aria(Array),
    /// The first picture is on the canvas: the loading screen goes.
    Shown,
    /// Ask the browser once to keep this site's storage when space runs short (`navigator.storage.persist()`,
    /// a window's alone).
    Persist,
    /// A file for the player to keep (an exported save): its name and its text, as JSON.
    Download {
        name: String,
        text: String,
    },
    /// The game in play, as the save the shell writes when the client stops (the crash screen's "Save and
    /// reload"): the slot's details as JSON (`SaveMeta`), the clock and the members as of now; empty: no game.
    Playing(String),
}

fn text(value: Option<&str>) -> JsValue {
    value.map_or(JsValue::NULL, JsValue::from)
}

fn number(of: &Array, at: u32) -> Option<u32> {
    of.get(at).as_f64().map(|n| n as u32)
}

impl ToClient {
    fn to_js(&self) -> Array {
        match self {
            ToClient::Storage { key, value } => {
                Array::of3(&1.into(), &text(key.as_deref()), &text(value.as_deref()))
            }
            ToClient::ReducedMotion(on) => Array::of2(&2.into(), &(*on).into()),
            ToClient::Activated => Array::of1(&3.into()),
            ToClient::Clipboard { id, text: read } => {
                Array::of3(&4.into(), &(*id).into(), &text(read.as_deref()))
            }
            ToClient::PageHide => Array::of1(&5.into()),
            ToClient::File { id, name, bytes } => {
                Array::of4(&6.into(), &(*id).into(), &name.into(), bytes)
            }
            ToClient::Hook { id, name, args } => {
                Array::of4(&7.into(), &(*id).into(), &name.into(), &args.into())
            }
            ToClient::Aria(event) => Array::of2(&8.into(), event),
            ToClient::StorageRefused { key, value } => {
                Array::of3(&9.into(), &key.into(), &text(value.as_deref()))
            }
            ToClient::Sound { ring, stage, rate } => {
                Array::of4(&10.into(), ring, stage, &(*rate).into())
            }
        }
    }

    fn from_js(m: &Array) -> Option<ToClient> {
        Some(match number(m, 0)? {
            1 => ToClient::Storage {
                key: m.get(1).as_string(),
                value: m.get(2).as_string(),
            },
            2 => ToClient::ReducedMotion(m.get(1).as_bool()?),
            3 => ToClient::Activated,
            4 => ToClient::Clipboard {
                id: number(m, 1)?,
                text: m.get(2).as_string(),
            },
            5 => ToClient::PageHide,
            6 => ToClient::File {
                id: number(m, 1)?,
                name: m.get(2).as_string()?,
                bytes: m.get(3).dyn_into().ok()?,
            },
            7 => ToClient::Hook {
                id: number(m, 1)?,
                name: m.get(2).as_string()?,
                args: m.get(3).as_string()?,
            },
            8 => ToClient::Aria(m.get(1).dyn_into().ok()?),
            9 => ToClient::StorageRefused {
                key: m.get(1).as_string()?,
                value: m.get(2).as_string(),
            },
            10 => ToClient::Sound {
                ring: m.get(1),
                stage: m.get(2),
                rate: m.get(3).as_f64()?,
            },
            _ => return None,
        })
    }
}

impl ToShell {
    fn to_js(&self) -> Array {
        match self {
            ToShell::Alive { isolated, worker } => {
                Array::of3(&1.into(), &(*isolated).into(), &(*worker).into())
            }
            ToShell::Rules { keys, text_focused } => {
                let list: Array = keys.iter().map(JsValue::from).collect();
                Array::of3(&2.into(), &list, &(*text_focused).into())
            }
            ToShell::Cursor(css) => Array::of2(&3.into(), &css.into()),
            ToShell::Title(title) => Array::of2(&4.into(), &title.into()),
            ToShell::StorageSet { key, value } => Array::of3(&5.into(), &key.into(), &value.into()),
            ToShell::StorageRemove(key) => Array::of2(&6.into(), &key.into()),
            ToShell::ClipboardWrite(written) => Array::of2(&7.into(), &written.into()),
            ToShell::ClipboardRead(id) => Array::of2(&8.into(), &(*id).into()),
            ToShell::PickFile { id, accept } => {
                Array::of3(&9.into(), &(*id).into(), &accept.into())
            }
            ToShell::Fatal(why, log) => Array::of3(&10.into(), &why.into(), &log.into()),
            ToShell::Hooks(names) => {
                let list: Array = names.iter().map(JsValue::from).collect();
                Array::of2(&11.into(), &list)
            }
            ToShell::Answer { id, ok, json } => {
                Array::of4(&12.into(), &(*id).into(), &(*ok).into(), &json.into())
            }
            ToShell::Mirror { name, json } => Array::of3(&13.into(), &name.into(), &json.into()),
            ToShell::Aria(ops) => Array::of2(&14.into(), ops),
            ToShell::Shown => Array::of1(&15.into()),
            ToShell::Persist => Array::of1(&16.into()),
            ToShell::Download { name, text } => Array::of3(&17.into(), &name.into(), &text.into()),
            ToShell::Playing(meta) => Array::of2(&18.into(), &meta.into()),
        }
    }

    /// The message in `data`, as the shell hears it; `None` for one this build does not know.
    pub fn from_js(data: &JsValue) -> Option<ToShell> {
        let m: &Array = data.dyn_ref()?;
        let string = |at: u32| m.get(at).as_string();
        Some(match number(m, 0)? {
            1 => ToShell::Alive {
                isolated: m.get(1).as_bool()?,
                worker: m.get(2).as_bool()?,
            },
            2 => ToShell::Rules {
                keys: Array::from(&m.get(1))
                    .iter()
                    .filter_map(|k| k.as_string())
                    .collect(),
                text_focused: m.get(2).as_bool()?,
            },
            3 => ToShell::Cursor(string(1)?),
            4 => ToShell::Title(string(1)?),
            5 => ToShell::StorageSet {
                key: string(1)?,
                value: string(2)?,
            },
            6 => ToShell::StorageRemove(string(1)?),
            7 => ToShell::ClipboardWrite(string(1)?),
            8 => ToShell::ClipboardRead(number(m, 1)?),
            9 => ToShell::PickFile {
                id: number(m, 1)?,
                accept: string(2)?,
            },
            10 => ToShell::Fatal(string(1)?, string(2).unwrap_or_default()),
            11 => ToShell::Hooks(
                Array::from(&m.get(1))
                    .iter()
                    .filter_map(|k| k.as_string())
                    .collect(),
            ),
            12 => ToShell::Answer {
                id: number(m, 1)?,
                ok: m.get(2).as_bool()?,
                json: string(3)?,
            },
            13 => ToShell::Mirror {
                name: string(1)?,
                json: string(2)?,
            },
            14 => ToShell::Aria(m.get(1).dyn_into().ok()?),
            15 => ToShell::Shown,
            16 => ToShell::Persist,
            17 => ToShell::Download {
                name: string(1)?,
                text: string(2)?,
            },
            18 => ToShell::Playing(string(1)?),
            _ => return None,
        })
    }
}

/// What the client hears on the channel.
#[derive(Debug, Clone, PartialEq)]
pub enum FromShell {
    Input(Input),
    State(ToClient),
}

impl FromShell {
    /// The message in `data`; `None` for one this build does not know.
    pub fn from_js(data: &JsValue) -> Option<FromShell> {
        if let Some(record) = data.dyn_ref::<Float64Array>() {
            return Input::unpack(&record.to_vec()).map(FromShell::Input);
        }
        ToClient::from_js(data.dyn_ref()?).map(FromShell::State)
    }
}

/// One end of the channel between the shell and the client. Posting cannot fail for these messages (plain values;
/// a closed port drops them), so nothing is returned.
#[derive(Debug, Clone)]
pub struct Link {
    port: MessagePort,
}

impl Link {
    pub fn new(port: MessagePort) -> Link {
        Link { port }
    }

    /// The port, to listen on.
    pub fn port(&self) -> &MessagePort {
        &self.port
    }

    /// Shell to client: an input event.
    pub fn input(&self, event: &Input) {
        let _ = self
            .port
            .post_message(&Float64Array::from(event.pack().as_slice()));
    }

    /// Shell to client: state or an answer (a file's bytes are moved, not copied).
    pub fn to_client(&self, message: &ToClient) {
        let _ = match message {
            ToClient::File { bytes, .. } => self
                .port
                .post_message_with_transferable(&message.to_js(), &Array::of1(bytes)),
            _ => self.port.post_message(&message.to_js()),
        };
    }

    /// Client to shell.
    pub fn to_shell(&self, message: &ToShell) {
        let _ = self.port.post_message(&message.to_js());
    }
}

/// The client's first message, as `client_main` reads it.
#[derive(Debug, Clone)]
pub struct Start {
    pub link: Link,
    pub canvas: Canvas,
    /// The client's port to the sim worker (the shell made the worker and keeps its own way to it).
    pub sim: MessagePort,
    /// The site's hashed files by plain name (`job-worker.js`, `client.wasm`...), as absolute URLs.
    pub files: Object,
    /// The page's URL (`?diag=`, `?thread=`...).
    pub url: String,
    /// `localStorage` as it was at start; later changes come as `ToClient::Storage`.
    pub storage: Vec<(String, String)>,
    pub reduced_motion: bool,
}

/// The system's "reduce motion" setting, to read and to listen to (main thread).
pub fn reduced_motion(window: &web_sys::Window) -> Option<web_sys::MediaQueryList> {
    window
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
}

impl Start {
    /// Main thread: the message for the client's script, and what it transfers. `canvas` is the page's canvas for
    /// a client in a worker; a client on the main thread finds it by `CANVAS_ID`.
    pub fn message(
        module: &JsValue,
        port: &MessagePort,
        canvas: Option<&OffscreenCanvas>,
        sim: &MessagePort,
        files: &Object,
    ) -> Result<(Object, Array), JsValue> {
        let window = web_sys::window().ok_or("no window")?;
        let start = Object::new();
        let transfer = Array::of2(port, sim);
        set(&start, "module", module);
        set(&start, "port", port);
        set(&start, "sim", sim);
        set(&start, "files", files);
        if let Some(canvas) = canvas {
            set(&start, "canvas", canvas);
            transfer.push(canvas);
        }
        set(&start, "url", &window.location().href()?.into());
        // (Keys and values in turn. A browser that blocks storage gives none.)
        let storage = Array::new();
        if let Ok(Some(store)) = window.local_storage() {
            for index in 0..store.length().unwrap_or(0) {
                if let Ok(Some(key)) = store.key(index)
                    && let Ok(Some(value)) = store.get_item(&key)
                {
                    storage.push(&key.into());
                    storage.push(&value.into());
                }
            }
        }
        set(&start, "storage", &storage);
        let reduced = reduced_motion(&window).is_some_and(|m| m.matches());
        set(&start, "reducedMotion", &reduced.into());
        Ok((start, transfer))
    }

    /// The client's side: `start` read.
    pub fn from_js(start: &JsValue) -> Result<Start, JsValue> {
        let canvas = match get(start, "canvas").dyn_into::<OffscreenCanvas>() {
            Ok(canvas) => Canvas::Offscreen(canvas),
            Err(_) => Canvas::Element(
                web_sys::window()
                    .and_then(|w| w.document())
                    .and_then(|d| d.get_element_by_id(CANVAS_ID))
                    .and_then(|c| c.dyn_into().ok())
                    .ok_or("no canvas")?,
            ),
        };
        let storage = Array::from(&get(start, "storage")).to_vec();
        Ok(Start {
            link: Link::new(get(start, "port").dyn_into()?),
            canvas,
            sim: get(start, "sim").dyn_into()?,
            files: get(start, "files").dyn_into()?,
            url: get(start, "url").as_string().unwrap_or_default(),
            storage: storage
                .as_chunks::<2>()
                .0
                .iter()
                .filter_map(|[key, value]| Some((key.as_string()?, value.as_string()?)))
                .collect(),
            reduced_motion: get(start, "reducedMotion").as_bool() == Some(true),
        })
    }
}

/// Whether the page has had a gesture (`navigator.userActivation`; a browser without it says no).
pub fn activated(window: &web_sys::Window) -> bool {
    let navigator = window.navigator();
    !get(&navigator, "userActivation").is_undefined()
        && navigator.user_activation().has_been_active()
}

/// Where players report problems.
pub const ISSUES: &str = "github.com/krecks/idyll-lives/issues";

/// The file a debug report is downloaded as without the dev server, made at `iso` (`2026-12-11T10:04:05.123Z`):
/// `idyll-lives-report-2026-12-11-10-04-05.json`; and what the player is told of it.
pub fn report_download(iso: &str) -> (String, String) {
    let name = format!(
        "idyll-lives-report-{}.json",
        iso.get(..19).unwrap_or(iso).replace(['T', ':'], "-")
    );
    let said = format!("{name} in your downloads; attach it to an issue at {ISSUES}");
    (name, said)
}
