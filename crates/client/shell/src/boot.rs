//! Start-up (RUST-PLAN.md 1.3, 1.5): isolation first (the client needs `SharedArrayBuffer`; OD-5, no second path),
//! then the client module compiled while it downloads and posted to the client worker. The loading bar in
//! `rs/index.html` shows the steps.

use js_sys::{Object, Reflect};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Document, Window, Worker, WorkerOptions, WorkerType};

/// The URL parameter counting reloads made for isolation (a hard reload bypasses the service worker, so a
/// `sessionStorage` flag would refuse wrongly).
const TRIES: &str = "isolate";
/// Reloads tried before the page says it cannot run.
const MAX_TRIES: u32 = 2;

pub async fn run(client_wasm: &str, client_worker: &str) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let document = window.document().ok_or("no document")?;
    bar(&document, 0.1);
    if !isolated(&window) {
        return isolate(&window, &document).await;
    }
    forget_tries(&window)?;
    web_sys::console::log_1(&"[shell] alive, isolated: true".into());
    bar(&document, 0.3);

    let download = JsFuture::from(window.fetch_with_str(client_wasm));
    let module = JsFuture::from(js_sys::WebAssembly::compile_streaming(
        &download.await?.into(),
    ))
    .await?;
    bar(&document, 0.8);

    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    let worker = Worker::new_with_options(client_worker, &options)?;
    let shown = document.clone();
    let heard =
        Closure::<dyn Fn(web_sys::MessageEvent)>::new(move |event: web_sys::MessageEvent| {
            let isolated = Reflect::get(&event.data(), &"isolated".into())
                .ok()
                .and_then(|v| v.as_bool());
            web_sys::console::log_1(
                &format!(
                    "[shell] client worker alive, isolated: {}",
                    isolated == Some(true)
                )
                .into(),
            );
            bar(&shown, 1.0);
        });
    worker.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    // (The shell lives as long as the page.)
    heard.forget();
    let start = Object::new();
    Reflect::set(&start, &"module".into(), &module)?;
    worker.post_message(&start)?;
    Ok(())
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
    let script = web_sys::Url::new_with_base(
        "../isolation-sw.js",
        &document.base_uri()?.unwrap_or_default(),
    )?;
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
fn bar(document: &Document, done: f64) {
    if let Some(bar) = document.get_element_by_id("bar") {
        let _ = bar
            .unchecked_into::<web_sys::HtmlElement>()
            .style()
            .set_property("width", &format!("{}%", done * 100.0));
    }
}

/// The plain screen that says why the game cannot start.
fn refuse(document: &Document, why: &str) {
    web_sys::console::error_1(&format!("[shell] {why}").into());
    if let Some(boot) = document.get_element_by_id("boot") {
        boot.set_class_name("refused");
    }
    if let Some(say) = document.get_element_by_id("say") {
        say.set_text_content(Some(why));
    }
}
