//! The save slots' IndexedDB (RUST-PLAN.md 1.6 "Saves"), as `web/src/persistence/saves.ts` keeps them, so both
//! clients read the same saves: database `open-sims-wasm` version 2, store `saves` (whole records) and `meta` (the
//! same without `data`, so lists never read a game), key path `id`. One connection, dropped when the browser closes
//! it or another tab needs a newer version (then opened again on the next call); an open that another tab blocks is
//! refused with the TS's words. A transaction's result comes only once it has committed (a write that fails to
//! commit, storage full, is an error), and a transaction on a connection closed under it is tried again once.
//!
//! IndexedDB is on every thread: this runs in the client worker (and on the main thread with `?thread=main`).
//! Records cross as JavaScript objects: the details through JSON, the game's `data` as one string, never parsed.

use client_base::saves_rules::{DB_NAME, DB_VERSION, META, STORE, SaveMeta, SaveRecord};
use js_sys::{Array, Function, JSON, Object, Promise, Reflect};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    IdbCursorWithValue, IdbDatabase, IdbFactory, IdbObjectStoreParameters, IdbRequest,
    IdbTransaction, IdbTransactionMode,
};

/// An open an older tab blocks (it holds the saves and never lets go), as the TS says it.
pub const BLOCKED: &str =
    "Your saves are open in another tab of Idyll Lives. Close it to see them here.";

type Callback = Closure<dyn FnMut(web_sys::Event)>;

thread_local! {
    /// The connection being opened or open (`dbPromise`), and which open it is.
    static OPENING: RefCell<Option<(u32, Promise)>> = const { RefCell::new(None) };
    static OPENS: Cell<u32> = const { Cell::new(0) };
    /// The open connection's `close` and `versionchange` handlers.
    static WATCH: RefCell<Option<Callback>> = const { RefCell::new(None) };
}

/// A promise and its two ends.
fn deferred() -> (Promise, Function, Function) {
    let mut ends = None;
    let promise = Promise::new(&mut |resolve, reject| ends = Some((resolve, reject)));
    let (resolve, reject) = ends.expect("the executor runs at once");
    (promise, resolve, reject)
}

/// An error's words: a `DOMException`'s or an `Error`'s message, else the value as text.
pub fn message(error: &JsValue) -> String {
    Reflect::get(error, &"message".into())
        .ok()
        .and_then(|m| m.as_string())
        .or_else(|| error.as_string())
        .unwrap_or_else(|| format!("{error:?}"))
}

/// This open is no longer the one to use: the next call opens again.
fn lost(open: u32) {
    OPENING.with(|o| {
        let mut o = o.borrow_mut();
        if o.as_ref().is_some_and(|(n, _)| *n == open) {
            *o = None;
        }
    });
}

/// The connection (`db()`): the one open or being opened, else a new open.
fn db() -> Promise {
    if let Some((_, p)) = OPENING.with(|o| o.borrow().clone()) {
        return p;
    }
    let open = OPENS.with(|n| {
        n.set(n.get() + 1);
        n.get()
    });
    let (promise, resolve, reject) = deferred();
    OPENING.with(|o| *o.borrow_mut() = Some((open, promise.clone())));
    let factory = Reflect::get(&js_sys::global(), &"indexedDB".into())
        .ok()
        .and_then(|f| f.dyn_into::<IdbFactory>().ok());
    let request = match factory.map(|f| f.open_with_u32(DB_NAME, DB_VERSION)) {
        Some(Ok(r)) => r,
        Some(Err(e)) => return refused(open, &reject, e, promise),
        None => return refused(open, &reject, "no save storage here".into(), promise),
    };
    // The upgrade's cursor, kept while it walks.
    let walk: Rc<RefCell<Option<Callback>>> = Rc::default();
    let (req, walking) = (request.clone(), walk.clone());
    let (done, finished, _) = deferred();
    let handler = Callback::new(move |e: web_sys::Event| match e.type_().as_str() {
        "upgradeneeded" => {
            if let (Ok(conn), Some(tx)) = (req.result(), req.transaction())
                && let Err(err) = upgrade(&conn.unchecked_into(), &tx, &walking)
            {
                web_sys::console::warn_2(&"[saves] upgrade".into(), &err);
                tx.abort().ok();
            }
        }
        "success" => {
            let Ok(conn) = req.result().map(JsCast::unchecked_into::<IdbDatabase>) else {
                return;
            };
            let _ = finished.call0(&JsValue::NULL);
            // (A blocked open that went through after all, long refused: not the one to use.)
            if OPENING.with(|o| o.borrow().as_ref().map(|(n, _)| *n)) != Some(open) {
                conn.close();
                return;
            }
            // The browser closed it (storage cleared), or another tab needs a newer version: open again next time.
            let watched = conn.clone();
            let watch = Callback::new(move |e: web_sys::Event| {
                if e.type_() == "versionchange" {
                    watched.close();
                }
                lost(open);
            });
            conn.set_onclose(Some(watch.as_ref().unchecked_ref()));
            conn.set_onversionchange(Some(watch.as_ref().unchecked_ref()));
            WATCH.with(|w| *w.borrow_mut() = Some(watch));
            let _ = resolve.call1(&JsValue::NULL, &conn);
        }
        "error" => {
            let _ = finished.call0(&JsValue::NULL);
            lost(open);
            let why = req
                .error()
                .ok()
                .flatten()
                .map(|e| e.message())
                .unwrap_or_else(|| "could not open save storage".into());
            let _ = reject.call1(&JsValue::NULL, &why.into());
        }
        // An open tab of an older version holds the saves: ask again next time.
        "blocked" => {
            lost(open);
            let _ = reject.call1(&JsValue::NULL, &BLOCKED.into());
        }
        _ => {}
    });
    for event in ["upgradeneeded", "success", "error", "blocked"] {
        let _ = request.add_event_listener_with_callback(event, handler.as_ref().unchecked_ref());
    }
    // (The handlers live until the open succeeds or fails: a blocked one may still go through later.)
    wasm_bindgen_futures::spawn_local(async move {
        let _ = JsFuture::from(done).await;
        drop((handler, walk, request));
    });
    promise
}

fn refused(open: u32, reject: &Function, why: JsValue, promise: Promise) -> Promise {
    lost(open);
    let _ = reject.call1(&JsValue::NULL, &why);
    promise
}

fn key_path_id() -> IdbObjectStoreParameters {
    let p = IdbObjectStoreParameters::new();
    p.set_key_path(&"id".into());
    p
}

/// Creates the stores; from version 1, copies every record's details into `meta` (the records stay as they are).
fn upgrade(
    conn: &IdbDatabase,
    tx: &IdbTransaction,
    walk: &Rc<RefCell<Option<Callback>>>,
) -> Result<(), JsValue> {
    let names = conn.object_store_names();
    if !names.contains(STORE) {
        conn.create_object_store_with_optional_parameters(STORE, &key_path_id())?;
    }
    if names.contains(META) {
        return Ok(());
    }
    let meta = conn.create_object_store_with_optional_parameters(META, &key_path_id())?;
    let cursor: IdbRequest = tx.object_store(STORE)?.open_cursor()?;
    let at = cursor.clone();
    let step = Callback::new(move |_| {
        let Some(c) = at
            .result()
            .ok()
            .and_then(|c| c.dyn_into::<IdbCursorWithValue>().ok())
        else {
            return;
        };
        if let Ok(record) = c.value() {
            let _ = meta.put(&without_data(&record));
        }
        let _ = c.continue_();
    });
    cursor.set_onsuccess(Some(step.as_ref().unchecked_ref()));
    *walk.borrow_mut() = Some(step);
    Ok(())
}

/// A copy of a record without its `data` (`metaOf`: every other field kept).
fn without_data(record: &JsValue) -> Object {
    let meta = Object::assign(&Object::new(), record.unchecked_ref());
    let _ = Reflect::delete_property(&meta, &"data".into());
    meta
}

/// What a transaction's handlers hold until it ends (a request's own handler, `openedSave`'s).
pub type Keep = Option<Callback>;

/// Runs `op` in one transaction over `stores`; its request's result once the transaction has committed.
async fn run(
    mode: IdbTransactionMode,
    stores: &[&str],
    op: impl Fn(&IdbTransaction) -> Result<(Option<IdbRequest>, Keep), JsValue>,
) -> Result<JsValue, String> {
    let names: Array = stores.iter().map(|s| JsValue::from(*s)).collect();
    for retry in [true, false] {
        let conn: IdbDatabase = JsFuture::from(db())
            .await
            .map_err(|e| message(&e))?
            .unchecked_into();
        match conn.transaction_with_str_sequence_and_mode(&names, mode) {
            Ok(tx) => return settle(&tx, &op).await,
            // The connection closed under us: open it again, once.
            Err(err) => {
                OPENING.with(|o| *o.borrow_mut() = None);
                if !retry {
                    return Err(message(&err));
                }
            }
        }
    }
    unreachable!("the second try returns")
}

async fn settle(
    tx: &IdbTransaction,
    op: &impl Fn(&IdbTransaction) -> Result<(Option<IdbRequest>, Keep), JsValue>,
) -> Result<JsValue, String> {
    let (promise, resolve, reject) = deferred();
    let (request, keep) = op(tx).map_err(|e| message(&e))?;
    let (req, at) = (request.clone(), tx.clone());
    let handler = Callback::new(move |e: web_sys::Event| {
        let req_error = || req.as_ref().and_then(|r| r.error().ok().flatten());
        match e.type_().as_str() {
            "complete" => {
                let result = req.as_ref().and_then(|r| r.result().ok());
                let _ = resolve.call1(&JsValue::NULL, &result.unwrap_or(JsValue::UNDEFINED));
            }
            "error" => {
                let why = at.error().or_else(req_error).map(|e| e.message());
                let why = why.unwrap_or_else(|| "save storage error".into());
                let _ = reject.call1(&JsValue::NULL, &why.into());
            }
            _ => {
                let why = at.error().map(|e| e.message());
                let why = why.unwrap_or_else(|| "saving was cancelled".into());
                let _ = reject.call1(&JsValue::NULL, &why.into());
            }
        }
    });
    tx.set_oncomplete(Some(handler.as_ref().unchecked_ref()));
    tx.set_onerror(Some(handler.as_ref().unchecked_ref()));
    tx.set_onabort(Some(handler.as_ref().unchecked_ref()));
    let result = JsFuture::from(promise).await;
    tx.set_oncomplete(None);
    tx.set_onerror(None);
    tx.set_onabort(None);
    drop((handler, keep));
    result.map_err(|e| message(&e))
}

fn to_js<T: serde::Serialize>(value: &T) -> Result<JsValue, JsValue> {
    let text = serde_json::to_string(value).map_err(|e| JsValue::from(e.to_string()))?;
    JSON::parse(&text)
}

fn meta_from(value: &JsValue) -> Option<SaveMeta> {
    let text = JSON::stringify(value).ok()?.as_string()?;
    serde_json::from_str(&text).ok()
}

/// Every slot's details, newest first (a record this build cannot read is left out).
pub async fn list() -> Result<Vec<SaveMeta>, String> {
    let all = run(IdbTransactionMode::Readonly, &[META], |tx| {
        Ok((Some(tx.object_store(META)?.get_all()?), None))
    })
    .await?;
    let mut saves: Vec<SaveMeta> = Array::from(&all)
        .iter()
        .filter_map(|m| meta_from(&m))
        .collect();
    saves.sort_by(|a, b| b.saved_at.total_cmp(&a.saved_at));
    Ok(saves)
}

/// The whole slot, `None` if there is none.
pub async fn read(id: &str) -> Result<Option<SaveRecord>, String> {
    let key = JsValue::from(id);
    let record = run(IdbTransactionMode::Readonly, &[STORE], |tx| {
        Ok((Some(tx.object_store(STORE)?.get(&key)?), None))
    })
    .await?;
    if record.is_undefined() || record.is_null() {
        return Ok(None);
    }
    let data = Reflect::get(&record, &"data".into())
        .ok()
        .and_then(|d| d.as_string())
        .unwrap_or_default();
    let meta = meta_from(&without_data(&record)).ok_or("a save this version cannot read")?;
    Ok(Some(SaveRecord { meta, data }))
}

/// Writes the slot whole (both stores, one transaction).
pub async fn write(record: &SaveRecord) -> Result<(), String> {
    let meta = to_js(&record.meta).map_err(|e| message(&e))?;
    write_js(meta, &record.data).await
}

/// `write` of details already a JavaScript object (the shell's crash save: no serde on the main thread).
pub async fn write_js(meta: JsValue, data: &str) -> Result<(), String> {
    let whole = Object::assign(&Object::new(), meta.unchecked_ref());
    Reflect::set(&whole, &"data".into(), &data.into()).map_err(|e| message(&e))?;
    run(IdbTransactionMode::Readwrite, &[STORE, META], |tx| {
        tx.object_store(STORE)?.put(&whole)?;
        tx.object_store(META)?.put(&meta)?;
        Ok((None, None))
    })
    .await
    .map(drop)
}

pub async fn delete(id: &str) -> Result<(), String> {
    let key = JsValue::from(id);
    run(IdbTransactionMode::Readwrite, &[STORE, META], |tx| {
        tx.object_store(STORE)?.delete(&key)?;
        tx.object_store(META)?.delete(&key)?;
        Ok((None, None))
    })
    .await
    .map(drop)
}

/// The slot's details alone (a mark set on an unloadable save).
pub async fn put_meta(meta: &SaveMeta) -> Result<(), String> {
    let value = to_js(meta).map_err(|e| message(&e))?;
    run(IdbTransactionMode::Readwrite, &[META], |tx| {
        tx.object_store(META)?.put(&value)?;
        Ok((None, None))
    })
    .await
    .map(drop)
}

/// A save that opened: its stored details lose their marks (`tooNewFor`, `failedIn`), read and written in one
/// transaction (another tab may have saved into the slot since it was read). Details without a mark are left.
pub async fn clear_marks(id: &str) -> Result<(), String> {
    let key = JsValue::from(id);
    run(IdbTransactionMode::Readwrite, &[META], |tx| {
        let store = tx.object_store(META)?;
        let get = store.get(&key)?;
        let at = get.clone();
        let then = Callback::new(move |_| {
            let Ok(meta) = at.result() else { return };
            let marked = |k: &str| Reflect::get(&meta, &k.into()).is_ok_and(|v| !v.is_undefined());
            if !meta.is_object() || !(marked("tooNewFor") || marked("failedIn")) {
                return;
            }
            let _ = Reflect::delete_property(meta.unchecked_ref::<Object>(), &"tooNewFor".into());
            let _ = Reflect::delete_property(meta.unchecked_ref::<Object>(), &"failedIn".into());
            let _ = store.put(&meta);
        });
        get.set_onsuccess(Some(then.as_ref().unchecked_ref()));
        Ok((None, Some(then)))
    })
    .await
    .map(drop)
}
