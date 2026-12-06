//! The service worker in Rust (A-08, OD-17): the rules of `web/public/isolation-sw.js`, which it replaces.
//!
//! Cross-origin isolation where the host cannot send the headers (GitHub Pages): the site's own responses get COOP,
//! COEP and CORP, so the page gets `SharedArrayBuffer`. It also keeps what never changes under its URL:
//!
//! - `DATA` (kept across builds): the build's hashed files (`assets/<name>-<8>.<ext>`, not the voice's and model's
//!   runtimes, which keep their own) and data asked for by its content hash (`?h=<12 hex>`). Once per start, when
//!   the page reads this build's `bundle.json`, the kept files it no longer lists (`built`, `hashes`) are let go;
//! - `littlelives-build-<id>`: data asked for with this build's query (`?v=<id>`); a new build deletes the old one's.
//!
//! The rest, the page included, comes from the network with the headers.
//!
//! The script (`cargo site`, `site::service_worker`) is wasm-bindgen's classic glue, then `const BUILD = 'dev';`
//! (stamped with the build's id), then this module compiled from its inlined bytes and `sw_main(BUILD)`, all in the
//! first evaluation: a service worker's handlers count only when added there. The module is its own crate, not the
//! shell's, so the script carries only this file's code.

use js_sys::{Array, Reflect};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise};
use web_sys::{
    Cache, CacheQueryOptions, ExtendableEvent, FetchEvent, Headers, Request, RequestCache,
    RequestMode, Response, ResponseInit, ResponseType, ServiceWorkerGlobalScope, Url,
};

/// Every build's caches start with this; a new build deletes the others.
pub const PREFIX: &str = "littlelives-build-";
/// Hashed build files and data by content hash, kept across builds (not under `PREFIX`).
pub const DATA: &str = "littlelives-data";

/// Which cache keeps a response for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keep {
    /// `DATA`.
    Data,
    /// This build's own (`PREFIX` + id).
    Build,
}

/// A content hash's query value: 12 lower-case hex (`src/assets/build.ts`).
fn is_hash(value: &str) -> bool {
    value.len() == 12
        && value
            .bytes()
            .all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// A build's file name directly under `assets/` (`HASHED`, `/^[^/]+-[\w-]{8}\.(?:js|css|wasm|woff2)$/`), not one
/// kept elsewhere (`KEPT_ELSEWHERE`, `/^(?:ort-|voice_wasm_bg-)/`).
pub fn is_built_name(name: &str) -> bool {
    if name.contains('/') || name.starts_with("ort-") || name.starts_with("voice_wasm_bg-") {
        return false;
    }
    let Some(stem) = [".js", ".css", ".wasm", ".woff2"]
        .iter()
        .find_map(|ext| name.strip_suffix(ext))
    else {
        return false;
    };
    let b = stem.as_bytes();
    b.len() >= 10
        && b[b.len() - 9] == b'-'
        && b[b.len() - 8..]
            .iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
}

/// The cache that keeps a request for good, or none (`built` in `isolation-sw.js`). `plain`: a GET, without a range,
/// that may be stored (`cache` not `no-store`); `path` is the URL's pathname,
/// `search` its query as `URL.search` spells it (empty: none), `v` its `v` parameter, `assets` the pathname of the
/// site's `assets/`, `build` this build's id ('dev' on the dev server: nothing kept by build).
///
/// shortcut: a content hash is kept only when the query is spelled `?h=<12 hex>` exactly, as `src/assets/build.ts`
/// writes it; the JS read the parameters (`?h=…&`, `?%68=…` too). Another spelling is fetched, never kept wrongly.
pub fn keep(
    plain: bool,
    path: &str,
    search: &str,
    v: Option<&str>,
    assets: &str,
    build: &str,
) -> Option<Keep> {
    if !plain {
        return None;
    }
    if !search.is_empty() {
        if search.strip_prefix("?h=").is_some_and(is_hash) {
            return Some(Keep::Data);
        }
        return (v == Some(build) && build != "dev").then_some(Keep::Build);
    }
    path.strip_prefix(assets)
        .filter(|name| is_built_name(name))
        .map(|_| Keep::Data)
}

/// Whether a kept file stays after a sweep: by its content hash (`h`: `Some` when its URL has a query, holding the
/// `h` parameter) against `bundle.json` `hashes`, else listed in `built`. `path` is below the site's root.
pub fn stays(
    path: &str,
    h: Option<Option<&str>>,
    hash_of: impl Fn(&str) -> Option<String>,
    built: impl Fn(&str) -> bool,
) -> bool {
    match h {
        Some(h) => h.is_some() && hash_of(path).as_deref() == h,
        None => built(path),
    }
}

/// Whether the data cache has been swept since this worker started.
static SWEPT: AtomicBool = AtomicBool::new(false);

/// What the handlers need, made once at start.
struct Site {
    scope: ServiceWorkerGlobalScope,
    build: String,
    origin: String,
    /// Pathnames of the site's root, its `assets/` and its `bundle.json`.
    root: String,
    assets: String,
    bundle: String,
    /// A rejection let go (`.catch(() => {})`).
    ignore: Closure<dyn FnMut(JsValue)>,
}

/// The service worker's entry: the handlers added at once (the generated script calls it in its first evaluation).
#[wasm_bindgen]
pub fn sw_main(build: String) -> Result<(), JsValue> {
    let scope: ServiceWorkerGlobalScope = js_sys::global().unchecked_into();
    let href = scope.location().href();
    let at = |rel: &str| Url::new_with_base(rel, &href).map(|u| u.pathname());
    let site: &'static Site = Box::leak(Box::new(Site {
        origin: Url::new(&href)?.origin(),
        root: at("./")?,
        assets: at("assets/")?,
        bundle: at("bundle.json")?,
        scope: scope.clone(),
        build,
        ignore: Closure::new(|_| {}),
    }));

    let install = Closure::<dyn Fn(ExtendableEvent)>::new(move |_: ExtendableEvent| {
        let _ = site.scope.skip_waiting();
    });
    let activate = Closure::<dyn Fn(ExtendableEvent)>::new(move |event: ExtendableEvent| {
        let _ = event.wait_until(&future_to_promise(async move {
            // (Only space if it fails: the files still load.)
            let _ = drop_old_builds(site).await;
            JsFuture::from(site.scope.clients().claim()).await
        }));
    });
    let fetch = Closure::<dyn Fn(FetchEvent)>::new(move |event: FetchEvent| {
        // (An error here leaves the request to the browser, as no handler would.)
        let _ = on_fetch(site, &event);
    });
    scope.add_event_listener_with_callback("install", install.as_ref().unchecked_ref())?;
    scope.add_event_listener_with_callback("activate", activate.as_ref().unchecked_ref())?;
    scope.add_event_listener_with_callback("fetch", fetch.as_ref().unchecked_ref())?;
    install.forget();
    activate.forget();
    fetch.forget();
    Ok(())
}

/// The other builds' caches let go.
async fn drop_old_builds(site: &Site) -> Result<(), JsValue> {
    let caches = site.scope.caches()?;
    let own = [PREFIX, &site.build].concat();
    let names: Array = JsFuture::from(caches.keys()).await?.unchecked_into();
    for name in names.iter().filter_map(|n| n.as_string()) {
        if name.starts_with(PREFIX) && name != own {
            JsFuture::from(caches.delete(&name)).await?;
        }
    }
    Ok(())
}

fn on_fetch(site: &'static Site, event: &FetchEvent) -> Result<(), JsValue> {
    let request = event.request();
    // A request the browser may only answer from its cache, across origins: not ours to fetch.
    if request.cache() == RequestCache::OnlyIfCached && request.mode() != RequestMode::SameOrigin {
        return Ok(());
    }
    // Only the site's own files get the headers; other origins answer for themselves.
    let url = Url::new(&request.url())?;
    if url.origin() != site.origin {
        return Ok(());
    }
    let plain = request.method() == "GET"
        && !request.headers().has("range")?
        && request.cache() != RequestCache::NoStore;
    let keep = keep(
        plain,
        &url.pathname(),
        &url.search(),
        url.search_params().get("v").as_deref(),
        &site.assets,
        &site.build,
    );
    let e = event.clone();
    event.respond_with(&future_to_promise(async move {
        answer(site, &e, keep, url.pathname()).await.map(Into::into)
    }))
}

/// From the network with the headers; or, when `keep` names a cache, from it, else from the network and then kept,
/// headers and all.
async fn answer(
    site: &'static Site,
    event: &FetchEvent,
    keep: Option<Keep>,
    path: String,
) -> Result<Response, JsValue> {
    let request = event.request();
    let Some(keep) = keep else {
        return isolated(
            JsFuture::from(site.scope.fetch_with_request(&request))
                .await?
                .unchecked_into(),
        );
    };
    let name = match keep {
        Keep::Data => DATA.to_string(),
        Keep::Build => [PREFIX, &site.build].concat(),
    };
    let cache: Option<Cache> = match site.scope.caches() {
        Ok(caches) => JsFuture::from(caches.open(&name))
            .await
            .ok()
            .map(JsCast::unchecked_into),
        Err(_) => None,
    };
    let hit = match &cache {
        Some(cache) => {
            let options = CacheQueryOptions::new();
            options.set_ignore_vary(true);
            JsFuture::from(cache.match_with_request_and_options(&request, &options))
                .await
                .ok()
                .filter(|hit| !hit.is_undefined())
                .map(JsCast::unchecked_into::<Response>)
        }
        None => None,
    };
    let out = match hit {
        Some(hit) => hit,
        None => {
            let response: Response = JsFuture::from(site.scope.fetch_with_request(&request))
                .await?
                .unchecked_into();
            let ok = response.ok()
                && response.status() == 200
                && response.type_() == ResponseType::Basic;
            let out = isolated(response)?;
            if let Some(cache) = cache.filter(|_| ok) {
                event.wait_until(
                    &cache
                        .put_with_request(&request, &out.clone()?)
                        .catch(&site.ignore),
                )?;
            }
            out
        }
    };
    if !SWEPT.load(Relaxed) && keep == Keep::Build && out.ok() && path == site.bundle {
        let bundle = out.clone()?;
        event.wait_until(&future_to_promise(async move {
            sweep(site, bundle).await;
            Ok(JsValue::UNDEFINED)
        }))?;
    }
    Ok(out)
}

/// Lets go of the kept files this build no longer ships (`bundle`: its `bundle.json`). Once per start of the
/// worker; tried again at the next start if it fails (only space is at stake).
async fn sweep(site: &Site, bundle: Response) {
    if SWEPT.swap(true, Relaxed) {
        return;
    }
    if sweep_data(site, bundle).await.is_err() {
        SWEPT.store(false, Relaxed);
    }
}

async fn sweep_data(site: &Site, bundle: Response) -> Result<(), JsValue> {
    let json = JsFuture::from(bundle.json()?).await?;
    let hashes = Reflect::get(&json, &"hashes".into())?;
    let built = Reflect::get(&json, &"built".into())?;
    if hashes.is_falsy() || built.is_falsy() {
        return Ok(());
    }
    let built = Array::from(&built);
    let cache: Cache = JsFuture::from(site.scope.caches()?.open(DATA))
        .await?
        .unchecked_into();
    let keys: Array = JsFuture::from(cache.keys()).await?.unchecked_into();
    for request in keys.iter() {
        let request: Request = request.unchecked_into();
        let url = Url::new(&request.url())?;
        let pathname = url.pathname();
        let path = pathname.strip_prefix(&site.root).unwrap_or("");
        let h = (!url.search().is_empty()).then(|| url.search_params().get("h"));
        let hash_of = |p: &str| {
            Reflect::get(&hashes, &p.into())
                .ok()
                .and_then(|v| v.as_string())
        };
        if !stays(path, h.as_ref().map(Option::as_deref), hash_of, |p| {
            built.includes(&p.into(), 0)
        }) {
            JsFuture::from(cache.delete_with_request(&request)).await?;
        }
    }
    Ok(())
}

/// `response` with the headers that isolate the page (an opaque one as it is).
fn isolated(response: Response) -> Result<Response, JsValue> {
    if response.status() == 0 {
        return Ok(response);
    }
    let headers = Headers::new_with_headers(&response.headers())?;
    headers.set("Cross-Origin-Opener-Policy", "same-origin")?;
    headers.set("Cross-Origin-Embedder-Policy", "require-corp")?;
    headers.set("Cross-Origin-Resource-Policy", "same-origin")?;
    let init = ResponseInit::new();
    init.set_status(response.status());
    init.set_status_text(&response.status_text());
    init.set_headers(&headers);
    Response::new_with_opt_readable_stream_and_init(response.body().as_ref(), &init)
}

#[cfg(test)]
mod tests {
    //! The cases of `web/tests/isolationWorker.test.ts`, against the Rust rules.
    use super::*;

    const ROOT: &str = "/game/";
    const BUILD: &str = "abc123";

    /// The cache for `path` below the root (its `v` parameter read as `URLSearchParams` does for plain values).
    fn cache_of(path: &str, plain: bool) -> Option<String> {
        let (path, query) = path.split_once('?').unwrap_or((path, ""));
        let search = if query.is_empty() {
            String::new()
        } else {
            format!("?{query}")
        };
        let v = query.split('&').find_map(|p| p.strip_prefix("v="));
        let assets = format!("{ROOT}assets/");
        keep(plain, &format!("{ROOT}{path}"), &search, v, &assets, BUILD).map(|k| match k {
            Keep::Data => DATA.to_string(),
            Keep::Build => format!("{PREFIX}{BUILD}"),
        })
    }
    fn of(path: &str) -> Option<String> {
        cache_of(path, true)
    }

    #[test]
    fn hashed_files_and_content_hashes_go_in_the_data_cache() {
        assert_eq!(
            of("assets/models/held/mug.glb?h=0123456789ab").as_deref(),
            Some(DATA)
        );
        assert_eq!(of("assets/index-Ab_d1-34.js").as_deref(), Some(DATA));
    }

    #[test]
    fn the_rust_clients_files_are_kept_its_page_is_not() {
        for name in [
            "client-0a1b2c3d.wasm",
            "client-0a1b2c3d.js",
            "client-shell-0a1b2c3d.wasm",
            "client-worker-0a1b2c3d.js",
            "job-worker-0a1b2c3d.js",
        ] {
            assert_eq!(
                of(&format!("assets/{name}")).as_deref(),
                Some(DATA),
                "{name}"
            );
        }
        assert_eq!(of("rs/index.html"), None);
        assert_eq!(of("rs/"), None);
    }

    #[test]
    fn this_builds_query_goes_in_its_cache() {
        assert_eq!(
            of(&format!("content/base.json?v={BUILD}")),
            Some(format!("{PREFIX}{BUILD}"))
        );
        assert_eq!(of("content/base.json?v=older"), None);
        assert_eq!(of("content/base.json"), None);
        assert_eq!(of("index.html"), None);
        // (The dev server's 'dev' build keeps nothing by build.)
        assert_eq!(
            keep(true, "/c.json", "?v=dev", Some("dev"), "/assets/", "dev"),
            None
        );
    }

    #[test]
    fn not_kept() {
        // (A range, a POST: not plain.)
        assert_eq!(
            cache_of("assets/models/held/mug.glb?h=0123456789ab", false),
            None
        );
        assert_eq!(cache_of("assets/index-Ab_d1-34.js", false), None);
        assert_eq!(of("assets/models/held/mug.glb?h=0123456789ab&x=1"), None);
        assert_eq!(of("assets/ort-wasm-Ab_d1-34.wasm"), None);
        assert_eq!(of("assets/models/held/mug.glb?h=0123456789AB"), None);
        // (`HASHED` edges: a sub-folder, an empty name before the hash, a 7-character hash, another extension.)
        for name in [
            "a/b-Ab_d1-34.js",
            "-Ab_d1-34.js",
            "a-Ab_d1-3.js",
            "a-Ab_d1-34.png",
            "voice_wasm_bg-Ab_d1-34.wasm",
        ] {
            assert!(!is_built_name(name), "{name}");
        }
        assert!(is_built_name("a-Ab_d1-34.woff2") && is_built_name("x.y-AAAAAAAA.css"));
    }

    #[test]
    fn sweep_lets_go_of_changed_or_gone_files() {
        let hashes = [
            ("assets/a.glb", "000000000001"),
            ("assets/b.glb", "0000000000ff"),
        ];
        let built = ["assets/index-AAAAAAAA.js"];
        let kept = [
            ("assets/a.glb", Some(Some("000000000001"))),
            ("assets/b.glb", Some(Some("000000000002"))),
            ("assets/index-AAAAAAAA.js", None),
            ("assets/index-BBBBBBBB.js", None),
            ("assets/a.glb", Some(None)),
        ];
        let hash_of = |p: &str| hashes.iter().find(|h| h.0 == p).map(|h| h.1.to_string());
        let left: Vec<_> = kept
            .iter()
            .filter(|(p, h)| stays(p, *h, hash_of, |p| built.contains(&p)))
            .map(|k| k.0)
            .collect();
        assert_eq!(left, ["assets/a.glb", "assets/index-AAAAAAAA.js"]);
    }

    /// The hand-written matchers are `isolation-sw.js`'s patterns, which `cargo site` reads for `built`.
    #[test]
    fn patterns_match_the_js_workers() {
        let js = std::fs::read_to_string(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../../web/public/isolation-sw.js"
        ))
        .unwrap();
        assert!(js.contains(r"const HASHED = /^[^/]+-[\w-]{8}\.(?:js|css|wasm|woff2)$/;"));
        assert!(js.contains("const KEPT_ELSEWHERE = /^(?:ort-|voice_wasm_bg-)/;"));
        assert!(js.contains("const HASH = /^[0-9a-f]{12}$/;"));
        assert!(js.contains(&format!("const PREFIX = '{PREFIX}';")));
        assert!(js.contains(&format!("const DATA = '{DATA}';")));
    }
}
