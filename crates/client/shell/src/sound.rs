//! The audio context (RUST-PLAN.md 1.2, 5 "Audio lifecycle"; AU-03): the main thread owns it, driven by the rules of
//! `client_audio::lifecycle` (the same ones the client mirrors). The first gesture makes it, inside the handler, and
//! resumes it, also after Safari's `interrupted`; a hidden tab suspends it, a shown one resumes it. Once the mixer's
//! node is connected the client gets the ring and the stage to write into (`ToClient::Sound`); the context's state
//! and its output latency are kept in the ring's header for the client's other thread to read.

use client_audio::lifecycle::{Action, Ctx, Lifecycle};
use client_web::audio::{
    self, CTX, CTX_CLOSED, CTX_INTERRUPTED, CTX_NONE, CTX_RUNNING, CTX_SUSPENDED, Ring,
};
use client_web::worker::{self, Link, ToClient};
use js_sys::Object;
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::spawn_local;
use web_sys::{AudioContext, Window};

struct Sound {
    life: Lifecycle,
    files: Object,
    link: Link,
    context: Option<AudioContext>,
    ring: Option<Ring>,
}

thread_local! {
    static SOUND: RefCell<Option<Sound>> = const { RefCell::new(None) };
}

fn with<T>(f: impl FnOnce(&mut Sound) -> T) -> Option<T> {
    SOUND.with(|s| s.borrow_mut().as_mut().map(f))
}

/// The page's audio: nothing is made until a gesture (at once on a page that has had one already).
pub fn init(window: &Window, files: &Object, link: &Link) {
    let sound = Sound {
        life: Lifecycle::new(worker::activated(window)),
        files: files.clone(),
        link: link.clone(),
        context: None,
        ring: None,
    };
    SOUND.with(|s| *s.borrow_mut() = Some(sound));
    run();
}

/// A press or a key: sound may start (or start again).
pub fn gesture() {
    with(|s| s.life.gesture());
    run();
}

/// The tab hidden or shown.
pub fn visibility(hidden: bool) {
    with(|s| s.life.visibility(hidden));
    run();
}

fn code(ctx: Ctx) -> i32 {
    match ctx {
        Ctx::None => CTX_NONE,
        Ctx::Suspended => CTX_SUSPENDED,
        Ctx::Running => CTX_RUNNING,
        Ctx::Interrupted => CTX_INTERRUPTED,
        Ctx::Closed => CTX_CLOSED,
    }
}

/// What the lifecycle says to do, done (inside the handler that asked: `resume` must be).
fn run() {
    for action in with(|s| s.life.drain()).unwrap_or_default() {
        match action {
            Action::Start => start(),
            Action::Resume => {
                if let Some(Some(c)) = with(|s| s.context.clone()) {
                    let _ = c.resume();
                }
            }
            Action::Suspend => {
                if let Some(Some(c)) = with(|s| s.context.clone()) {
                    let _ = c.suspend();
                }
            }
            // (The client sees the tab go hidden itself and ends its clips.)
            Action::Hide => {}
        }
    }
}

/// The context's state, told to the lifecycle and written where the client reads it.
fn changed() {
    let Some(Some(context)) = with(|s| s.context.clone()) else {
        return;
    };
    let ctx = Ctx::of(&format!("{:?}", context.state()).to_lowercase());
    with(|s| {
        s.life.state(ctx);
        if let Some(ring) = &s.ring {
            ring.set_word(CTX, code(ctx));
            ring.set_latency(latency(&context));
        }
    });
    run();
}

fn latency(context: &AudioContext) -> f64 {
    let n = |key: &str| {
        js_sys::Reflect::get(context, &key.into())
            .ok()
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0)
    };
    n("baseLatency") + n("outputLatency")
}

/// The context made (in the gesture's handler), resumed, and the mixer's node connected as the module comes in.
fn start() {
    let Ok(context) = audio::context() else {
        web_sys::console::warn_1(&"[shell] no Web Audio here: the game is silent".into());
        return;
    };
    let Some((files, link)) = with(|s| {
        s.context = Some(context.clone());
        (s.files.clone(), s.link.clone())
    }) else {
        return;
    };
    let on_change = Closure::<dyn Fn()>::new(changed);
    context.set_onstatechange(Some(on_change.as_ref().unchecked_ref()));
    on_change.forget();
    let _ = context.resume();
    changed();
    spawn_local(async move {
        let name = |key: &str| worker::get(&files, key).as_string().unwrap_or_default();
        let module = match audio::engine(&name("audio-engine.wasm")).await {
            Ok(m) => m,
            Err(e) => {
                return web_sys::console::warn_2(
                    &"[shell] the audio engine did not load".into(),
                    &e,
                );
            }
        };
        let out = match audio::connect(&context, &name("audio-worklet.js"), &module, None).await {
            Ok(o) => o,
            Err(e) => {
                return web_sys::console::warn_2(
                    &"[shell] the audio worklet did not start".into(),
                    &e,
                );
            }
        };
        link.to_client(&ToClient::Sound {
            ring: out.ring_buffer.clone().into(),
            stage: out.stage_buffer.clone().into(),
            rate: f64::from(context.sample_rate()),
        });
        with(|s| s.ring = Some(out.ring));
        changed();
        // The card's delay can change (a device plugged in): read again every second.
        let tick = Closure::<dyn Fn()>::new(changed);
        if let Some(window) = web_sys::window() {
            let _ = window.set_interval_with_callback_and_timeout_and_arguments_0(
                tick.as_ref().unchecked_ref(),
                1000,
            );
        }
        tick.forget();
    });
}
