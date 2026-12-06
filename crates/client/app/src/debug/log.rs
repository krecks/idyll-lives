//! The client thread's recent warnings and errors (`web/src/debug/log.ts`), for debug reports and the dev play log:
//! `console.warn` and `console.error` of this thread wrapped (every `web_sys::console` call of the client goes through
//! them), its uncaught errors and rejected promises, and the client's own fatal error (`main_loop::fatal`). The page's
//! and the other workers' consoles are their own: the sim's failures reach the client as its errors (A-03).

use client_web::worker;
use js_sys::{Array, Function, Reflect};
use serde_json::{Value, json};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;

/// Entries kept, and the longest text kept of one (the TS's).
const MAX_ENTRIES: usize = 200;
const MAX_TEXT: usize = 2000;

/// One entry: ms on this thread's clock, `error | warn | uncaught | rejection | fatal`, the text.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub t: f64,
    pub level: &'static str,
    pub text: String,
}

impl Entry {
    pub fn json(&self) -> Value {
        json!({ "t": self.t.round(), "level": self.level, "text": self.text })
    }
}

type Watcher = Box<dyn Fn(&Entry)>;

thread_local! {
    static ENTRIES: RefCell<Vec<Entry>> = const { RefCell::new(Vec::new()) };
    static WATCHERS: RefCell<Vec<Watcher>> = const { RefCell::new(Vec::new()) };
}

/// An entry kept (the oldest dropped past `MAX_ENTRIES`) and told to the watchers.
pub fn push(level: &'static str, text: &str) {
    let cut = text
        .char_indices()
        .nth(MAX_TEXT)
        .map_or(text.len(), |(i, _)| i);
    let entry = Entry {
        t: worker::now() - worker::time_origin(),
        level,
        text: text[..cut].to_string(),
    };
    ENTRIES.with_borrow_mut(|e| {
        e.push(entry.clone());
        if e.len() > MAX_ENTRIES {
            e.remove(0);
        }
    });
    // (A watcher that logs would come back here: it is called with the list let go.)
    WATCHERS.with_borrow(|w| w.iter().for_each(|f| f(&entry)));
}

/// Calls `f` with every entry from now on (the dev play log).
pub fn watch(f: impl Fn(&Entry) + 'static) {
    WATCHERS.with_borrow_mut(|w| w.push(Box::new(f)));
}

/// The entries kept, oldest first, as a report has them.
pub fn recent() -> Value {
    ENTRIES.with_borrow(|e| e.iter().map(Entry::json).collect())
}

/// A logged value as text: a string as it is, an `Error` with its stack, anything else as JSON (else `String(v)`).
fn describe(v: &JsValue) -> String {
    if let Some(s) = v.as_string() {
        return s;
    }
    if let Some(e) = v.dyn_ref::<js_sys::Error>() {
        let stack = worker::get(e, "stack")
            .as_string()
            .map(|s| format!("\n{s}"))
            .unwrap_or_default();
        return format!(
            "{}: {}{stack}",
            String::from(e.name()),
            String::from(e.message())
        );
    }
    js_sys::JSON::stringify(v)
        .ok()
        .and_then(|s| s.as_string())
        .unwrap_or_else(|| format!("{v:?}"))
}

/// Wraps this thread's `console.warn` and `console.error` (once) and listens for its uncaught errors and rejections.
pub fn install() {
    thread_local!(static DONE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if DONE.replace(true) {
        return;
    }
    let global = js_sys::global();
    let console = worker::get(&global, "console");
    for level in ["warn", "error"] {
        let Ok(original) = worker::get(&console, level).dyn_into::<Function>() else {
            continue;
        };
        let this = console.clone();
        // (The client logs one to three values a call; a closure has a fixed arity, the missing ones undefined.)
        let wrapped = Closure::<dyn Fn(JsValue, JsValue, JsValue)>::new(
            move |a: JsValue, b: JsValue, c: JsValue| {
                let mut parts = vec![a, b, c];
                while parts.len() > 1 && parts.last().is_some_and(JsValue::is_undefined) {
                    parts.pop();
                }
                let text: Vec<String> = parts.iter().map(describe).collect();
                push(level, &text.join(" "));
                let _ = original.apply(&this, &parts.into_iter().collect::<Array>());
            },
        );
        let _ = Reflect::set(&console, &level.into(), wrapped.as_ref());
        wrapped.forget();
    }
    for (event, level, field) in [
        ("error", "uncaught", "error"),
        ("unhandledrejection", "rejection", "reason"),
    ] {
        let heard = Closure::<dyn Fn(JsValue)>::new(move |e: JsValue| {
            let v = worker::get(&e, field);
            let v = if v.is_undefined() || v.is_null() {
                worker::get(&e, "message")
            } else {
                v
            };
            push(level, &describe(&v));
        });
        if let Ok(add) = worker::get(&global, "addEventListener").dyn_into::<Function>() {
            let _ = add.call2(&global, &event.into(), heard.as_ref());
        }
        heard.forget();
    }
}
