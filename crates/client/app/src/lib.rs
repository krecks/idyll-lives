//! The Rust client's module (RUST-PLAN.md 1.1): game layer, interface and renderer in the client worker. Entries:
//! `client_main` (the client: in its worker, or on the main thread) and `job_main` (a job worker, in `job_main.rs`).
//! The generated worker scripts (`cargo client-loader`) call them with their first message once the shell's compiled
//! module is in.

#[cfg(feature = "bench")]
pub mod bench;
pub mod browser_text;
pub mod debug;
#[cfg(feature = "dev")]
pub mod dev;
#[cfg(any(feature = "bench", feature = "dev"))]
pub mod hooks;
pub mod job_main;
/// Bench builds count every allocation (`__memCensus().alloc`, `__gameStats().frameAllocs`).
#[cfg(feature = "bench")]
#[global_allocator]
static ALLOC: hooks::spans::Counting = hooks::spans::Counting;
pub mod main_loop;

use wasm_bindgen::prelude::*;

/// The client's entry, in the client worker or on the main thread (`?thread=main`): `start` is the script's first
/// message (`client_web::worker::Start`). Says it is alive and whether its thread is isolated, then runs the loop.
#[wasm_bindgen]
pub fn client_main(start: JsValue) -> Result<(), JsValue> {
    main_loop::run(start)
}
