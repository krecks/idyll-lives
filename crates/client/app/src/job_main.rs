//! A job worker (RUST-PLAN.md 1.1, A-04): the client's module again, started by `client_web::jobs::Jobs` on need. It
//! reads the content blob once, then runs the jobs its port brings, in turn: each answered by id, cancelled at its
//! next pass once its flag is set (`client_web::jobs::Pass`). A panic says which job it was on before the instance
//! goes (the client sends the jobs behind to a fresh worker).
//!
//! The jobs by kind are in `run`: the packages that own them add theirs (town jobs G-09, the land's render data
//! S-07, sound synthesis AU).

use client_base::content_index::Content;
use client_web::jobs::{self, Ask, Pass, Ran, Reply, Stop};
use client_web::worker;
use js_sys::{Int32Array, SharedArrayBuffer, Uint8Array};
use std::cell::{Cell, RefCell};
use wasm_bindgen::prelude::*;
use web_sys::{MessageEvent, MessagePort};

thread_local! {
    static PORT: RefCell<Option<MessagePort>> = const { RefCell::new(None) };
    /// The ask being run (0: none, or a post).
    static ON: Cell<u32> = const { Cell::new(0) };
}

fn say(reply: &Reply) {
    let (message, moved) = reply.to_js();
    PORT.with(|p| {
        if let Some(port) = &*p.borrow() {
            let _ = port.post_message_with_transferable(&message, &moved);
        }
    });
}

/// The job of `kind`, run on `input`.
fn run(kind: &str, pass: &mut Pass, input: &[u8]) -> Result<Vec<u8>, Stop> {
    match kind {
        "sound" => sound(input),
        "town" => client_game::jobs::work(pass, input),
        "town-templates" => client_game::jobs::keep_templates(pass, input),
        // (A big world's grass field's land part, while the client builds the rest of the lot: U-07T.)
        "land-grass" => client_scene::nature::render_data::grass_job(input).map_err(Stop::Failed),
        "land-shade" => client_render::ground::shade_job(input).map_err(Stop::Failed),
        // (A lot's model files, read while the client builds the rest of the lot.)
        "model-read" => client_render::assets::model::read_job(input).map_err(Stop::Failed),
        #[cfg(feature = "bench")]
        "probe" => probe(pass, input),
        _ => {
            let _ = (pass, input);
            Err(Stop::Failed(format!("{kind}: no such job")))
        }
    }
}

/// A sound made (AU-03): `input` is the context's sample rate (an f32, little-endian) and the sound's key
/// (`client_audio::made::Want`); the answer its channels as `Want::made_bytes` writes them.
fn sound(input: &[u8]) -> Result<Vec<u8>, Stop> {
    let (rate, key) = input
        .split_first_chunk::<4>()
        .ok_or_else(|| Stop::Failed("sound: no rate".into()))?;
    let key = std::str::from_utf8(key).map_err(|e| Stop::Failed(e.to_string()))?;
    let rate = f64::from(f32::from_le_bytes(*rate));
    client_audio::made::Want::from_key(key)
        .made_bytes(rate)
        .ok_or_else(|| Stop::Failed(format!("sound: no sound {key}")))
}

/// `?probe=jobs`'s job (`main_loop/jobs_probe.rs`): `passes` passes of `ms` busy milliseconds each, a note after
/// each when `notes`; `panic`: it panics; `content`: it answers with how many career categories the content has.
#[cfg(feature = "bench")]
fn probe(pass: &mut Pass, input: &[u8]) -> Result<Vec<u8>, Stop> {
    let asked: serde_json::Value =
        serde_json::from_slice(input).map_err(|e| Stop::Failed(e.to_string()))?;
    let num = |key: &str| asked[key].as_f64().unwrap_or(0.0);
    assert!(asked["panic"] != true, "the probe was asked to panic");
    for i in 0..num("passes") as u32 {
        pass.step()?;
        let until = worker::now() + num("ms");
        while worker::now() < until {}
        if asked["notes"] == true {
            pass.note(&i.to_le_bytes());
        }
    }
    let careers = match asked["content"] == true {
        true => pass.content()?.career_categories.len(),
        false => 0,
    };
    let answer = serde_json::json!({ "passes": pass.passes(), "careers": careers });
    Ok(answer.to_string().into_bytes())
}

fn content(blob: &JsValue) -> Result<Option<Content>, String> {
    let Some(blob) = blob.dyn_ref::<SharedArrayBuffer>() else {
        return Ok(None);
    };
    let json = String::from_utf8(Uint8Array::new(blob).to_vec()).map_err(|e| e.to_string())?;
    Content::new(&json).map(Some).map_err(|e| e.to_string())
}

fn wasm_bytes() -> f64 {
    wasm_bindgen::memory()
        .dyn_into::<js_sys::WebAssembly::Memory>()
        .map_or(0.0, |m| {
            m.buffer()
                .unchecked_into::<js_sys::ArrayBuffer>()
                .byte_length() as f64
        })
}

/// A job worker's entry: the generated `job-worker` script calls it with its first message (`{ module, port,
/// cancel, content? }`, `Jobs::web`).
#[wasm_bindgen]
pub fn job_main(start: JsValue) -> Result<(), JsValue> {
    let port: MessagePort = worker::get(&start, "port").dyn_into()?;
    let flags = Int32Array::new(&worker::get(&start, "cancel"));
    PORT.with(|p| *p.borrow_mut() = Some(port.clone()));
    // (A panic aborts: the client hears which job it was on, then the worker's error.)
    std::panic::set_hook(Box::new(|info| {
        let id = ON.with(Cell::get);
        say(&Reply::Crashed {
            id,
            message: info.to_string(),
        });
    }));
    let isolated = worker::isolated();
    web_sys::console::log_1(&format!("[job] alive, isolated: {isolated}").into());
    let t0 = worker::now();
    let content = match content(&worker::get(&start, "content")) {
        Ok(content) => content,
        Err(why) => {
            // (Every job would fail: the client fails them all at once.)
            say(&Reply::Broken(format!("the content would not load: {why}")));
            return Ok(());
        }
    };
    let content_ms = worker::now() - t0;
    say(&Reply::Alive {
        isolated,
        content_ms,
        memory: wasm_bytes(),
    });
    let heard = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        let Some(Ask { id, kind, input }) = Ask::from_js(&e.data()) else {
            return;
        };
        let cancelled = || jobs::is_cancelled(&flags, id);
        let note = |note: &[u8]| {
            let note = note.to_vec();
            say(&Reply::Note { id, note })
        };
        let mut pass = Pass::new(&cancelled, &note, content.as_ref());
        ON.with(|on| on.set(id));
        let started = worker::now();
        let result = match cancelled() {
            true => Err(Stop::Cancelled),
            false => run(&kind, &mut pass, &input),
        };
        ON.with(|on| on.set(0));
        let ran = Ran {
            started,
            ms: worker::now() - started,
            passes: pass.passes(),
        };
        let reply = match (id, result) {
            (0, Err(Stop::Failed(why))) => {
                return web_sys::console::warn_1(&format!("[job] {kind}: {why}").into());
            }
            (0, _) => return,
            (_, Ok(output)) => Reply::Answer { id, output, ran },
            (_, Err(Stop::Cancelled)) => Reply::Cancelled { id, ran },
            (_, Err(Stop::Failed(message))) => Reply::Error { id, message, ran },
        };
        say(&reply);
    });
    port.set_onmessage(Some(heard.as_ref().unchecked_ref()));
    // (The worker lives as long as its job loop.)
    heard.forget();
    Ok(())
}
