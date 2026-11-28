//! The Rust client's main-thread part (RUST-PLAN.md 1.1): the isolation check and reload, the loading bar, the
//! client module's streaming compile and the client worker. Later: DOM events and their rules (A-02), what only the
//! main thread has, the text field and the ARIA mirror (U-01), the crash screen (U-06), the service worker (A-08).
//! `rs/index.html`'s one generated line calls `shell_main`.

pub mod boot;
pub mod channel;
pub mod crash;
pub mod events;
pub mod hooks;
pub mod mirror;
pub mod rules;
pub mod sw;
pub mod textfield;

use wasm_bindgen::prelude::*;

/// The page's entry: `client_wasm` and `client_worker` are the hashed URLs of the client module and of the client
/// worker's generated script, as `cargo client-loader` wrote them into the page.
#[wasm_bindgen]
pub async fn shell_main(client_wasm: String, client_worker: String) -> Result<(), JsValue> {
    boot::run(&client_wasm, &client_worker).await
}
