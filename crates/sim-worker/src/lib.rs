//! The sim worker: sim-core stepped at 60 a second, snapshots into the shared triple buffer (written by A-03, RUST-PLAN.md 8.3).

use js_sys::Reflect;
use wasm_bindgen::prelude::*;

/// The sim worker's entry: the generated `sim-worker` script calls it with the shell's first message, whose
/// `client` is the `MessagePort` to the client. So far (A-02: the shell makes this worker and keeps it) it says it
/// is alive and whether its thread is isolated, to the console and to the shell as `{ alive: true, isolated }`, and
/// hears the shell's `{ type: "saveNow", why }` (the page is going, or the client stopped). The loop, the port's
/// protocol and the save itself are A-03's.
#[wasm_bindgen]
pub fn sim_main(_start: JsValue) -> Result<(), JsValue> {
    let scope: web_sys::DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    // (web-sys has no getter for `crossOriginIsolated` on a worker's scope.)
    let isolated = Reflect::get(&scope, &"crossOriginIsolated".into())?.as_bool() == Some(true);
    web_sys::console::log_1(&format!("[sim] alive, isolated: {isolated}").into());
    let heard = Closure::<dyn Fn(web_sys::MessageEvent)>::new(|event: web_sys::MessageEvent| {
        let field = |name: &str| {
            Reflect::get(&event.data(), &name.into())
                .ok()
                .and_then(|v| v.as_string())
        };
        if field("type").as_deref() == Some("saveNow") {
            let why = field("why").unwrap_or_default();
            web_sys::console::log_1(&format!("[sim] save now ({why})").into());
        }
    });
    scope.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    // (The worker lives as long as the page.)
    heard.forget();
    let said = js_sys::Object::new();
    Reflect::set(&said, &"alive".into(), &true.into())?;
    Reflect::set(&said, &"isolated".into(), &isolated.into())?;
    scope.post_message(&said)
}
