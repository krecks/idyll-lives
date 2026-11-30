//! Cache Storage from any thread (`ml/assets.ts` `openCache`): a versioned cache whose older versions (same prefix)
//! are deleted on open, and entries put and read as bytes with their headers. `None` where the browser keeps no
//! cache (an insecure page, storage blocked).

use js_sys::{Array, Reflect, Uint8Array};
use wasm_bindgen::JsCast;
use wasm_bindgen_futures::JsFuture;
use web_sys::{Cache, CacheStorage, Headers, Response, ResponseInit};

fn caches() -> Option<CacheStorage> {
    Reflect::get(&js_sys::global(), &"caches".into())
        .ok()?
        .dyn_into()
        .ok()
}

/// This version's cache (`name`); caches of earlier versions (same `prefix`) are deleted.
pub async fn open(prefix: &str, name: &str) -> Option<Cache> {
    let caches = caches()?;
    let keys = JsFuture::from(caches.keys()).await.ok()?;
    for old in Array::from(&keys).iter().filter_map(|k| k.as_string()) {
        if old.starts_with(prefix) && old != name {
            JsFuture::from(caches.delete(&old)).await.ok()?;
        }
    }
    JsFuture::from(caches.open(name))
        .await
        .ok()?
        .dyn_into()
        .ok()
}

/// Deletes every cache whose name starts with `prefix`.
pub async fn delete_all(prefix: &str) {
    let Some(caches) = caches() else { return };
    let Ok(keys) = JsFuture::from(caches.keys()).await else {
        return;
    };
    for old in Array::from(&keys).iter().filter_map(|k| k.as_string()) {
        if old.starts_with(prefix) {
            let _ = JsFuture::from(caches.delete(&old)).await;
        }
    }
}

/// Keeps `bytes` under `url` with `headers`.
pub async fn put(
    cache: &Cache,
    url: &str,
    bytes: &[u8],
    headers: &[(&str, &str)],
) -> Result<(), String> {
    let words = |e: wasm_bindgen::JsValue| crate::idb::message(&e);
    let h = Headers::new().map_err(words)?;
    for (k, v) in headers {
        h.set(k, v).map_err(words)?;
    }
    let init = ResponseInit::new();
    init.set_headers_headers(&h);
    let body = Uint8Array::from(bytes);
    let entry = Response::new_with_opt_buffer_source_and_init(Some(&body), &init).map_err(words)?;
    JsFuture::from(cache.put_with_str(url, &entry))
        .await
        .map(drop)
        .map_err(words)
}

/// The entry under `url`: the headers asked for (in order) and its bytes; `None` if there is none.
pub async fn get(
    cache: &Cache,
    url: &str,
    headers: &[&str],
) -> Option<(Vec<Option<String>>, Vec<u8>)> {
    let hit = JsFuture::from(cache.match_with_str(url)).await.ok()?;
    let entry: Response = hit.dyn_into().ok()?;
    let read: Vec<Option<String>> = headers
        .iter()
        .map(|h| entry.headers().get(h).ok().flatten())
        .collect();
    let bytes = JsFuture::from(entry.array_buffer().ok()?).await.ok()?;
    Some((read, Uint8Array::new(&bytes).to_vec()))
}
