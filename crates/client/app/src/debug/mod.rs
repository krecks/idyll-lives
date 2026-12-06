//! The client's debugging aids that are not hooks (D-02): the recent warnings and errors (`log`), debug reports (F8,
//! `report`), what each thread does (`threads`, `__threads()`) and, in a `dev` build, the dev play log (`devlog`). All of them write through the dev server's
//! `/__debug/*` endpoints (`cargo serve`, `crates/tools/src/serve.rs`; Vite's `debugReports` plugin the same).

#[cfg(feature = "dev")]
pub mod devlog;
pub mod log;
pub mod report;
pub mod threads;

use client_web::worker;
use js_sys::{Function, Object, Promise};
use wasm_bindgen::JsCast;

/// POSTs `body` (JSON) to `path` on the page's origin with this thread's `fetch`; `keepalive` lets it outlive the
/// page (64 kB at most in flight). The promise of the `Response`, or None when there is no `fetch`.
pub fn post(path: &str, body: &str, keepalive: bool) -> Option<Promise> {
    let global = js_sys::global();
    let fetch: Function = worker::get(&global, "fetch").dyn_into().ok()?;
    let init = Object::new();
    let headers = Object::new();
    worker::set(&headers, "content-type", &"application/json".into());
    worker::set(&init, "method", &"POST".into());
    worker::set(&init, "body", &body.into());
    worker::set(&init, "headers", &headers);
    worker::set(&init, "keepalive", &keepalive.into());
    fetch
        .call2(&global, &path.into(), &init)
        .ok()?
        .dyn_into()
        .ok()
}

/// A perf span from `start` (`worker::now`'s clock) to now: `__perfReport().entries` and the dev play log's `perf`
/// lines (`hooks::spans`); nothing in a release build. `detail` is asked only when the span is kept.
pub fn span(name: &str, start: f64, detail: impl FnOnce() -> Option<String>) {
    #[cfg(any(feature = "bench", feature = "dev"))]
    crate::hooks::spans::record(name, start, worker::now() - start, detail());
    #[cfg(not(any(feature = "bench", feature = "dev")))]
    let _ = (name, start, detail);
}

/// `navigator.userAgent` and `navigator.hardwareConcurrency` of this thread (a worker has both).
pub fn navigator() -> (String, f64) {
    let n = worker::get(&js_sys::global(), "navigator");
    (
        worker::get(&n, "userAgent").as_string().unwrap_or_default(),
        worker::get(&n, "hardwareConcurrency")
            .as_f64()
            .unwrap_or(0.0),
    )
}
