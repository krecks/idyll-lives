//! The crash screen: plain DOM made by the
//! shell, because it must show when the client can no longer draw anything. The shell made the sim worker and keeps
//! it, so "Save and reload" works after the client stopped (`panic = "abort"`): the shell asks the sim worker to save
//! (`saveNow` with the game's autosave slot's details, which the client kept it told of: `ToShell::Playing`); the sim
//! worker writes the save into that slot itself (the game's text never crosses to this thread) and answers `saved`;
//! the shell reloads. Continue opens it after the reload.
//!
//! Kinds (an interface fault cannot be told apart inside one wasm): the client panicked (or its worker
//! stopped), the graphics device was lost. Without a game in play only Reload is offered.
//!
//! "Save a debug report" (and F8) keeps the report the client made as it stopped (`ToShell::Fatal`: the
//! basic report, its log with its last words) through the dev server's POST `/__debug/report`, or without one as a
//! download, and says where it went.

use crate::channel;
use js_sys::Reflect;
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, Element, Worker};

thread_local! {
    /// The game in play as its crash save's details (JSON, `SaveMeta`); empty: none.
    static PLAYING: RefCell<String> = const { RefCell::new(String::new()) };
    /// The screen is up (the first stop is the one told).
    static SHOWN: Cell<bool> = const { Cell::new(false) };
    /// "Save and reload" waits for the sim's save.
    static SAVING: Cell<bool> = const { Cell::new(false) };
    /// The client's debug report (the request's body).
    static REPORT: RefCell<String> = const { RefCell::new(String::new()) };
}

/// The debug report the client made as it stopped.
pub fn report_body(body: String) {
    REPORT.with(|r| *r.borrow_mut() = body);
}

/// How long the sim worker has to give its save (ms).
const SAVE_WAIT_MS: i32 = 15_000;

const STYLE: &str = "
.crash{position:fixed;inset:0;display:grid;place-items:center;z-index:50;font:15px/1.4 Inter,system-ui,sans-serif}
.crash .scrim{position:absolute;inset:0;background:rgba(20,24,36,.38);backdrop-filter:blur(8px) saturate(.8)}
.crash .panel{position:relative;width:420px;max-width:calc(100vw - 32px);display:flex;flex-direction:column;gap:6px;
padding:28px 24px 22px;border-radius:28px;color:#f6f2ea;background:linear-gradient(180deg,rgba(22,27,38,.78),
rgba(14,18,26,.72));border:1px solid rgba(255,255,255,.14);box-shadow:0 40px 100px rgba(0,0,0,.4),inset 0 1px 0
rgba(255,255,255,.12);backdrop-filter:blur(26px) saturate(1.3)}
.crash h2{margin:0;padding:0 6px;font-size:22px;letter-spacing:-.02em}
.crash p{margin:0 0 8px;padding:0 6px;color:rgba(246,242,234,.78)}
.crash details{margin:0 0 10px;padding:0 6px;color:rgba(246,242,234,.6);font-size:13px}
.crash summary{cursor:pointer}
.crash .detail{margin:6px 0 0;padding:0;max-height:120px;overflow:auto;font-size:12px;white-space:pre-wrap;
word-break:break-word;user-select:text}
.crash .error{color:#ff9d8f}
.crash nav{display:flex;flex-direction:column;gap:4px;margin-top:6px}
.crash button{display:flex;align-items:center;height:54px;padding:0 18px;border:0;border-radius:16px;
background:transparent;color:#f6f2ea;font:600 17px Inter,system-ui,sans-serif;text-align:left;cursor:pointer}
.crash button:hover,.crash button:focus-visible{background:rgba(255,255,255,.12);outline:none}
.crash button.primary{height:60px;background:linear-gradient(180deg,#fff,#eef1f6);color:#121826}
.crash button:disabled{opacity:.4;cursor:default}
";

/// The game in play changed (the client's `ToShell::Playing`): what "Save and reload" writes.
pub fn playing(meta: String) {
    PLAYING.with(|p| *p.borrow_mut() = meta);
}

/// Whether the screen is up.
pub fn shown() -> bool {
    SHOWN.get()
}

fn el(document: &Document, tag: &str, class: &str, text: &str) -> Result<Element, JsValue> {
    let e = document.create_element(tag)?;
    if !class.is_empty() {
        e.set_class_name(class);
    }
    if !text.is_empty() {
        e.set_text_content(Some(text));
    }
    Ok(e)
}

fn reload() {
    if let Some(window) = web_sys::window() {
        let _ = window.location().reload();
    }
}

/// The client stopped with `why`: the screen, once. `sim` is told to save now (as on `pagehide`);
/// its answer is kept for "Save and reload".
pub fn show(document: &Document, sim: &Worker, why: &str) {
    if SHOWN.replace(true) {
        return;
    }
    web_sys::console::error_1(&format!("[shell] the game stopped: {why}").into());
    if let Err(err) = build(document, sim, why) {
        // (No DOM to be had: the plain words at least.)
        web_sys::console::error_2(&"[shell] the crash screen".into(), &err);
        crate::boot::refuse(document, &format!("The game stopped: {why}"));
    }
}

fn build(document: &Document, sim: &Worker, why: &str) -> Result<(), JsValue> {
    let body = document.body().ok_or("no body")?;
    let style = document.create_element("style")?;
    style.set_text_content(Some(STYLE));
    body.append_child(&style)?;
    let gpu = why.contains("graphics device was lost");
    let start = why.starts_with("WebGPU is required");
    let can_save = !start && PLAYING.with(|p| !p.borrow().is_empty());
    let (title, text) = match () {
        _ if start => (
            "This browser can't draw the game",
            "The game needs WebGPU, and this browser has none here. Play in desktop Chrome, Edge, Brave or Firefox, with hardware acceleration on.",
        ),
        _ if gpu && can_save => (
            "Graphics were reset",
            "Your graphics card was reset, so the picture can't go on. Your game still runs: save it and reload to carry on.",
        ),
        _ if gpu => (
            "Graphics were reset",
            "Your graphics card was reset, so the picture can't go on. Reload to carry on.",
        ),
        _ if can_save => (
            "The picture stopped because of an error",
            "Your game still runs: save it and reload to carry on.",
        ),
        _ => (
            "The game stopped because of an error",
            "Your last save is safe.",
        ),
    };
    let root = el(document, "div", "crash", "")?;
    let scrim = el(document, "div", "scrim", "")?;
    root.append_child(&scrim)?;
    let panel = el(document, "div", "panel", "")?;
    panel.set_attribute("role", "alertdialog")?;
    panel.set_attribute("aria-modal", "true")?;
    panel.set_attribute("aria-labelledby", "crash-title")?;
    panel.set_attribute("aria-describedby", "crash-text")?;
    let h2 = el(document, "h2", "", title)?;
    h2.set_id("crash-title");
    let p = el(document, "p", "", text)?;
    p.set_id("crash-text");
    panel.append_child(&h2)?;
    panel.append_child(&p)?;
    if !why.is_empty() {
        let details = el(document, "details", "", "")?;
        let (summary, detail) = (
            el(document, "summary", "", "What happened")?,
            el(document, "p", "detail", why)?,
        );
        details.append_child(&summary)?;
        details.append_child(&detail)?;
        panel.append_child(&details)?;
    }
    let error = el(document, "p", "error", "")?;
    error.set_attribute("hidden", "")?;
    panel.append_child(&error)?;
    let nav = el(document, "nav", "", "")?;
    let button = |label: &str, primary: bool, act: Box<dyn Fn()>| -> Result<Element, JsValue> {
        let b = el(
            document,
            "button",
            if primary { "primary" } else { "" },
            label,
        )?;
        let on = Closure::<dyn Fn()>::new(act);
        b.add_event_listener_with_callback("click", on.as_ref().unchecked_ref())?;
        // (The screen lives as long as the page.)
        on.forget();
        nav.append_child(&b)?;
        Ok(b)
    };
    if can_save {
        let save = el(document, "button", "primary", "Save and reload")?;
        let again = button("Reload without saving", false, Box::new(reload))?;
        let (sim, label, other, said) = (sim.clone(), save.clone(), again.clone(), error.clone());
        let on = Closure::<dyn Fn()>::new(move || {
            if SAVING.replace(true) {
                return;
            }
            label.set_text_content(Some("Saving…"));
            let _ = label.set_attribute("disabled", "");
            let _ = other.set_attribute("disabled", "");
            let _ = said.set_attribute("hidden", "");
            let meta = PLAYING.with(|p| p.borrow().clone());
            channel::save_now(&sim, "crash", Some(&meta));
            let (label, other, said) = (label.clone(), other.clone(), said.clone());
            let late = Closure::once_into_js(move || {
                if SAVING.replace(false) {
                    failed(&label, &other, &said, "the game did not answer");
                }
            });
            if let Some(window) = web_sys::window() {
                let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
                    late.unchecked_ref(),
                    SAVE_WAIT_MS,
                );
            }
        });
        save.add_event_listener_with_callback("click", on.as_ref().unchecked_ref())?;
        on.forget();
        nav.insert_before(&save, Some(&again))?;
        save.unchecked_ref::<web_sys::HtmlElement>().focus()?;
    } else {
        let only = button("Reload", true, Box::new(reload))?;
        only.unchecked_ref::<web_sys::HtmlElement>().focus()?;
    }
    button("Save a debug report", false, Box::new(report))?;
    panel.append_child(&nav)?;
    root.append_child(&panel)?;
    body.append_child(&root)?;
    // (The loading screen's words, if still there, are under it: gone.)
    if let Some(boot) = document.get_element_by_id("boot") {
        boot.remove();
    }
    Ok(())
}

fn failed(label: &Element, other: &Element, said: &Element, why: &str) {
    label.set_text_content(Some("Save and reload"));
    let _ = label.remove_attribute("disabled");
    let _ = other.remove_attribute("disabled");
    said.set_text_content(Some(&format!("Saving failed: {why}")));
    let _ = said.remove_attribute("hidden");
}

/// The sim worker's answer to `saveNow` (`{ type: "saved", error? }`): the page reloaded once it wrote the save,
/// when "Save and reload" asked for it.
pub fn saved(message: &JsValue) {
    if !SAVING.replace(false) {
        return;
    }
    let error = Reflect::get(message, &"error".into())
        .ok()
        .and_then(|d| d.as_string());
    let Some(why) = error else {
        return reload();
    };
    let Some(document) = web_sys::window().and_then(|w| w.document()) else {
        return;
    };
    let find = |q: &str| document.query_selector(q).ok().flatten();
    if let (Some(label), Some(other), Some(said)) = (
        find(".crash button.primary"),
        find(".crash nav button:not(.primary)"),
        find(".crash .error"),
    ) {
        failed(&label, &other, &said, &why);
    }
}

/// The client's report kept by the dev server, else downloaded ("Save a debug report", F8: `events.rs`); where it
/// went, or why not, said on the screen.
pub fn report() {
    let body = REPORT.with(|r| r.borrow().clone());
    let Some(said) =
        web_sys::window().and_then(|w| w.document()?.query_selector(".crash .error").ok()?)
    else {
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let kept = async {
            let init = js_sys::Object::new();
            Reflect::set(&init, &"method".into(), &"POST".into())?;
            Reflect::set(&init, &"body".into(), &body.as_str().into())?;
            let global = js_sys::global();
            let fetch: js_sys::Function = Reflect::get(&global, &"fetch".into())?.dyn_into()?;
            let sent: js_sys::Promise = fetch
                .call2(&global, &"/__debug/report".into(), &init)?
                .dyn_into()?;
            // (No dev server: refused, no JSON, or no `path` in it.)
            let r: web_sys::Response = JsFuture::from(sent).await?.dyn_into()?;
            if !r.ok() {
                return Ok(JsValue::UNDEFINED);
            }
            Reflect::get(&JsFuture::from(r.json()?).await?, &"path".into())
        };
        // (Without one, the published site, the player keeps it: a download to attach to an issue.)
        let text = match kept.await.map(|p| p.as_string()) {
            Ok(Some(path)) => format!("Debug report saved: {path}"),
            // (The client stopped without one, a trap with no panic first: an empty file is nothing to attach.)
            _ if body.is_empty() => {
                "Couldn't save a debug report: the game stopped before making one".into()
            }
            _ => {
                let time = String::from(js_sys::Date::new_0().to_iso_string());
                let (name, said) = client_web::worker::report_download(&time);
                let window = web_sys::window();
                match window.as_ref().and_then(|w| Some((w, w.document()?))) {
                    Some((w, d)) if channel::download(w, &d, &name, &body).is_ok() => {
                        format!("Debug report saved: {said}")
                    }
                    _ => "Couldn't save the debug report".into(),
                }
            }
        };
        said.set_text_content(Some(&text));
        let _ = said.remove_attribute("hidden");
    });
}
