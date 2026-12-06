//! The bench builds' `window.__*` hooks on the page (RUST-PLAN.md 1.2, `render-plan/hooks.md`). The client names
//! them (`ToShell::Hooks`); each becomes a function on `window` (or a method of `window.__bench`...) that posts the
//! call to the client and returns a Promise answered by id (`ToShell::Answer`): the tools act and then read, and
//! every time is taken in the client's thread. Values the tools poll without arguments (`__benchReady`) are set on
//! `window` as the client says (`ToShell::Mirror`). A release client names none, so the page has none.

use client_web::worker::{Link, ToClient};
use js_sys::{Array, Function, JSON, Object, Promise, Reflect};
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

/// Arguments a hook takes at most (`__land.stroke(tool, points, radius, strength, height, dt)`).
const MOST_ARGS: usize = 6;

thread_local! {
    /// The calls not answered yet: their Promise's resolve and reject.
    static WAITING: RefCell<BTreeMap<u32, (Function, Function)>> = const { RefCell::new(BTreeMap::new()) };
    static NEXT: Cell<u32> = const { Cell::new(1) };
    /// Why the client stopped (`fail_all`): a call made after it is refused at once, not left waiting.
    static STOPPED: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// The hooks put up: `names` as `__x` (a function) or `__x.method` (a method of the object `window.__x`).
pub fn install(link: &Link, names: &[String]) {
    let Some(window) = web_sys::window() else {
        return;
    };
    for name in names {
        let (on, key): (JsValue, &str) = match name.split_once('.') {
            Some((object, method)) => {
                let made = Reflect::get(&window, &object.into())
                    .ok()
                    .filter(JsValue::is_object)
                    .unwrap_or_else(|| {
                        let o: JsValue = Object::new().into();
                        let _ = Reflect::set(&window, &object.into(), &o);
                        o
                    });
                (made, method)
            }
            None => (window.clone().into(), name.as_str()),
        };
        let (link, called) = (link.clone(), name.clone());
        let hook =
            Closure::<dyn Fn(JsValue, JsValue, JsValue, JsValue, JsValue, JsValue) -> Promise>::new(
                move |a: JsValue, b: JsValue, c: JsValue, d: JsValue, e: JsValue, f: JsValue| {
                    call(&link, &called, [a, b, c, d, e, f])
                },
            );
        let _ = Reflect::set(&on, &key.into(), hook.as_ref());
        // (The page keeps its hooks as long as it lives.)
        hook.forget();
    }
}

/// One call: posted with the arguments given (trailing `undefined`s dropped) as JSON; its Promise.
fn call(link: &Link, name: &str, given: [JsValue; MOST_ARGS]) -> Promise {
    let count = given
        .iter()
        .rposition(|a| !a.is_undefined())
        .map_or(0, |at| at + 1);
    let args: Array = given[..count].iter().collect();
    let args = match JSON::stringify(&args) {
        Ok(json) => String::from(json),
        Err(err) => return Promise::reject(&err),
    };
    if let Some(why) = STOPPED.with(|s| s.borrow().clone()) {
        return Promise::reject(&js_sys::Error::new(&why));
    }
    let id = NEXT.with(|next| next.replace(next.get().wrapping_add(1)));
    let promise = Promise::new(&mut |resolve, reject| {
        WAITING.with(|waiting| waiting.borrow_mut().insert(id, (resolve, reject)));
    });
    link.to_client(&ToClient::Hook {
        id,
        name: name.to_string(),
        args,
    });
    promise
}

/// The client's answer to call `id`.
pub fn answer(id: u32, ok: bool, json: &str) {
    let Some((resolve, reject)) = WAITING.with(|waiting| waiting.borrow_mut().remove(&id)) else {
        return;
    };
    if !ok {
        let _ = reject.call1(&JsValue::NULL, &js_sys::Error::new(json));
        return;
    }
    let value = if json.is_empty() {
        Ok(JsValue::UNDEFINED)
    } else {
        JSON::parse(json)
    };
    let _ = match value {
        Ok(value) => resolve.call1(&JsValue::NULL, &value),
        Err(err) => reject.call1(&JsValue::NULL, &err),
    };
}

/// `window[name]` set to the JSON value, or deleted (empty).
pub fn mirror(name: &str, json: &str) {
    let Some(window) = web_sys::window() else {
        return;
    };
    if json.is_empty() {
        let _ = Reflect::delete_property(&window, &name.into());
    } else if let Ok(value) = JSON::parse(json) {
        let _ = Reflect::set(&window, &name.into(), &value);
    }
}

/// The client stopped: every call still waiting fails, and every later one (a tool then reports the crash, not a
/// time-out).
pub fn fail_all(why: &str) {
    STOPPED.with(|s| *s.borrow_mut() = Some(why.to_string()));
    let waiting = WAITING.with(|waiting| std::mem::take(&mut *waiting.borrow_mut()));
    for (_, (_, reject)) in waiting {
        let _ = reject.call1(&JsValue::NULL, &js_sys::Error::new(why));
    }
}
