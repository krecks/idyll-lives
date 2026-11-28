//! The Rust client's module (RUST-PLAN.md 1.1): game layer, interface and renderer in the client worker. Entries:
//! `client_main` (the client worker) and `job_main` (a job worker, in `job_main.rs`). The generated worker scripts
//! (`cargo client-loader`) call them once the shell's compiled module is in.

#[cfg(feature = "bench")]
pub mod bench;
#[cfg(feature = "dev")]
pub mod debug;
#[cfg(feature = "dev")]
pub mod dev;
#[cfg(feature = "bench")]
pub mod hooks;
pub mod job_main;
pub mod main_loop;

use wasm_bindgen::prelude::*;

/// The client worker's entry: says it is alive and whether its thread is isolated (to the console and to the shell
/// as `{ alive: true, isolated }`), then runs the loop.
#[wasm_bindgen]
pub fn client_main() -> Result<(), JsValue> {
    let scope: web_sys::DedicatedWorkerGlobalScope = js_sys::global().unchecked_into();
    // (web-sys has no getter for `crossOriginIsolated` on a worker's scope.)
    let isolated =
        js_sys::Reflect::get(&scope, &"crossOriginIsolated".into())?.as_bool() == Some(true);
    web_sys::console::log_1(&format!("[client] alive, isolated: {isolated}").into());
    let said = js_sys::Object::new();
    js_sys::Reflect::set(&said, &"alive".into(), &true.into())?;
    js_sys::Reflect::set(&said, &"isolated".into(), &isolated.into())?;
    scope.post_message(&said)?;
    main_loop::run();
    Ok(())
}
