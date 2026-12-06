//! Model files and their cache (`web/src/ml/assets.ts`): fetched once with progress and kept in the Cache API, so
//! the next session starts without downloading. Each worker kind has its own versioned cache (`prefix` + version);
//! older versions of the same prefix are deleted, and files the version no longer uses are pruned.
//!
//! Different from today: the bytes never gather in memory. A file is handed to a sink chunk by chunk (the weights'
//! loader writes them to the GPU as they come), unpacked on the way when it is `packed`, and checked by an
//! incremental SHA-256 of the unpacked bytes. A file whose SHA-256 differs is an error and is not kept in the cache.
//! The ONNX runtime's shared cache is gone with the runtime.
//!
//! The logic is generic over a `Backend` (the Cache API and `fetch` on the web in `web`, a fake in the tests).

use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::future::Future;

/// What a sink may hand back to wait for: the GPU's buffers made from the header, say.
pub type Step = std::pin::Pin<Box<dyn Future<Output = Result<(), String>>>>;

/// Where a file's bytes go, chunk by chunk (an error ends the load).
pub type Sink<'a> = dyn FnMut(&[u8]) -> Option<Step> + 'a;

/// A file shipped gzipped (by `ml-pack`): its name ends in `z` (`model.llpkz`, `model_q4.onnx_dataz`), not `.gz`,
/// which servers would send with `Content-Encoding: gzip` for the browser to unpack on its own. Kept packed in the
/// cache.
pub fn packed(url: &str) -> bool {
    let name = url.split(['?', '#']).next().unwrap_or(url);
    ["llpkz", "onnxz", "onnx_dataz", "lexz", "lltkz"]
        .iter()
        .any(|e| name.ends_with(&format!(".{e}")))
}

/// A model's file: where, its download size in bytes (progress bars), and the SHA-256 of the unpacked file if
/// known. `built`: a file Vite makes (unhashed in dev), fetched fresh there instead of from the cache.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModelFile {
    pub url: String,
    pub size: u64,
    pub sha256: Option<String>,
    pub built: bool,
}

impl ModelFile {
    pub fn new(url: &str, size: u64, sha256: Option<&str>) -> ModelFile {
        ModelFile {
            url: url.into(),
            size,
            sha256: sha256.map(String::from),
            built: false,
        }
    }
}

/// A stream of bytes (unpacked when the file is `packed`).
pub trait Source {
    /// The next chunk, or None at the end.
    fn next(&mut self) -> impl Future<Output = Result<Option<Vec<u8>>, String>>;
}

/// The cache and the network.
pub trait Backend {
    type Src: Source;
    /// What a download keeps for the cache (the web's cloned response).
    type Keep;
    fn open_cache(&self, name: &str) -> impl Future<Output = bool>;
    fn cache_names(&self) -> impl Future<Output = Vec<String>>;
    fn delete_cache(&self, name: &str) -> impl Future<Output = ()>;
    fn keys(&self, cache: &str) -> impl Future<Output = Vec<String>>;
    fn delete(&self, cache: &str, url: &str) -> impl Future<Output = ()>;
    /// The cached file's bytes, as stored; `unpack`: gunzipped on the way.
    fn cached(
        &self,
        cache: &str,
        url: &str,
        unpack: bool,
    ) -> impl Future<Output = Option<Self::Src>>;
    /// A download: the unpacked bytes and what to keep. With a `cache`, the web starts keeping the file as it comes
    /// (a clone of the response is read beside the original: the browser, not wasm memory, holds it).
    fn download(
        &self,
        cache: Option<&str>,
        url: &str,
        unpack: bool,
    ) -> impl Future<Output = Result<(Self::Src, Self::Keep), String>>;
    /// The download ended: `ok` and it stays under `url` in `cache` (as it came, packed), else nothing of it does.
    /// Errors (no space) are ignored by the caller.
    fn finish(
        &self,
        cache: Option<&str>,
        url: &str,
        keep: Self::Keep,
        ok: bool,
    ) -> impl Future<Output = Result<(), String>>;
}

/// This version's cache (`name`); caches of earlier versions (same `prefix`) are deleted. False without a Cache API.
pub async fn open_cache<B: Backend>(b: &B, prefix: &str, name: &str) -> bool {
    for old in b.cache_names().await {
        if old.starts_with(prefix) && old != name {
            b.delete_cache(&old).await;
        }
    }
    b.open_cache(name).await
}

/// Drops cached files this version no longer uses (models no longer used).
pub async fn prune<B: Backend>(b: &B, cache: &str, keep: &[&str]) {
    let wanted: HashSet<&str> = keep.iter().copied().collect();
    for k in b.keys(cache).await {
        if !wanted.contains(k.as_str()) {
            b.delete(cache, &k).await;
        }
    }
}

pub fn hex(digest: &[u8]) -> String {
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// The file's bytes from the cache, or downloaded, chunk by chunk to `sink` (which may fail: the load is then
/// dropped), with `progress` the bytes so far. Checked against the file's SHA-256 (downloads only, as today) and
/// then cached; a mismatch is an error and nothing is cached. `cache`: None for no cache (or a `built` file in dev).
pub async fn fetch_cached<B: Backend>(
    b: &B,
    cache: Option<&str>,
    file: &ModelFile,
    sink: &mut Sink<'_>,
    progress: &mut dyn FnMut(u64),
) -> Result<(), String> {
    let unpack = packed(&file.url);
    let mut loaded = 0u64;
    if let Some(c) = cache
        && let Some(mut src) = b.cached(c, &file.url, unpack).await
    {
        while let Some(chunk) = src.next().await? {
            loaded += chunk.len() as u64;
            if let Some(step) = sink(&chunk) {
                step.await?;
            }
            progress(loaded);
        }
        return Ok(());
    }
    let (mut src, keep) = b.download(cache, &file.url, unpack).await?;
    let mut sha = Sha256::new();
    let mut run = async || -> Result<(), String> {
        while let Some(chunk) = src.next().await? {
            sha.update(&chunk);
            loaded += chunk.len() as u64;
            if let Some(step) = sink(&chunk) {
                step.await?;
            }
            progress(loaded);
        }
        Ok(())
    };
    let mut result = run().await;
    if result.is_ok()
        && let Some(want) = &file.sha256
        && hex(&sha.finalize()) != *want
    {
        result = Err(format!(
            "{}: not the file expected (SHA-256 differs)",
            file.url
        ));
    }
    let _ = b.finish(cache, &file.url, keep, result.is_ok()).await;
    result
}

/// Every file in order (each to `sink` with its index), the bytes `progress` so far of the total. Files the cache
/// no longer needs are dropped afterwards.
pub async fn fetch_files<B: Backend>(
    b: &B,
    prefix: &str,
    name: &str,
    files: &[ModelFile],
    dev: bool,
    sink: &mut dyn FnMut(usize, &[u8]) -> Option<Step>,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<(), String> {
    let total: u64 = files.iter().map(|f| f.size).sum();
    let cache = open_cache(b, prefix, name).await.then_some(name);
    let mut before = 0u64;
    for (i, f) in files.iter().enumerate() {
        let use_cache = if f.built && dev { None } else { cache };
        fetch_cached(b, use_cache, f, &mut |c| sink(i, c), &mut |n| {
            progress(before + n.min(f.size), total)
        })
        .await?;
        before += f.size;
    }
    if cache.is_some() {
        let urls: Vec<&str> = files.iter().map(|f| f.url.as_str()).collect();
        prune(b, name, &urls).await;
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod fake {
    use super::*;
    use std::cell::RefCell;
    use std::collections::BTreeMap;
    use std::io::Write;

    /// A network and cache in memory; a file is served in chunks of 4 bytes.
    #[derive(Default)]
    pub struct Fake {
        pub net: BTreeMap<String, Vec<u8>>,
        pub caches: RefCell<BTreeMap<String, BTreeMap<String, Vec<u8>>>>,
        pub fetches: RefCell<Vec<String>>,
    }

    pub struct Chunks(Vec<u8>, usize);
    impl Source for Chunks {
        async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
            if self.1 >= self.0.len() {
                return Ok(None);
            }
            let end = (self.1 + 4).min(self.0.len());
            let c = self.0[self.1..end].to_vec();
            self.1 = end;
            Ok(Some(c))
        }
    }

    fn gunzip(b: &[u8]) -> Vec<u8> {
        use std::io::Read;
        let mut out = vec![];
        flate2::read::GzDecoder::new(b)
            .read_to_end(&mut out)
            .unwrap();
        out
    }

    pub fn gzip(b: &[u8]) -> Vec<u8> {
        let mut e = flate2::write::GzEncoder::new(vec![], flate2::Compression::fast());
        e.write_all(b).unwrap();
        e.finish().unwrap()
    }

    impl Backend for Fake {
        type Src = Chunks;
        type Keep = Vec<u8>;
        async fn open_cache(&self, name: &str) -> bool {
            self.caches.borrow_mut().entry(name.into()).or_default();
            true
        }
        async fn cache_names(&self) -> Vec<String> {
            self.caches.borrow().keys().cloned().collect()
        }
        async fn delete_cache(&self, name: &str) {
            self.caches.borrow_mut().remove(name);
        }
        async fn keys(&self, cache: &str) -> Vec<String> {
            self.caches.borrow()[cache].keys().cloned().collect()
        }
        async fn delete(&self, cache: &str, url: &str) {
            self.caches.borrow_mut().get_mut(cache).unwrap().remove(url);
        }
        async fn cached(&self, cache: &str, url: &str, unpack: bool) -> Option<Chunks> {
            let b = self.caches.borrow().get(cache)?.get(url)?.clone();
            Some(Chunks(if unpack { gunzip(&b) } else { b }, 0))
        }
        async fn download(
            &self,
            _: Option<&str>,
            url: &str,
            unpack: bool,
        ) -> Result<(Chunks, Vec<u8>), String> {
            self.fetches.borrow_mut().push(url.into());
            let b = self.net.get(url).ok_or(format!("{url}: HTTP 404"))?;
            Ok((
                Chunks(if unpack { gunzip(b) } else { b.clone() }, 0),
                b.clone(),
            ))
        }
        async fn finish(
            &self,
            cache: Option<&str>,
            url: &str,
            keep: Vec<u8>,
            ok: bool,
        ) -> Result<(), String> {
            if let (Some(c), true) = (cache, ok) {
                self.caches
                    .borrow_mut()
                    .get_mut(c)
                    .ok_or("no cache")?
                    .insert(url.into(), keep);
            }
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    fn run<T>(f: impl Future<Output = T>) -> T {
        pollster::block_on(f)
    }

    fn sha(b: &[u8]) -> String {
        hex(&Sha256::digest(b))
    }

    /// `talkClean.test.ts` "fetchCached": a file whose SHA-256 differs throws and is not cached.
    #[test]
    fn a_file_whose_sha256_differs_throws_and_is_not_cached() {
        let mut f = Fake::default();
        f.net
            .insert("https://x.test/model.json".into(), vec![1, 2, 3]);
        run(f.open_cache("c"));
        let file = ModelFile::new("https://x.test/model.json", 3, Some(&"0".repeat(64)));
        let err = run(fetch_cached(
            &f,
            Some("c"),
            &file,
            &mut |_| None,
            &mut |_| {},
        ));
        assert!(err.unwrap_err().contains("SHA-256 differs"));
        assert!(f.caches.borrow()["c"].is_empty());
    }

    #[test]
    fn a_download_is_kept_packed_and_the_next_read_comes_from_the_cache_unpacked() {
        let plain: Vec<u8> = (0..=255u8).cycle().take(1000).collect();
        let mut f = Fake::default();
        f.net.insert("m/model.llpkz".into(), gzip(&plain));
        run(f.open_cache("c"));
        let file = ModelFile::new("m/model.llpkz", 100, Some(&sha(&plain)));
        let (mut got, mut last) = (vec![], 0);
        run(fetch_cached(
            &f,
            Some("c"),
            &file,
            &mut |c| {
                got.extend_from_slice(c);
                None
            },
            &mut |n| last = n,
        ))
        .unwrap();
        assert_eq!(got, plain);
        assert_eq!(last, 1000);
        assert_eq!(
            f.caches.borrow()["c"]["m/model.llpkz"],
            gzip(&plain),
            "kept as it came"
        );
        let mut again = vec![];
        run(fetch_cached(
            &f,
            Some("c"),
            &file,
            &mut |c| {
                again.extend_from_slice(c);
                None
            },
            &mut |_| {},
        ))
        .unwrap();
        assert_eq!(again, plain);
        assert_eq!(f.fetches.borrow().len(), 1, "no second download");
    }

    #[test]
    fn a_sink_that_fails_stops_the_load_and_keeps_nothing() {
        let mut f = Fake::default();
        f.net.insert("a.bin".into(), vec![0; 40]);
        run(f.open_cache("c"));
        let file = ModelFile::new("a.bin", 40, None);
        let mut n = 0;
        let r = run(fetch_cached(
            &f,
            Some("c"),
            &file,
            &mut |_| {
                n += 1;
                (n == 3).then(|| Box::pin(async { Err("device lost".to_string()) }) as Step)
            },
            &mut |_| {},
        ));
        assert_eq!(r.unwrap_err(), "device lost");
        assert!(f.caches.borrow()["c"].is_empty());
    }

    #[test]
    fn older_versions_and_unused_files_are_dropped_and_progress_counts_the_total() {
        let mut f = Fake::default();
        f.net.insert("a.bin".into(), vec![1; 10]);
        f.net.insert("b.bin".into(), vec![2; 30]);
        f.caches
            .borrow_mut()
            .insert("littlelives-llm-v1".into(), Default::default());
        f.caches
            .borrow_mut()
            .insert("other-v1".into(), Default::default());
        run(f.open_cache("littlelives-llm-v2"));
        f.caches
            .borrow_mut()
            .get_mut("littlelives-llm-v2")
            .unwrap()
            .insert("old.bin".into(), vec![9]);
        let files = [
            ModelFile::new("a.bin", 10, None),
            ModelFile::new("b.bin", 30, None),
        ];
        let (mut seen, mut marks) = (vec![vec![]; 2], vec![]);
        run(fetch_files(
            &f,
            "littlelives-llm-",
            "littlelives-llm-v2",
            &files,
            false,
            &mut |i, c| {
                seen[i].extend_from_slice(c);
                None
            },
            &mut |l, t| marks.push((l, t)),
        ))
        .unwrap();
        assert_eq!(seen, vec![vec![1; 10], vec![2; 30]]);
        assert_eq!(marks.last(), Some(&(40, 40)));
        assert!(marks.windows(2).all(|w| w[0].0 <= w[1].0));
        let names: Vec<String> = f.caches.borrow().keys().cloned().collect();
        assert_eq!(names, ["littlelives-llm-v2", "other-v1"]);
        let kept: Vec<String> = f.caches.borrow()["littlelives-llm-v2"]
            .keys()
            .cloned()
            .collect();
        assert_eq!(kept, ["a.bin", "b.bin"]);
    }

    #[test]
    fn built_files_skip_the_cache_in_dev_and_packed_names_end_in_z() {
        let mut f = Fake::default();
        f.net.insert("a.bin".into(), vec![1; 4]);
        let mut file = ModelFile::new("a.bin", 4, None);
        file.built = true;
        run(fetch_files(
            &f,
            "p-",
            "p-v1",
            &[file],
            true,
            &mut |_, _| None,
            &mut |_, _| {},
        ))
        .unwrap();
        assert!(f.caches.borrow()["p-v1"].is_empty());
        assert!(
            packed("llm/model.llpkz?x=1")
                && packed("a/model_q4.onnx_dataz")
                && !packed("a/model.llpk")
                && !packed("a.json.gz")
        );
    }
}

/// The Cache API and `fetch` in a worker (or a page), through `Reflect` so no web-sys feature list has to follow.
#[cfg(target_arch = "wasm32")]
pub mod web {
    use super::*;
    use js_sys::{Array, Function, Promise, Reflect, Uint8Array};
    use wasm_bindgen::{JsCast, JsValue};
    use wasm_bindgen_futures::JsFuture;

    fn get(o: &JsValue, k: &str) -> JsValue {
        Reflect::get(o, &k.into()).unwrap_or(JsValue::UNDEFINED)
    }

    async fn call(o: &JsValue, m: &str, args: &[JsValue]) -> Result<JsValue, String> {
        let f: Function = get(o, m).dyn_into().map_err(|_| format!("no {m}"))?;
        let a: Array = args.iter().collect();
        let r = Reflect::apply(&f, o, &a).map_err(|e| format!("{e:?}"))?;
        JsFuture::from(Promise::resolve(&r))
            .await
            .map_err(|e| format!("{m}: {e:?}"))
    }

    /// The browser's `caches` and `fetch`.
    pub struct Web;

    pub struct Reader(web_sys::ReadableStreamDefaultReader);

    impl Source for Reader {
        async fn next(&mut self) -> Result<Option<Vec<u8>>, String> {
            let r = JsFuture::from(self.0.read())
                .await
                .map_err(|e| format!("{e:?}"))?;
            if get(&r, "done").is_truthy() {
                return Ok(None);
            }
            Ok(Some(
                get(&r, "value").unchecked_into::<Uint8Array>().to_vec(),
            ))
        }
    }

    fn caches() -> JsValue {
        get(&js_sys::global(), "caches")
    }

    fn reader(body: web_sys::ReadableStream, unpack: bool) -> Result<Reader, String> {
        let body = if unpack {
            // (web-sys has DecompressionStream only behind its unstable cfg: through Reflect.)
            let ctor: Function = get(&js_sys::global(), "DecompressionStream")
                .dyn_into()
                .map_err(|_| "no DecompressionStream")?;
            let ds = Reflect::construct(&ctor, &Array::of1(&"gzip".into()))
                .map_err(|e| format!("{e:?}"))?;
            body.pipe_through(&web_sys::ReadableWritablePair::new(
                &get(&ds, "readable").unchecked_into(),
                &get(&ds, "writable").unchecked_into(),
            ))
        } else {
            body
        };
        Ok(Reader(body.get_reader().unchecked_into()))
    }

    /// A download being kept: the `cache.put` already running on the response's clone.
    pub struct Keep(Option<Promise>);

    impl Backend for Web {
        type Src = Reader;
        type Keep = Keep;

        async fn open_cache(&self, name: &str) -> bool {
            !caches().is_undefined() && call(&caches(), "open", &[name.into()]).await.is_ok()
        }
        async fn cache_names(&self) -> Vec<String> {
            if caches().is_undefined() {
                return vec![];
            }
            call(&caches(), "keys", &[])
                .await
                .map(|k| {
                    Array::from(&k)
                        .iter()
                        .filter_map(|n| n.as_string())
                        .collect()
                })
                .unwrap_or_default()
        }
        async fn delete_cache(&self, name: &str) {
            let _ = call(&caches(), "delete", &[name.into()]).await;
        }
        async fn keys(&self, cache: &str) -> Vec<String> {
            let Ok(c) = call(&caches(), "open", &[cache.into()]).await else {
                return vec![];
            };
            call(&c, "keys", &[])
                .await
                .map(|k| {
                    Array::from(&k)
                        .iter()
                        .filter_map(|r| get(&r, "url").as_string())
                        .collect()
                })
                .unwrap_or_default()
        }
        async fn delete(&self, cache: &str, url: &str) {
            if let Ok(c) = call(&caches(), "open", &[cache.into()]).await {
                let _ = call(&c, "delete", &[url.into()]).await;
            }
        }
        async fn cached(&self, cache: &str, url: &str, unpack: bool) -> Option<Reader> {
            let c = call(&caches(), "open", &[cache.into()]).await.ok()?;
            let hit = call(&c, "match", &[url.into()]).await.ok()?;
            if hit.is_undefined() {
                return None;
            }
            reader(hit.unchecked_into::<web_sys::Response>().body()?, unpack).ok()
        }
        async fn download(
            &self,
            cache: Option<&str>,
            url: &str,
            unpack: bool,
        ) -> Result<(Reader, Keep), String> {
            let r = call(&js_sys::global(), "fetch", &[url.into()])
                .await
                .map_err(|e| format!("{url}: {e}"))?;
            let resp: web_sys::Response = r.unchecked_into();
            if !resp.ok() {
                return Err(format!("{url}: HTTP {}", resp.status()));
            }
            let keep = match cache {
                Some(c) => {
                    let copy = resp.clone().map_err(|e| format!("{e:?}"))?;
                    let c = call(&caches(), "open", &[c.into()]).await?;
                    let put: Function = get(&c, "put").dyn_into().map_err(|_| "no put")?;
                    put.call2(&c, &url.into(), &copy)
                        .ok()
                        .map(|p| Promise::resolve(&p))
                }
                None => None,
            };
            Ok((reader(resp.body().ok_or("no body")?, unpack)?, Keep(keep)))
        }
        async fn finish(
            &self,
            cache: Option<&str>,
            url: &str,
            keep: Keep,
            ok: bool,
        ) -> Result<(), String> {
            let Some(p) = keep.0 else { return Ok(()) };
            // (The put ends when the clone's body was read to its end, so a failed load waits for the rest of the
            // download here, then the entry goes.)
            let put = JsFuture::from(p)
                .await
                .map(|_| ())
                .map_err(|e| format!("{e:?}"));
            if (put.is_err() || !ok)
                && let Some(c) = cache
            {
                self.delete(c, url).await;
            }
            put
        }
    }
}
