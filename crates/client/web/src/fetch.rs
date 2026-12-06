//! `fetch` and gunzip through web-sys (RUST-PLAN.md 8.3, A-05): a response by priority with a stall timer, a file's
//! text, bytes through `DecompressionStream`, and the "a new version is out" flag a missing data file raises.

use std::cell::Cell;
use std::rc::Rc;

use js_sys::{Function, Object, Reflect, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{AbortController, ReadableStream, Request, RequestInit, Response};

#[wasm_bindgen]
extern "C" {
    /// (web-sys keeps it behind `web_sys_unstable_apis`, a flag the whole workspace would then build with.)
    type DecompressionStream;
    #[wasm_bindgen(constructor, catch)]
    fn new(format: &str) -> Result<DecompressionStream, JsValue>;
    #[wasm_bindgen(method, getter)]
    fn readable(this: &DecompressionStream) -> ReadableStream;
    #[wasm_bindgen(method, getter)]
    fn writable(this: &DecompressionStream) -> JsValue;
}

/// A nothing-arrived-for-this-long download (ms) is given up on.
pub const STALL_MS: i32 = 20_000;
/// The buffer a download reads into, over and over (bytes): nothing of a file is kept, only the cache is filled.
const READ_BYTES: u32 = 256 * 1024;

/// Why a download failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FetchError {
    /// The server answered, but not with the file: trying again won't help.
    Http(String),
    /// The network failed or the download stalled: worth one more try.
    Network(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::Http(m) | FetchError::Network(m) => f.write_str(m),
        }
    }
}

fn js_err(e: JsValue) -> FetchError {
    FetchError::Network(format!("{e:?}"))
}

thread_local! {
    static NEW_VERSION: Cell<bool> = const { Cell::new(false) };
}

/// Whether a file of this build could not be found (most likely a new version was published meanwhile): the
/// banner offers a reload.
pub fn new_version() -> bool {
    NEW_VERSION.with(Cell::get)
}

/// A 404 or 410 for a file asked for by this build's query says the build's files are gone.
fn note_status(url: &str, status: u16) {
    if matches!(status, 404 | 410)
        && (url.contains("?v=")
            || url.contains("&v=")
            || url.contains("?h=")
            || url.contains("&h="))
    {
        NEW_VERSION.with(|n| n.set(true));
    }
}

/// `globalThis`, as the one object `fetch` and `setTimeout` are called on (a page and a worker both have them).
fn scope() -> web_sys::WorkerGlobalScope {
    js_sys::global().unchecked_into()
}

/// `fetch(url, { priority, signal })`; a status that is not 2xx is `FetchError::Http`.
pub async fn fetch_response(
    url: &str,
    priority: &str,
    signal: Option<&web_sys::AbortSignal>,
) -> Result<Response, FetchError> {
    let init = RequestInit::new();
    let _ = Reflect::set(&init, &"priority".into(), &priority.into());
    if let Some(signal) = signal {
        init.set_signal(Some(signal));
    }
    let request = Request::new_with_str_and_init(url, &init).map_err(js_err)?;
    let res: Response = JsFuture::from(scope().fetch_with_request(&request))
        .await
        .map_err(js_err)?
        .unchecked_into();
    if !res.ok() {
        note_status(url, res.status());
        return Err(FetchError::Http(format!("{url}: {}", res.status())));
    }
    Ok(res)
}

/// A file's text.
pub async fn fetch_text(url: &str) -> Result<String, FetchError> {
    let res = fetch_response(url, "high", None).await?;
    let text = JsFuture::from(res.text().map_err(js_err)?)
        .await
        .map_err(js_err)?;
    Ok(text.as_string().unwrap_or_default())
}

/// A file's bytes.
pub async fn fetch_bytes(url: &str) -> Result<Vec<u8>, FetchError> {
    let res = fetch_response(url, "high", None).await?;
    let buf = JsFuture::from(res.array_buffer().map_err(js_err)?)
        .await
        .map_err(js_err)?;
    Ok(Uint8Array::new(&buf).to_vec())
}

/// `bytes` gunzipped through `DecompressionStream`.
pub async fn gunzip(bytes: &[u8]) -> Result<Vec<u8>, FetchError> {
    let ds = DecompressionStream::new("gzip").map_err(js_err)?;
    let mut copy = bytes.to_vec();
    let source = Response::new_with_opt_u8_array(Some(&mut copy)).map_err(js_err)?;
    let body = source
        .body()
        .ok_or_else(|| FetchError::Network("no body".into()))?;
    let out = pipe_through(&body, &ds)?;
    let res = Response::new_with_opt_readable_stream(Some(&out)).map_err(js_err)?;
    let buf = JsFuture::from(res.array_buffer().map_err(js_err)?)
        .await
        .map_err(js_err)?;
    Ok(Uint8Array::new(&buf).to_vec())
}

/// Downloads `url` into the browser's cache and keeps nothing: read through one byte-reader buffer (a browser without
/// byte readers reads chunk by chunk), giving up when nothing arrives for `STALL_MS`. A slow download that keeps coming
/// is never cut off.
pub async fn download(url: &str, priority: &str) -> Result<(), FetchError> {
    let abort = AbortController::new().map_err(js_err)?;
    let timer = Rc::new(Cell::new(None::<i32>));
    let on_stall = {
        let abort = abort.clone();
        let url = url.to_string();
        Closure::<dyn FnMut()>::new(move || {
            abort.abort_with_reason(&JsValue::from_str(&format!(
                "{url}: nothing arrived for {} s",
                STALL_MS / 1000
            )))
        })
    };
    let alive = {
        let timer = timer.clone();
        let f: Function = on_stall.as_ref().unchecked_ref::<Function>().clone();
        move || {
            let g = scope();
            if let Some(t) = timer.take() {
                g.clear_timeout_with_handle(t);
            }
            timer.set(
                g.set_timeout_with_callback_and_timeout_and_arguments_0(&f, STALL_MS)
                    .ok(),
            );
        }
    };
    alive();
    let result = read_all(url, priority, &abort, &alive).await;
    if let Some(t) = timer.take() {
        scope().clear_timeout_with_handle(t);
    }
    drop(on_stall);
    result
}

async fn read_all(
    url: &str,
    priority: &str,
    abort: &AbortController,
    alive: &dyn Fn(),
) -> Result<(), FetchError> {
    let res = fetch_response(url, priority, Some(&abort.signal())).await?;
    let Some(body) = res.body() else {
        JsFuture::from(res.array_buffer().map_err(js_err)?)
            .await
            .map_err(js_err)?;
        return Ok(());
    };
    let get_reader = |opts: Option<&Object>| -> Result<Object, JsValue> {
        let f: Function = Reflect::get(&body, &"getReader".into())?.unchecked_into();
        match opts {
            Some(o) => f.call1(&body, o),
            None => f.call0(&body),
        }
        .map(|v| v.unchecked_into())
    };
    let mode = Object::new();
    Reflect::set(&mode, &"mode".into(), &"byob".into()).map_err(js_err)?;
    let (reader, byob) = match get_reader(Some(&mode)) {
        Ok(r) => (r, true),
        Err(_) => (get_reader(None).map_err(js_err)?, false),
    };
    let read: Function = Reflect::get(&reader, &"read".into())
        .map_err(js_err)?
        .unchecked_into();
    let mut into = Uint8Array::new_with_length(READ_BYTES);
    loop {
        let promise = if byob {
            read.call1(&reader, &into)
        } else {
            read.call0(&reader)
        }
        .map_err(js_err)?;
        let chunk = JsFuture::from(js_sys::Promise::from(promise))
            .await
            .map_err(js_err)?;
        if Reflect::get(&chunk, &"done".into())
            .map_err(js_err)?
            .is_truthy()
        {
            return Ok(());
        }
        if byob {
            // The buffer comes back detached: read into a view over its transferred memory again.
            let value: Uint8Array = Reflect::get(&chunk, &"value".into())
                .map_err(js_err)?
                .unchecked_into();
            into = Uint8Array::new(&value.buffer());
        }
        alive();
    }
}

/// `body.pipeThrough(ds)`.
fn pipe_through(
    body: &ReadableStream,
    ds: &DecompressionStream,
) -> Result<ReadableStream, FetchError> {
    let pair = Object::new();
    let _ = Reflect::set(&pair, &"readable".into(), &ds.readable());
    let _ = Reflect::set(&pair, &"writable".into(), &ds.writable());
    let f: Function = Reflect::get(body, &"pipeThrough".into())
        .map_err(js_err)?
        .unchecked_into();
    Ok(f.call1(body, &pair).map_err(js_err)?.unchecked_into())
}
