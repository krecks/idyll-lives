//! The Rust client's main-thread part (RUST-PLAN.md 1.1): the isolation check and reload, the loading bar, the
//! modules' streaming compile, the sim worker and the client (in its worker, or here with `?thread=main`), the DOM's
//! events and their rules, and what only the main thread has. Later: the text field and the ARIA mirror (U-01), the
//! crash screen (U-06). The service worker is its own small module (`client-sw`, A-08).
//! `rs/index.html`'s one generated line calls `shell_main`.

pub mod boot;
pub mod channel;
pub mod crash;
pub mod events;
pub mod hooks;
pub mod mirror;
pub mod rules;
pub mod sound;
pub mod textfield;

use wasm_bindgen::prelude::*;

/// The page's entry: `files` maps the plain name of every hashed file of the site (`client.wasm`,
/// `client-worker.js`, `sim.wasm`, `sim-worker.js`...) to its URL, as `cargo client-loader` wrote them into the page.
#[wasm_bindgen]
pub async fn shell_main(files: JsValue) -> Result<(), JsValue> {
    boot::run(files).await
}
