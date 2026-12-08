//! Start-up (RUST-PLAN.md 1.3, 1.5): isolation first (the client needs `SharedArrayBuffer`; OD-5, no second path),
//! then the canvas, the threads (`channel.rs`: the modules compiled while they download, the sim worker, the client)
//! and the page's listeners (`events.rs`). The loading bar in `rs/index.html` shows the steps.

use crate::{channel, events};
use js_sys::Reflect;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, Window};

/// The URL parameter counting reloads made for isolation (a hard reload bypasses the service worker, so a
/// `sessionStorage` flag would refuse wrongly).
const TRIES: &str = "isolate";
/// Reloads tried before the page says it cannot run.
const MAX_TRIES: u32 = 2;

pub async fn run(files: JsValue) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    if !supported(&window.navigator().user_agent().unwrap_or_default()) {
        // Before any GPU device: Chromium's and Firefox's WebGPU only (owner 2026-12-05; WebKit's hung the machine's GPU).
        refuse(
            &document,
            "This browser is not supported. Please play in Chrome, Edge, Brave or Firefox.",
        );
        return Ok(());
    }
    bar(&document, 0.1);
    if !isolated(&window) {
        return isolate(&window, &document).await;
    }
    forget_tries(&window)?;
    web_sys::console::log_1(&"[shell] alive, isolated: true".into());
    bar(&document, 0.3);

    // (`?thread=main`: the client on this thread instead of in its worker.)
    let url = web_sys::Url::new(&window.location().href()?)?;
    let main = url.search_params().get("thread").as_deref() == Some("main");
    let files = channel::files(&files, &document)?;
    let canvas = events::canvas(&document)?;
    let threads = channel::open(&window, &document, &canvas, &files, main).await?;
    crate::sound::init(&window, &files, &threads.link);
    events::listen(
        &window,
        &document,
        &canvas,
        &threads.link,
        &threads.rules,
        &threads.sim,
    )
}

/// Not isolated yet: the isolation service worker registered, then one more load under it; at most `MAX_TRIES`.
/// Without a service worker, or once the tries are spent, a plain screen says why.
async fn isolate(window: &Window, document: &Document) -> Result<(), JsValue> {
    let navigator = window.navigator();
    if !Reflect::has(&navigator, &"serviceWorker".into())? {
        refuse(
            document,
            "This browser has no service workers here (a private window, or not https), and the game needs one to run.",
        );
        return Ok(());
    }
    let workers = navigator.service_worker();
    // (The page's own folder: the site's root, so the worker's scope covers it under any base.)
    let script =
        web_sys::Url::new_with_base("isolation-sw.js", &document.base_uri()?.unwrap_or_default())?;
    if let Err(err) = JsFuture::from(workers.register(&script.href())).await {
        web_sys::console::warn_2(&"[shell] service worker not registered".into(), &err);
        refuse(
            document,
            "The game's service worker could not be registered, and the game needs it to run.",
        );
        return Ok(());
    }
    let url = web_sys::Url::new(&window.location().href()?)?;
    let tries: u32 = url
        .search_params()
        .get(TRIES)
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    if workers.controller().is_some() || tries >= MAX_TRIES {
        refuse(
            document,
            "This browser would not isolate the page (cross-origin isolation), and the game needs it to run.",
        );
        return Ok(());
    }
    bar(document, 0.2);
    JsFuture::from(workers.ready()?).await?;
    url.search_params().set(TRIES, &(tries + 1).to_string());
    window.location().replace(&url.href())
}

/// Chromium's browsers (Chrome, Edge, Brave, Opera) say `Chrome/`, desktop and Android Firefox `Firefox/`; Safari and
/// every iOS browser (`CriOS/`, `FxiOS/`: WebKit underneath) say neither.
fn supported(user_agent: &str) -> bool {
    user_agent.contains("Chrome/") || user_agent.contains("Firefox/")
}

#[cfg(test)]
#[test]
fn only_chromium_and_firefox_are_let_in() {
    assert!(supported(
        "Mozilla/5.0 (Macintosh) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/156.0 Safari/537.36 Edg/156.0"
    ));
    assert!(!supported(
        "Mozilla/5.0 (Macintosh) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/27.2 Safari/605.1.15"
    ));
    assert!(supported(
        "Mozilla/5.0 (Macintosh; rv:161.0) Gecko/20100101 Firefox/161.0"
    ));
    assert!(!supported(
        "Mozilla/5.0 (iPhone) AppleWebKit/605.1.15 (KHTML, like Gecko) CriOS/156.0 Mobile/15E148 Safari/604.1"
    ));
}

/// `crossOriginIsolated` (web-sys has no getter for it on `Window`).
fn isolated(window: &Window) -> bool {
    Reflect::get(window, &"crossOriginIsolated".into())
        .ok()
        .and_then(|v| v.as_bool())
        == Some(true)
}

/// The tries counted in the URL let go once isolated, so a later reload (the worker evicted) may try again.
fn forget_tries(window: &Window) -> Result<(), JsValue> {
    let url = web_sys::Url::new(&window.location().href()?)?;
    if url.search_params().has(TRIES) {
        url.search_params().delete(TRIES);
        window
            .history()?
            .replace_state_with_url(&JsValue::NULL, "", Some(&url.href()))?;
    }
    Ok(())
}

/// The loading bar at `done` (0 to 1).
pub(crate) fn bar(document: &Document, done: f64) {
    if let Some(bar) = document.get_element_by_id("bar") {
        let _ = bar
            .unchecked_into::<web_sys::HtmlElement>()
            .style()
            .set_property("width", &format!("{}%", done * 100.0));
    }
}

/// The plain screen that says why the game cannot start, or go on.
pub(crate) fn refuse(document: &Document, why: &str) {
    web_sys::console::error_1(&format!("[shell] {why}").into());
    if let Some(boot) = document.get_element_by_id("boot") {
        boot.set_class_name("refused");
    }
    if let Some(say) = document.get_element_by_id("say") {
        say.set_text_content(Some(why));
    }
}
