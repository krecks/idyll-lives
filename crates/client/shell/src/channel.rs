//! The shell's threads and its end of the channel (RUST-PLAN.md 1.1, 1.2): the sim worker and the client are made
//! here, the client in its worker or, with `?thread=main`, on this thread; then what the client asks of the main
//! thread is done (`ToShell`). The shell made the sim worker and keeps it, so the game can be saved when the page
//! goes and after the client stopped.

use crate::boot;
use crate::crash;
use crate::events;
use crate::hooks;
use crate::mirror::Mirror;
use crate::rules::Rules;
use client_web::worker::{self, Link, Start, ToClient, ToShell};
use js_sys::{Array, Object};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, HtmlCanvasElement, MessageEvent, Window, Worker};

/// What the shell keeps of the threads it made.
pub struct Threads {
    pub link: Link,
    pub sim: Worker,
    pub rules: Rc<RefCell<Rules>>,
}

/// The site's files by plain name, as absolute URLs (the page gives them relative to itself; a worker would
/// resolve them against its own script).
pub fn files(given: &JsValue, document: &Document) -> Result<Object, JsValue> {
    let base = document.base_uri()?.unwrap_or_default();
    let files = Object::new();
    for entry in Object::entries(given.dyn_ref().ok_or("shell_main: no files")?).iter() {
        let entry: Array = entry.unchecked_into();
        let url =
            web_sys::Url::new_with_base(&entry.get(1).as_string().unwrap_or_default(), &base)?;
        js_sys::Reflect::set(&files, &entry.get(0), &url.href().into())?;
    }
    Ok(files)
}

fn file(files: &Object, name: &str) -> Result<String, JsValue> {
    worker::get(files, name)
        .as_string()
        .ok_or_else(|| format!("shell_main: no file {name}").into())
}

/// A message handler kept for good (the shell lives as long as the page).
fn heard(handler: impl Fn(MessageEvent) + 'static) -> js_sys::Function {
    Closure::<dyn Fn(MessageEvent)>::new(handler)
        .into_js_value()
        .unchecked_into()
}

/// The sim worker told to save the game at once (`why`: `pagehide`, `crash`); with `meta` (a slot's details as
/// JSON) it writes the save into that slot itself and answers `{ type: "saved", error? }`.
pub fn save_now(sim: &Worker, why: &str, meta: Option<&str>) {
    let message = Object::new();
    worker::set(&message, "type", &"saveNow".into());
    worker::set(&message, "why", &why.into());
    if let Some(meta) = meta {
        worker::set(&message, "meta", &meta.into());
    }
    let _ = sim.post_message(&message);
}

/// The client stopped: the crash screen, once (a panic's own message comes first; the trap that follows it in a
/// worker is then nothing new). The game is saved from there ("Save and reload").
fn fatal(document: &Document, sim: &Worker, why: &str) {
    crash::show(document, sim, why);
    hooks::fail_all(why);
}

/// Both modules compiled while they download, the sim worker and the client started (`main`: the client on this
/// thread), the client's messages listened to.
pub async fn open(
    window: &Window,
    document: &Document,
    canvas: &HtmlCanvasElement,
    files: &Object,
    main: bool,
) -> Result<Threads, JsValue> {
    let client_module = worker::compile(&file(files, "client.wasm")?);
    let sim_module = worker::compile(&file(files, "sim.wasm")?);
    let client_module = JsFuture::from(client_module).await?;
    let sim_module = JsFuture::from(sim_module).await?;
    boot::bar(document, 0.8);

    // The sim worker, with one end of its channel to the client.
    let to_sim = web_sys::MessageChannel::new()?;
    let start = Object::new();
    worker::set(&start, "module", &sim_module);
    worker::set(&start, "client", &to_sim.port1());
    let sim = worker::spawn(
        &file(files, "sim-worker.js")?,
        &start,
        &Array::of1(&to_sim.port1()),
    )?;
    sim.set_onmessage(Some(&heard(|event| {
        let data = event.data();
        if worker::get(&data, "type").as_string().as_deref() == Some("saved") {
            return crash::saved(&data);
        }
        let isolated = worker::get(&data, "isolated").as_bool() == Some(true);
        web_sys::console::log_1(&format!("[shell] sim worker alive, isolated: {isolated}").into());
    })));

    // The client, with the other end, its end of the channel to the shell, and the canvas.
    let channel = web_sys::MessageChannel::new()?;
    let link = Link::new(channel.port1());
    let rules = Rc::new(RefCell::new(Rules::default()));
    let script = file(files, "client-worker.js")?;
    let mirror = Mirror::new(document, &link)?;
    {
        let (window, document, canvas, link, rules, sim) = (
            window.clone(),
            document.clone(),
            canvas.clone(),
            link.clone(),
            rules.clone(),
            sim.clone(),
        );
        link.clone().port().set_onmessage(Some(&heard(move |event| {
            let Some(message) = ToShell::from_js(&event.data()) else {
                return;
            };
            if let ToShell::Aria(ops) = &message {
                return mirror.apply(ops);
            }
            hear(&window, &document, &canvas, &link, &rules, &sim, message);
        })));
    }
    if main {
        let (start, transfer) = Start::message(
            &client_module,
            &channel.port2(),
            None,
            &to_sim.port2(),
            files,
        )?;
        worker::run_here(&script, &start, &transfer).await?;
    } else {
        let offscreen = canvas.transfer_control_to_offscreen()?;
        let (start, transfer) = Start::message(
            &client_module,
            &channel.port2(),
            Some(&offscreen),
            &to_sim.port2(),
            files,
        )?;
        let client = worker::spawn(&script, &start, &transfer)?;
        let (document, sim) = (document.clone(), sim.clone());
        let stopped = Closure::<dyn Fn(web_sys::ErrorEvent)>::new(move |e: web_sys::ErrorEvent| {
            fatal(&document, &sim, &e.message());
        });
        client.set_onerror(Some(stopped.as_ref().unchecked_ref()));
        stopped.forget();
        // (The page keeps the worker; nothing is said to it but through the channel.)
        std::mem::forget(client);
    }
    Ok(Threads { link, sim, rules })
}

/// What the client asked for, done.
fn hear(
    window: &Window,
    document: &Document,
    canvas: &HtmlCanvasElement,
    link: &Link,
    rules: &Rc<RefCell<Rules>>,
    sim: &Worker,
    message: ToShell,
) {
    let storage = || window.local_storage().ok().flatten();
    match message {
        ToShell::Alive { isolated, worker } => {
            let thread = if worker { "worker" } else { "main thread" };
            web_sys::console::log_1(
                &format!("[shell] client alive ({thread}), isolated: {isolated}").into(),
            );
            boot::bar(document, 1.0);
            // (The loading screen stays until there is a picture; presses already go to the canvas under it.)
            if let Some(boot) = document.get_element_by_id("boot") {
                let _ = boot
                    .unchecked_into::<web_sys::HtmlElement>()
                    .style()
                    .set_property("pointer-events", "none");
            }
        }
        ToShell::Rules { keys, text_focused } => rules.borrow_mut().set(&keys, text_focused),
        ToShell::Cursor(css) => {
            let _ = canvas.style().set_property("cursor", &css);
        }
        ToShell::Title(title) => document.set_title(&title),
        // (The interface draws from now on, its own loading screen too: the page's goes, and with it a second
        // `role="status"`. A crash has its own screen.)
        ToShell::Shown => {
            if let Some(boot) = document.get_element_by_id("boot") {
                boot.remove();
            }
        }
        ToShell::Playing(meta) => crash::playing(meta),
        ToShell::StorageSet { key, value } => {
            // (Full, or blocked: the browser's reason is the one worth reading.)
            if let Some(Err(err)) = storage().map(|s| s.set_item(&key, &value)) {
                web_sys::console::warn_2(&format!("[shell] {key} not stored").into(), &err);
                let value = storage().and_then(|s| s.get_item(&key).ok().flatten());
                link.to_client(&ToClient::StorageRefused { key, value });
            }
        }
        ToShell::StorageRemove(key) => {
            let _ = storage().map(|s| s.remove_item(&key));
        }
        ToShell::ClipboardWrite(text) => {
            let written = window.navigator().clipboard().write_text(&text);
            wasm_bindgen_futures::spawn_local(async move {
                if let Err(err) = JsFuture::from(written).await {
                    web_sys::console::warn_2(&"[shell] clipboard not written".into(), &err);
                }
            });
        }
        ToShell::ClipboardRead(id) => {
            let read = window.navigator().clipboard().read_text();
            let link = link.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let text = JsFuture::from(read).await.ok().and_then(|t| t.as_string());
                link.to_client(&ToClient::Clipboard { id, text });
            });
        }
        ToShell::PickFile { id, accept } => {
            if let Err(err) = pick_file(document, link, id, &accept) {
                web_sys::console::warn_2(&"[shell] no file picker".into(), &err);
            }
        }
        ToShell::Fatal(why, report) => {
            crash::report_body(report);
            web_sys::console::error_1(&format!("[shell] client stopped: {why}").into());
            fatal(document, sim, &why);
        }
        ToShell::Hooks(names) => hooks::install(link, &names),
        ToShell::Answer { id, ok, json } => hooks::answer(id, ok, &json),
        ToShell::Mirror { name, json } => hooks::mirror(&name, &json),
        // (The ARIA mirror's: taken before this.)
        ToShell::Aria(_) => {}
        ToShell::Persist => {
            // (Granted silently, or not: nothing to say either way.)
            if let Ok(asked) = window.navigator().storage().persist() {
                wasm_bindgen_futures::spawn_local(async move {
                    let _ = JsFuture::from(asked).await;
                });
            }
        }
        ToShell::Download { name, text } => {
            if let Err(err) = download(window, document, &name, &text) {
                web_sys::console::warn_2(&format!("[shell] {name} not downloaded").into(), &err);
            }
        }
    }
}

/// `text` as a JSON file the browser saves as `name` (an exported save, LoadGame.svelte's `download`).
fn download(window: &Window, document: &Document, name: &str, text: &str) -> Result<(), JsValue> {
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/json");
    let blob = web_sys::Blob::new_with_str_sequence_and_options(
        &js_sys::Array::of1(&text.into()),
        &options,
    )?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)?;
    let a: web_sys::HtmlAnchorElement = document.create_element("a")?.unchecked_into();
    a.set_href(&url);
    a.set_download(name);
    a.click();
    // (Not at once: the browser may still be reading it.)
    let revoke = Closure::once_into_js(move || web_sys::Url::revoke_object_url(&url));
    window.set_timeout_with_callback_and_timeout_and_arguments_0(revoke.unchecked_ref(), 10_000)?;
    Ok(())
}

/// The browser's file picker opened; the picked file is read here and its bytes posted. Closed without a file:
/// answered with no name.
fn pick_file(document: &Document, link: &Link, id: u32, accept: &str) -> Result<(), JsValue> {
    let input: web_sys::HtmlInputElement = document.create_element("input")?.unchecked_into();
    input.set_type("file");
    input.set_accept(accept);
    let (picked, from) = (link.clone(), input.clone());
    let changed = Closure::<dyn Fn()>::new(move || {
        if let Some(file) = from.files().and_then(|files| files.get(0)) {
            wasm_bindgen_futures::spawn_local(events::post_file(picked.clone(), id, file));
        }
    });
    let closed = link.clone();
    let cancelled = Closure::<dyn Fn()>::new(move || {
        closed.to_client(&ToClient::File {
            id,
            name: String::new(),
            bytes: js_sys::ArrayBuffer::new(0),
        });
    });
    input.add_event_listener_with_callback("change", changed.as_ref().unchecked_ref())?;
    input.add_event_listener_with_callback("cancel", cancelled.as_ref().unchecked_ref())?;
    // (The listeners live as long as their element, which nothing else holds.)
    changed.forget();
    cancelled.forget();
    input.click();
    Ok(())
}
