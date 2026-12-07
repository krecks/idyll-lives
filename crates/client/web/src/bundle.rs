//! `bundle.json` and the registry load (port of web/src/assets/bundle.ts and `AssetRegistry.load`, A-05).
//!
//! The game data every start needs, in one file the build writes: `content/base.json` and what it includes, the house
//! templates, the asset manifests with their packs and the index of compressed copies, each file's text by its path
//! below the site's base, plus the content hash of every data file the build ships (`BuildQuery::use_hashes`).
//! Anything not in the bundle (a `?pack=`, the dev server) is fetched as before.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::task::{Poll, Waker};

use client_base::assets_build::BuildQuery;
use client_base::assets_registry::{AssetRegistry, Optimized};
use client_base::assets_types::Manifest;
use client_base::url::Url;

use crate::fetch::{FetchError, fetch_bytes, fetch_text};
use crate::stream::LocalFut;

/// `bundle.json`.
#[derive(Debug, Default)]
pub struct Bundle {
    /// Each file's text by its path below the site's base.
    pub files: HashMap<String, String>,
    /// The content hash of every data file the build ships.
    pub hashes: Option<Vec<(String, String)>>,
    /// The build's hashed files, which the isolation service worker keeps while a build lists them.
    pub built: Vec<String>,
}

/// `hashes` is a JSON object; read it in file order as pairs.
fn hashes_pairs(text: &str) -> Option<Vec<(String, String)>> {
    let v: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(
        v.get("hashes")?
            .as_object()?
            .iter()
            .filter_map(|(k, h)| Some((k.clone(), h.as_str()?.to_string())))
            .collect(),
    )
}

impl Bundle {
    /// `text` as `bundle.json`, or None when it is not (or has no `files`).
    pub fn parse(text: &str) -> Option<Bundle> {
        #[derive(serde::Deserialize)]
        struct Raw {
            files: Option<HashMap<String, String>>,
            #[serde(default)]
            built: Vec<String>,
        }
        let raw: Raw = serde_json::from_str(text).ok()?;
        Some(Bundle {
            files: raw.files?,
            hashes: hashes_pairs(text),
            built: raw.built,
        })
    }

    /// A file's text by its URL; None when it is not in the bundle (another origin, a query, outside the base).
    pub fn file(&self, build: &BuildQuery, base: &Url, url: &str) -> Option<&str> {
        let file = Url::parse(&build.without_build(url), Some(base))?;
        if file.origin() != base.origin()
            || !file.search().is_empty()
            || !file.pathname().starts_with(base.pathname())
        {
            return None;
        }
        self.files
            .get(&file.pathname()[base.pathname().len()..])
            .map(String::as_str)
    }
}

enum Loaded {
    Idle,
    Loading,
    Done(Option<Rc<Bundle>>),
}

struct Site {
    build: BuildQuery,
    /// The site's root (`BASE_URL` against the page).
    base: Url,
    /// False on the dev server and outside a build: there is no bundle, every file is fetched.
    in_build: bool,
    bundle: Loaded,
    waiting: Vec<Waker>,
}

thread_local! {
    static SITE: RefCell<Option<Site>> = const { RefCell::new(None) };
}

/// Sets the page (`location.href`), the site's base path (`BASE_URL`) and the build's id (`__BUILD_ID__`; None, and
/// `in_build` false, on the dev server). Call once at boot.
pub fn init(build_id: Option<String>, page_href: &str, base_path: &str, in_build: bool) {
    let page = Url::parse(page_href, None).expect("the page's address");
    let base = Url::parse(base_path, Some(&page)).expect("the site's base");
    SITE.with(|s| {
        *s.borrow_mut() = Some(Site {
            build: BuildQuery::new(build_id, page),
            base,
            in_build,
            bundle: Loaded::Idle,
            waiting: Vec::new(),
        })
    });
}

fn site<T>(f: impl FnOnce(&mut Site) -> T) -> T {
    SITE.with(|s| {
        f(s.borrow_mut()
            .as_mut()
            .expect("bundle::init was not called"))
    })
}

/// `withBuild`: `url` by its content hash where the build knows it, else with the build's query.
pub fn with_build(url: &str) -> String {
    site(|s| s.build.with_build(url))
}

/// `withoutBuild`: one key per file across releases.
pub fn without_build(url: &str) -> String {
    site(|s| s.build.without_build(url))
}

/// The build's bundle (fetched once, by whoever asks first), or None outside a build or when it cannot be had.
pub async fn load() -> Option<Rc<Bundle>> {
    enum Role {
        Ready(Option<Rc<Bundle>>),
        Wait,
        Fetch(String),
    }
    let role = site(|s| match &s.bundle {
        Loaded::Done(b) => Role::Ready(b.clone()),
        Loaded::Loading => Role::Wait,
        Loaded::Idle if !s.in_build => {
            s.bundle = Loaded::Done(None);
            Role::Ready(None)
        }
        Loaded::Idle => {
            s.bundle = Loaded::Loading;
            let url = Url::parse("bundle.json", Some(&s.base))
                .expect("bundle.json")
                .href();
            Role::Fetch(s.build.with_build(&url))
        }
    });
    match role {
        Role::Ready(b) => b,
        Role::Wait => {
            std::future::poll_fn(|cx| {
                site(|s| match &s.bundle {
                    Loaded::Done(b) => Poll::Ready(b.clone()),
                    _ => {
                        s.waiting.push(cx.waker().clone());
                        Poll::Pending
                    }
                })
            })
            .await
        }
        Role::Fetch(url) => {
            let read = fetch_text(&url)
                .await
                .ok()
                .and_then(|text| Bundle::parse(&text))
                .map(Rc::new);
            let wake = site(|s| {
                if let Some(h) = read.as_ref().and_then(|b| b.hashes.as_ref()) {
                    let base = s.base.clone();
                    s.build.use_hashes(h, base);
                }
                s.bundle = Loaded::Done(read.clone());
                std::mem::take(&mut s.waiting)
            });
            wake.into_iter().for_each(Waker::wake);
            read
        }
    }
}

/// A file's text from the bundle; None when it is not in one (or there is no bundle).
pub async fn bundled(url: &str) -> Option<String> {
    let bundle = load().await?;
    site(|s| bundle.file(&s.build, &s.base, url).map(str::to_string))
}

/// `url` as `with_build` gives it once the bundle's content hashes are known: for files fetched before anything
/// else needed the bundle.
pub async fn data_url(url: &str) -> String {
    load().await;
    with_build(url)
}

/// The page's build query (with the bundle's hashes once it is in), as the stream plan reads it.
pub fn build() -> BuildQuery {
    site(|s| s.build.clone())
}

/// A data file's text (a JSON file the game reads): from the bundle, else fetched by `with_build`.
pub async fn text(url: &str) -> Result<String, FetchError> {
    match bundled(url).await {
        Some(text) => Ok(text),
        None => fetch_text(&with_build(url)).await,
    }
}

/// A data file's bytes, fetched by `with_build` once the bundle's content hashes are known (so the URL is the one the
/// stream and the service worker keep).
pub async fn bytes(url: &str) -> Result<Vec<u8>, FetchError> {
    fetch_bytes(&data_url(url).await).await
}

thread_local! {
    /// The bundle's index of compressed copies, read once.
    static COPIES: RefCell<Option<Rc<Optimized>>> = const { RefCell::new(None) };
}

/// The file to fetch for a source asset URL: its compressed copy where the build made one (the site ships the copy
/// only), else the URL itself (the dev server, outside a build).
pub async fn copy_of(url: &str) -> String {
    let copies = match COPIES.with(|c| c.borrow().clone()) {
        Some(c) => c,
        None => {
            let at = site(|s| Url::parse("assets/optimized.json", Some(&s.base)));
            let copies = Rc::new(match at {
                Some(at) => bundled(&at.href())
                    .await
                    .map_or_else(Optimized::default, |text| Optimized::new(&text, &at)),
                None => Optimized::default(),
            });
            COPIES.with(|c| *c.borrow_mut() = Some(copies.clone()));
            copies
        }
    };
    site(|s| copies.optimized_url(&s.build, url))
}

async fn read_text(url: &Url) -> Result<String, FetchError> {
    text(&url.href()).await
}

/// A manifest followed by the packs it lists (depth first, in order), fetched in parallel.
fn fetch_manifests(url: Url) -> LocalFut<Result<Vec<(Url, Manifest)>, String>> {
    Box::pin(async move {
        let text = read_text(&url)
            .await
            .map_err(|e| format!("failed to load asset manifest {}: {e}", url.href()))?;
        let manifest: Manifest = serde_json::from_str(&text)
            .map_err(|e| format!("asset manifest {}: {e}", url.href()))?;
        let packs: Vec<Url> = manifest
            .packs
            .iter()
            .flatten()
            .filter_map(|p| Url::parse(p, Some(&url)))
            .collect();
        let mut out = vec![(url, manifest)];
        for nested in join_all(packs.into_iter().map(fetch_manifests).collect()).await {
            out.extend(nested?);
        }
        Ok(out)
    })
}

/// Awaits every future, all in flight together; results in order.
pub async fn join_all<T>(futs: Vec<LocalFut<T>>) -> Vec<T> {
    let mut slots: Vec<(LocalFut<T>, Option<T>)> = futs.into_iter().map(|f| (f, None)).collect();
    std::future::poll_fn(|cx| {
        let mut pending = false;
        for (f, out) in slots.iter_mut() {
            if out.is_none() {
                match f.as_mut().poll(cx) {
                    Poll::Ready(v) => *out = Some(v),
                    Poll::Pending => pending = true,
                }
            }
        }
        if pending {
            Poll::Pending
        } else {
            Poll::Ready(())
        }
    })
    .await;
    slots
        .into_iter()
        .map(|(_, o)| o.expect("polled to completion"))
        .collect()
}

/// `AssetRegistry.load`: the manifest at `manifest_url` and its packs, then every `?pack=` the page names, each with
/// its own packs, all downloading at once; with the index of compressed copies (empty on the dev server).
pub async fn load_registry(
    manifest_url: &str,
    extra_packs: &[String],
) -> Result<(AssetRegistry, Optimized), String> {
    let base =
        site(|s| Url::parse(manifest_url, Some(&s.build.page))).ok_or("the manifest's address")?;
    let roots: Vec<Url> = std::iter::once(base.clone())
        .chain(
            extra_packs
                .iter()
                .filter_map(|p| Url::parse(p, Some(&base))),
        )
        .collect();
    let optimized_url = Url::parse("optimized.json", Some(&base)).ok_or("optimized.json")?;
    let (manifests, optimized) = futures_pair(
        join_all(roots.into_iter().map(fetch_manifests).collect()),
        read_optimized(&optimized_url),
    )
    .await;
    let mut all = Vec::new();
    for m in manifests {
        all.extend(m?);
    }
    Ok((
        site(|s| AssetRegistry::from_manifests(&s.build, &all)),
        optimized,
    ))
}

/// The index of compressed copies beside `url`'s manifest; empty where there is none.
pub async fn read_optimized(url: &Url) -> Optimized {
    // (The dev server answers a missing file with its index page: not JSON, so no index.)
    match read_text(url).await {
        Ok(text) => Optimized::new(&text, url),
        Err(_) => Optimized::default(),
    }
}

async fn futures_pair<A, B>(
    a: impl std::future::Future<Output = A>,
    b: impl std::future::Future<Output = B>,
) -> (A, B) {
    let (mut a, mut b) = (Box::pin(a), Box::pin(b));
    let (mut ra, mut rb) = (None, None);
    std::future::poll_fn(|cx| {
        if ra.is_none()
            && let Poll::Ready(v) = a.as_mut().poll(cx)
        {
            ra = Some(v);
        }
        if rb.is_none()
            && let Poll::Ready(v) = b.as_mut().poll(cx)
        {
            rb = Some(v);
        }
        if ra.is_some() && rb.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    (ra.unwrap(), rb.unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bundle made as `dataBundle` makes it, from the shipped manifest and its packs.
    fn real_bundle() -> String {
        let public = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web/public/");
        let mut files = serde_json::Map::new();
        let mut todo = vec!["assets/manifest.json".to_string()];
        while let Some(path) = todo.pop() {
            let text = std::fs::read_to_string(public.join(&path)).unwrap();
            let json: serde_json::Value = serde_json::from_str(&text).unwrap();
            for pack in json["packs"].as_array().into_iter().flatten() {
                let base = Url::parse(&format!("http://x/{path}"), None).unwrap();
                todo.push(
                    Url::parse(pack.as_str().unwrap(), Some(&base))
                        .unwrap()
                        .pathname()[1..]
                        .to_string(),
                );
            }
            files.insert(path, json.to_string().into());
        }
        serde_json::json!({ "files": files, "hashes": { "assets/manifest.json": "0123456789ab" }, "built": ["assets/a.js"] }).to_string()
    }

    #[test]
    fn the_registry_builds_from_the_bundle_with_hashes_applied() {
        let bundle = Bundle::parse(&real_bundle()).unwrap();
        assert_eq!(bundle.built, ["assets/a.js"]);
        let page = Url::parse("https://x.test/play/index.html", None).unwrap();
        let base = Url::parse("/play/", Some(&page)).unwrap();
        let mut build = BuildQuery::new(Some("b1".into()), page);
        build.use_hashes(bundle.hashes.as_ref().unwrap(), base.clone());
        // A hashed file is asked for by its hash; the bundle finds it by its plain path either way.
        let manifest = "https://x.test/play/assets/manifest.json";
        assert_eq!(
            build.with_build(manifest),
            format!("{manifest}?h=0123456789ab")
        );
        let mut manifests = Vec::new();
        let mut todo = vec![Url::parse(manifest, None).unwrap()];
        while let Some(url) = todo.pop() {
            let m: Manifest = serde_json::from_str(
                bundle
                    .file(&build, &base, &build.with_build(&url.href()))
                    .unwrap(),
            )
            .unwrap();
            todo.extend(
                m.packs
                    .iter()
                    .flatten()
                    .map(|p| Url::parse(p, Some(&url)).unwrap()),
            );
            manifests.push((url, m));
        }
        assert!(manifests.len() > 1, "the manifest lists packs");
        let registry = AssetRegistry::from_manifests(&build, &manifests);
        assert!(
            !registry
                .keys(client_base::assets_types::AssetType::Model)
                .is_empty()
        );
        // Another origin, or a file with a query of its own, is not in the bundle.
        assert!(
            bundle
                .file(
                    &build,
                    &base,
                    "https://other.test/play/assets/manifest.json"
                )
                .is_none()
        );
        assert!(
            bundle
                .file(
                    &build,
                    &base,
                    "https://x.test/play/assets/manifest.json?pack=1"
                )
                .is_none()
        );
    }
}
