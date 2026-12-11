//! `cargo site [--bench] [--dev] [--no-build] [--out <dir>]`: the game's site, into `web/.site/` (or `--out`),
//! laid out as Pages serves it:
//!
//! - the Rust client's files (`loader`, below): the page `index.html` and the hashed modules, glue and generated
//!   entries in `assets/`; `index.html` sends `/` there;
//! - `web/public/` (a `--bench` site without the voice and language models, and without the licence file);
//! - the compressed copies of `cargo assets` in `assets/`, the sources they replace dropped (`LL_ASSETS=source`:
//!   sources only), and every `manifest.json` without its spaces;
//! - `bundle.json`: the texts every start reads, the content hash of every data file, the build's hashed files;
//! - `isolation-sw.js`, the Rust service worker (`client-sw`'s `sw_main`; `loader` writes it), stamped with
//!   this build's id, so a returning browser installs it and drops the last build's cache; the page's `bundle.json` entry stamped with the same id (the client reads `bundle.json?v=<id>`);
//! - `THIRD-PARTY-LICENSES.txt` (`cargo licenses`).
//!
//! `loader` is `cargo client-loader`: it writes `web/.rs/`, which `cargo serve` serves at `/`.

use regex::Regex;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The modules: their package under `web/.rs/pkg/`, the library's file stem, and the name they ship under.
const MODULES: [(&str, &str, &str); 4] = [
    ("shell", "client_shell", "client-shell"),
    ("client", "client", "client"),
    ("simworker", "sim_worker", "sim"),
    ("ml", "client_ml", "client-ml"),
];
/// The worker entries: the script's name, the module it starts, and the module's entry function.
const WORKERS: [(&str, &str, &str); 4] = [
    ("client-worker", "client", "client_main"),
    ("job-worker", "client", "job_main"),
    ("sim-worker", "sim", "sim_main"),
    ("ml-worker", "client-ml", "ml_main"),
];
/// The audio engine: its package (a bare module, no wasm-bindgen), the module's file, the names it and its
/// processor ship under.
const AUDIO: (&str, &str, &str, &str) = (
    "audio",
    "audio_engine.wasm",
    "audio-engine",
    "audio-worklet",
);
/// The service worker's module (`client-sw`): its package and library stem; inlined in `isolation-sw.js`, not shipped.
const SW: (&str, &str) = ("sw", "client_sw");
/// The audio worklet's processor: the engine instantiated from the compiled module in
/// `processorOptions` (the scope has no `TextDecoder` for wasm-bindgen's glue, and no `fetch`); each quantum the
/// ring's new records copied in with one `set` (two across its end), `process` called, the channels copied out,
/// the one stage slice the engine asks for copied into its memory, its stats copied to the ring's header. Views
/// are made once: the memory is fixed. `clock` (optional): a Float64Array another thread keeps at
/// `performance.now()`, which the scope lacks; the quantum's time goes to the next `process`. The layout is
/// `client-web`'s `audio` (header words, stats at word 64, records from byte 512) and `audio-engine`'s exports.
const WORKLET: &str = r#"class Mixer extends AudioWorkletProcessor {
  constructor({ processorOptions: o }) {
    super();
    const e = (this.e = new WebAssembly.Instance(o.module, {}).exports), m = e.memory.buffer;
    e.init(sampleRate);
    this.h = new Int32Array(o.ring, 0, 128);
    this.r = new Uint8Array(o.ring, 512);
    this.cap = this.r.length / 16;
    this.cmd = new Uint8Array(m, e.cmd_ptr(), e.cmd_cap() * 16);
    this.out = new Float32Array(m, e.out_ptr(), 256);
    this.cp = new Uint32Array(m, e.copy_ptr(), 3);
    this.st = new Int32Array(m, e.stats_ptr(), 64);
    this.heap = new Float32Array(m);
    this.stage = new Float32Array(o.stage);
    this.clock = o.clock ? new Float64Array(o.clock) : null;
    this.spent = -1;
  }
  process(_, [[l, r]]) {
    const t = this.clock ? this.clock[0] : 0, h = this.h, at = h[1] >>> 0;
    const n = Math.min((Atomics.load(h, 0) - at) >>> 0, this.cmd.length / 16), i = at % this.cap, a = Math.min(n, this.cap - i);
    this.cmd.set(this.r.subarray(i * 16, (i + a) * 16));
    if (a < n) this.cmd.set(this.r.subarray(0, (n - a) * 16), a * 16);
    this.e.process(n, this.spent);
    Atomics.store(h, 1, at + n);
    l.set(this.out.subarray(0, 128));
    if (r) r.set(this.out.subarray(128));
    const c = this.cp;
    if (c[2]) this.heap.set(this.stage.subarray(c[0], c[0] + c[2]), c[1]);
    h.set(this.st, 64);
    if (this.clock) this.spent = (this.clock[0] - t) * 1000;
    return true;
  }
}
registerProcessor('mixer', Mixer);
"#;
/// Where the page's generated line goes in `web/pages/index.html`.
const MARKER: &str = "<!-- client-loader -->";
/// The page's `bundle.json` entry before `build` stamps the build's id into it.
const BUNDLE_DEV: &str = "bundle.json?v=dev";
/// The folders below the site whose files the game fetches through `with_build`: hashed in `bundle.json`.
const DATA_DIRS: [&str; 2] = ["assets", "content"];
/// The folders of `public/` a bench site leaves out (290 MB a bench never asks for).
const BENCH_LEFT_OUT: [&str; 2] = ["llm", "voice"];
/// What `cargo fetch-voice`, `cargo fetch-llm` and `cargo ml-pack` read to make the packs, below `public/`: the
/// client downloads the packs (`llm/lfm2.5-350m/model.llpkz` and `tokenizer.lltk`, `voice/supertonic-3/tts.llpkz`,
/// `voice/en-us.lexz`: `ml::service`) and none of these (302 MB), so the site leaves them out.
const PACK_INPUTS: [&str; 20] = [
    "llm/lfm2.5-350m/model_q4.onnx",
    "llm/lfm2.5-350m/model_q4.onnx_dataz",
    "llm/lfm2.5-350m/tokenizer.json",
    "llm/lfm2.5-350m/tokenizer_config.json",
    "voice/supertonic-3/duration_predictor.onnxz",
    "voice/supertonic-3/text_encoder.onnxz",
    "voice/supertonic-3/vector_estimator.onnxz",
    "voice/supertonic-3/vocoder.onnxz",
    "voice/supertonic-3/tts.json",
    "voice/supertonic-3/unicode_indexer.json",
    "voice/supertonic-3/F1.json",
    "voice/supertonic-3/F2.json",
    "voice/supertonic-3/F3.json",
    "voice/supertonic-3/F4.json",
    "voice/supertonic-3/F5.json",
    "voice/supertonic-3/M1.json",
    "voice/supertonic-3/M2.json",
    "voice/supertonic-3/M3.json",
    "voice/supertonic-3/M4.json",
    "voice/supertonic-3/M5.json",
];
/// How `loader` builds: the `client-dev` profile without wasm-opt and the client's `dev` feature (`dev`), the client's
/// `bench` feature (with `dev`), or the packages taken as they are in `web/.rs/pkg/` (`build` false).
#[derive(Clone, Copy, Debug, Default)]
pub struct Loader {
    pub dev: bool,
    pub bench: bool,
    pub no_build: bool,
}

/// `cargo client-loader [--dev] [--bench] [--no-build]`.
pub fn client_loader_main(args: &[String]) -> i32 {
    let mut opts = Loader::default();
    for arg in args {
        match arg.as_str() {
            "--dev" => opts.dev = true,
            "--bench" => opts.bench = true,
            "--no-build" => opts.no_build = true,
            _ => {
                eprintln!("client-loader: unknown argument {arg} (--dev, --bench, --no-build)");
                return 2;
            }
        }
    }
    match loader(&crate::repo_root(), opts) {
        Ok(()) => 0,
        Err(err) => {
            eprintln!("client-loader: {err}");
            1
        }
    }
}

/// `cargo site [--dev] [--bench] [--no-build] [--out <dir>]`.
pub fn main_with(args: &[String]) -> i32 {
    let root = crate::repo_root();
    let mut opts = Loader::default();
    let mut out = root.join("web/.site");
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dev" => opts.dev = true,
            "--bench" => opts.bench = true,
            "--no-build" => opts.no_build = true,
            "--out" if i + 1 < args.len() => {
                i += 1;
                out = PathBuf::from(&args[i]);
            }
            other => {
                eprintln!(
                    "usage: cargo site [--dev] [--bench] [--no-build] [--out <dir>] (not {other})"
                );
                return 2;
            }
        }
        i += 1;
    }
    let source = std::env::var("LL_ASSETS").is_ok_and(|v| v == "source");
    let started = std::time::Instant::now();
    match build(&root, &out, opts, source) {
        Ok(id) => {
            println!(
                "site: {} (build {id}) in {:.1} s",
                out.display(),
                started.elapsed().as_secs_f64()
            );
            0
        }
        Err(err) => {
            eprintln!("site: {err}");
            1
        }
    }
}

/// The client's site in `web/.rs/`, laid out as it is deployed: the page `index.html` and
/// the hashed files `assets/<name>-<8 hex>.{js,wasm}`.
///
/// - Builds the shell's, the client's, the sim worker's, the ML's, the audio engine's and the service worker's wasm
///   packages through `tools/wasm-cache.sh` (release; `dev` in the `client-dev` profile without wasm-opt, the client
///   with its `dev` feature; `bench` the client with its `bench` and `dev` features), unless `no_build`.
/// - Copies each module and its wasm-bindgen glue under its content hash, so the isolation service worker keeps
///   them across builds (its `HASHED` rule: names directly under `assets/`).
/// - Writes the generated JavaScript, the only JavaScript the client has: one entry script a worker kind (import
///   the glue, take the shell's compiled module, call the entry with the first message), the audio worklet's
///   processor (`WORKLET`: the engine has no glue) beside the engine's bare module, and the page's one line
///   (import the shell's glue, start it, call `shell_main` with the site's other files by plain name), put in place
///   of `<!-- client-loader -->` in the static page `web/pages/index.html`; and the service worker `web/.rs/isolation-sw.js` (`service_worker`).
pub fn loader(root: &Path, opts: Loader) -> Result<(), String> {
    if !opts.no_build {
        let profile = if opts.dev { "client-dev" } else { "release" };
        // (`dev` has the client's dev feature too: its pages and the dev play log.)
        let features = match (opts.bench, opts.dev) {
            (true, _) => "bench,dev",
            (false, true) => "dev",
            (false, false) => "",
        };
        // Start `client` slightly ahead so it acquires Cargo's target lock and compiles the shared
        // dependencies once; once its `cargo build` finishes and enters `wasm-opt`, the other
        // packages build and run `wasm-opt` concurrently.
        let pkgs = ["client", "simworker", "shell", "ml", AUDIO.0, SW.0];
        std::thread::scope(|s| {
            let mut handles = Vec::with_capacity(pkgs.len());
            for (idx, pkg) in pkgs.into_iter().enumerate() {
                if idx == 1 {
                    std::thread::sleep(std::time::Duration::from_millis(250));
                }
                handles.push(s.spawn(move || -> Result<(), String> {
                    let mut cmd = Command::new(root.join("tools/wasm-cache.sh"));
                    cmd.arg(pkg).current_dir(root);
                    cmd.env("LL_RS_PROFILE", profile);
                    cmd.env("LL_RS_FEATURES", features);
                    let status = cmd
                        .status()
                        .map_err(|e| format!("tools/wasm-cache.sh: {e}"))?;
                    if !status.success() {
                        return Err(format!("tools/wasm-cache.sh {pkg} failed"));
                    }
                    Ok(())
                }));
            }
            for h in handles {
                h.join()
                    .map_err(|_| "wasm-cache thread panicked".to_string())??;
            }
            Ok::<(), String>(())
        })?;
    }

    let site = root.join("web/.rs");
    let assets = site.join("assets");
    for dir in [site.join("rs"), assets.clone()] {
        if dir.exists() {
            std::fs::remove_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    }
    let mut glue = Vec::new();
    let mut wasm = Vec::new();
    for (pkg, lib, name) in MODULES {
        let dir = site.join("pkg").join(pkg);
        if dir.join("snippets").exists() {
            return Err(format!(
                "{}: snippets (inline JS) are not shipped: no hand-written JavaScript",
                dir.display()
            ));
        }
        glue.push(put(
            &assets,
            name,
            "js",
            &read(&dir.join(format!("{lib}.js")))?,
        )?);
        wasm.push(put(
            &assets,
            name,
            "wasm",
            &read(&dir.join(format!("{lib}_bg.wasm")))?,
        )?);
    }
    let mut workers = Vec::new();
    for (name, module, entry) in WORKERS {
        let index = MODULES
            .iter()
            .position(|m| m.2 == module)
            .expect("a worker's module is in MODULES");
        workers.push(put(
            &assets,
            name,
            "js",
            worker_entry(&glue[index], entry).as_bytes(),
        )?);
    }

    // (The engine and its processor are in the page's line by their plain names: the shell's sound module makes the
    // context and connects them at the first gesture.)
    let audio = site.join("pkg").join(AUDIO.0).join(AUDIO.1);
    let audio = [
        put(&assets, AUDIO.2, "wasm", &read(&audio)?)?,
        put(&assets, AUDIO.3, "js", WORKLET.as_bytes())?,
    ];

    let sw = site.join("pkg").join(SW.0);
    let sw = service_worker(
        &text(&sw.join(format!("{}.js", SW.1)))?,
        &read(&sw.join(format!("{}_bg.wasm", SW.1)))?,
    );
    std::fs::write(site.join("isolation-sw.js"), sw)
        .map_err(|e| format!("isolation-sw.js: {e}"))?;

    let template = root.join("web/pages/index.html");
    // (The shell gets every other file by its plain name: its own two are in the page's line.)
    let files: Vec<&str> = glue[1..]
        .iter()
        .chain(&wasm[1..])
        .chain(&workers)
        .chain(&audio)
        .map(String::as_str)
        .collect();
    let page = page(&text(&template)?, &glue[0], &wasm[0], &files)?;
    std::fs::write(site.join("index.html"), page).map_err(|e| format!("index.html: {e}"))?;
    for file in glue.iter().chain(&wasm).chain(&workers).chain(&audio) {
        let size = std::fs::metadata(assets.join(file))
            .map(|m| m.len())
            .unwrap_or(0);
        println!("web/.rs/assets/{file} {:.1} KB", size as f64 / 1024.0);
    }
    Ok(())
}

/// The whole site into `out` (see the module's doc); returns the build's id.
pub fn build(root: &Path, out: &Path, opts: Loader, source: bool) -> Result<String, String> {
    let id = build_id(root);
    let public = root.join("web/public");
    let assets_out = root.join("web/.assets/out");
    let hashed = hashed_rule();
    // (No file of public/assets may look like a build's: the service worker would keep it for good.)
    for entry in
        std::fs::read_dir(public.join("assets")).map_err(|e| format!("public/assets: {e}"))?
    {
        let name = entry.map_err(|e| e.to_string())?.file_name();
        if hashed.is_match(&name.to_string_lossy()) {
            return Err(format!(
                "public/assets/{} looks like a hashed build file (the service worker would keep it for good)",
                name.to_string_lossy()
            ));
        }
    }

    // The client's wasm (minutes when not cached) beside the asset copies (minutes when not cached).
    let (built, encoded) = std::thread::scope(|s| {
        let encoding = s.spawn(|| {
            if source {
                return Ok(());
            }
            match crate::assets::main_with(&[]) {
                0 => Ok(()),
                code => Err(format!("cargo assets: exit {code}")),
            }
        });
        (
            loader(root, opts),
            encoding
                .join()
                .unwrap_or_else(|_| Err("cargo assets panicked".into())),
        )
    });
    built?;
    encoded?;

    if out.exists() {
        std::fs::remove_dir_all(out).map_err(|e| format!("{}: {e}", out.display()))?;
    }
    let left_out: &[&str] = if opts.bench { &BENCH_LEFT_OUT } else { &[] };
    copy_tree(&public, out, left_out)?;
    drop_pack_inputs(out)?;
    let site_assets = out.join("assets");
    if !source {
        copy_tree(&assets_out, &site_assets, &[])?;
        // Every file the build encoded is fetched as its compressed copy: ship that, not both.
        let index: serde_json::Value =
            serde_json::from_str(&text(&assets_out.join("optimized.json"))?)
                .map_err(|e| format!("optimized.json: {e}"))?;
        let (mut dropped, mut bytes) = (0, 0);
        for (source, copy) in index["files"].as_object().into_iter().flatten() {
            let (Some(copy), original) = (copy.as_str(), site_assets.join(source)) else {
                continue;
            };
            if site_assets.join(copy).is_file()
                && let Ok(meta) = std::fs::metadata(&original)
                && std::fs::remove_file(&original).is_ok()
            {
                dropped += 1;
                bytes += meta.len();
            }
        }
        println!(
            "site: {dropped} sources dropped ({:.1} MB); their compressed copies ship instead",
            bytes as f64 / 1e6
        );
    }
    for path in files_below(&site_assets)? {
        if path.file_name().is_some_and(|n| n == "manifest.json") {
            std::fs::write(&path, minify(&text(&path)?)?)
                .map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    copy_tree(&root.join("web/.rs"), out, &["pkg"])?;
    // (A page at `/rs/` sends an old link on.)
    std::fs::create_dir_all(out.join("rs")).map_err(|e| format!("rs/: {e}"))?;
    std::fs::write(
        out.join("rs/index.html"),
        "<!doctype html>\n<meta charset=\"utf-8\" />\n<meta http-equiv=\"refresh\" content=\"0; url=../\" />\n<title>Idyll Lives</title>\n<a href=\"../\">Idyll Lives</a>\n",
    )
    .map_err(|e| format!("rs/index.html: {e}"))?;

    let bundle = bundle(out, &hashed, source)?;
    std::fs::write(out.join("bundle.json"), bundle).map_err(|e| format!("bundle.json: {e}"))?;
    let sw = out.join("isolation-sw.js");
    std::fs::write(&sw, stamp(&text(&sw)?, &id)?).map_err(|e| format!("isolation-sw.js: {e}"))?;
    let page = out.join("index.html");
    std::fs::write(&page, stamp_page(&text(&page)?, &id)?)
        .map_err(|e| format!("index.html: {e}"))?;

    if !opts.bench {
        let header = format!(
            "Idyll Lives {} (build {}): software and models by others that the game includes, and their licences.\nThe game itself is free software under the GNU General Public License v3.0 or later. The art is listed in assets/CREDITS.md.",
            env!("CARGO_PKG_VERSION"),
            commit(root)
        );
        let target = out.join("THIRD-PARTY-LICENSES.txt");
        let args = [
            "--header".to_string(),
            header,
            "--out".into(),
            target.display().to_string(),
        ];
        if crate::licenses::main_with(&args) != 0 {
            return Err("cargo licenses failed".into());
        }
    }
    Ok(id)
}

/// `bundle.json` of the site in `out`: `files`, the texts every start reads (`content/base.json` and what it
/// includes, the house templates, the asset manifests and their packs, the copies' index) by their path below the site; `hashes`, the first 12 hex of the SHA-256 of every data file
/// (`DATA_DIRS`) by its path as a URL spells it; `built`, the build's hashed files (`hashed_rule`).
fn bundle(out: &Path, hashed: &Regex, source: bool) -> Result<String, String> {
    let mut files: Vec<(String, String)> = Vec::new();
    let mut add = |path: &str| -> Result<serde_json::Value, String> {
        let raw = text(&out.join(path))?;
        let json = serde_json::from_str(&raw).map_err(|e| format!("{path}: {e}"))?;
        files.push((path.to_string(), minify(&raw)?));
        Ok(json)
    };
    let base = add("content/base.json")?;
    for name in base["include"].as_array().into_iter().flatten() {
        add(&relative(
            "content/base.json",
            name.as_str().unwrap_or_default(),
        ))?;
    }
    add("content/houses.json")?;
    add("content/housegen.json")?;
    let mut manifests = vec!["assets/manifest.json".to_string()];
    while let Some(path) = manifests.pop() {
        let manifest = add(&path)?;
        // (Depth first, in the listed order.)
        let packs: Vec<String> = manifest["packs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| Some(relative(&path, p.as_str()?)))
            .collect();
        manifests.extend(packs.into_iter().rev());
    }
    if !source {
        add("assets/optimized.json")?;
    }

    let names: Vec<String> = std::fs::read_dir(out.join("assets"))
        .map_err(|e| format!("assets: {e}"))?
        .filter_map(|e| e.ok()?.file_name().into_string().ok())
        .collect();
    let mut built: Vec<String> = names
        .into_iter()
        .filter(|n| hashed.is_match(n))
        .map(|n| format!("assets/{n}"))
        .collect();
    built.sort();

    let mut data: Vec<(String, PathBuf)> = Vec::new();
    for dir in DATA_DIRS {
        for path in files_below(&out.join(dir))? {
            let rel = path
                .strip_prefix(out)
                .expect("below the site")
                .components()
                .map(|c| c.as_os_str().to_string_lossy())
                .collect::<Vec<_>>()
                .join("/");
            if !built.contains(&rel) {
                data.push((url_path(&rel), path));
            }
        }
    }
    let hashes = hash_all(&data)?;

    let object = |pairs: &mut dyn Iterator<Item = (&str, &str)>| {
        let body: Vec<String> = pairs
            .map(|(k, v)| format!("{}:{}", json_str(k), json_str(v)))
            .collect();
        format!("{{{}}}", body.join(","))
    };
    Ok(format!(
        "{{\"files\":{},\"hashes\":{},\"built\":[{}]}}",
        object(&mut files.iter().map(|(k, v)| (k.as_str(), v.as_str()))),
        object(
            &mut data
                .iter()
                .zip(&hashes)
                .map(|((k, _), h)| (k.as_str(), h.as_str()))
        ),
        built
            .iter()
            .map(|b| json_str(b))
            .collect::<Vec<_>>()
            .join(",")
    ))
}

/// The first 12 hex of each file's SHA-256, on every core (a few hundred MB of data).
fn hash_all(files: &[(String, PathBuf)]) -> Result<Vec<String>, String> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = files.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let parts: Vec<_> = files
            .chunks(chunk)
            .map(|part| {
                s.spawn(move || {
                    part.iter()
                        .map(|(_, path)| {
                            let bytes = std::fs::read(path)
                                .map_err(|e| format!("{}: {e}", path.display()))?;
                            Ok(hex(&Sha256::digest(&bytes)[..6]))
                        })
                        .collect::<Result<Vec<String>, String>>()
                })
            })
            .collect();
        let mut out = Vec::with_capacity(files.len());
        for part in parts {
            out.extend(part.join().map_err(|_| "hashing panicked".to_string())??);
        }
        Ok(out)
    })
}

/// The service worker's rule for a build's file (`client-sw`'s `is_built_name`): a name directly under `assets/` with
/// an 8-character hash.
fn hashed_rule() -> Regex {
    Regex::new(r"^[^/]+-[\w-]{8}\.(?:js|css|wasm|woff2)$").expect("HASHED")
}

/// The service worker with this build's id in place of `'dev'`.
fn stamp(code: &str, id: &str) -> Result<String, String> {
    const DEV: &str = "const BUILD = 'dev';";
    if !code.contains(DEV) {
        return Err("isolation-sw.js has no `const BUILD = 'dev';`".into());
    }
    Ok(code.replacen(DEV, &format!("const BUILD = '{id}';"), 1))
}

/// The page's `bundle.json` entry with the build's id (the client fetches it as `bundle.json?v=<id>`, which the service
/// worker sweeps its cache by).
fn stamp_page(page: &str, id: &str) -> Result<String, String> {
    if page.matches(BUNDLE_DEV).count() != 1 {
        return Err(format!("index.html has no single `{BUNDLE_DEV}`"));
    }
    Ok(page.replacen(BUNDLE_DEV, &format!("bundle.json?v={id}"), 1))
}

/// The commit the site is built from: CI's, else git's HEAD.
fn commit(root: &Path) -> String {
    if let Ok(sha) = std::env::var("GITHUB_SHA") {
        return sha.chars().take(7).collect();
    }
    Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| "unknown".into())
}

/// This build's id: the commit in CI; locally the commit and the time in base 36, as the tree may hold changes.
/// (No dots: a URL's last dot is still its file's extension.)
fn build_id(root: &Path) -> String {
    let commit = commit(root);
    if std::env::var("GITHUB_SHA").is_ok() {
        return commit;
    }
    let mut ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis());
    let mut digits = Vec::new();
    while ms > 0 || digits.is_empty() {
        digits.push(char::from_digit((ms % 36) as u32, 36).expect("a digit"));
        ms /= 36;
    }
    format!("{commit}-{}", digits.into_iter().rev().collect::<String>())
}

/// `from` copied into `to` (made), files by `std::fs::copy` (a clone on APFS and reflink file systems), without
/// dot files and without the top-level entries named in `skip`.
fn copy_tree(from: &Path, to: &Path, skip: &[&str]) -> Result<(), String> {
    std::fs::create_dir_all(to).map_err(|e| format!("{}: {e}", to.display()))?;
    for entry in std::fs::read_dir(from).map_err(|e| format!("{}: {e}", from.display()))? {
        let entry = entry.map_err(|e| e.to_string())?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if name_str.starts_with('.') || skip.contains(&name_str.as_ref()) {
            continue;
        }
        let path = entry.path();
        if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
            copy_tree(&path, &to.join(&name), &[])?;
        } else {
            std::fs::copy(&path, to.join(&name)).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    Ok(())
}

/// The site without the packs' inputs (`PACK_INPUTS`; a file that is not there, as in a bench site, is fine).
fn drop_pack_inputs(site: &Path) -> Result<(), String> {
    for file in PACK_INPUTS {
        let path = site.join(file);
        match std::fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{}: {e}", path.display())),
        }
    }
    Ok(())
}

/// Every file below `dir` (none when it is not there), dot files left out, in name order.
fn files_below(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let Ok(read) = std::fs::read_dir(dir) else {
        return Ok(out);
    };
    let mut entries: Vec<_> = read.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
            out.extend(files_below(&path)?);
        } else {
            out.push(path);
        }
    }
    Ok(out)
}

/// `name` relative to the file `path` (both below the site), as `new URL(name, 'http://x/' + path)` resolves it.
fn relative(path: &str, name: &str) -> String {
    let mut parts: Vec<&str> = path.split('/').collect();
    parts.pop();
    for seg in name.split('/') {
        match seg {
            "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

/// A path as a URL's pathname spells it (`new URL(rel, 'http://x/').pathname.slice(1)`): the path set percent-encoded.
/// (A name with `#` or `?` would end the path there; the site has none.)
fn url_path(rel: &str) -> String {
    let mut out = String::with_capacity(rel.len());
    for b in rel.bytes() {
        if b <= b' ' || b >= 0x7f || b"\"<>`{}".contains(&b) {
            out.push_str(&format!("%{b:02X}"));
        } else {
            out.push(b as char);
        }
    }
    out
}

/// JSON text without its insignificant spaces, everything else (key order, numbers, escapes) as it was; an error
/// when it is not JSON.
pub fn minify(json: &str) -> Result<String, String> {
    serde_json::from_str::<serde::de::IgnoredAny>(json).map_err(|e| format!("not JSON: {e}"))?;
    let mut out = String::with_capacity(json.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in json.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if !c.is_ascii_whitespace() {
            out.push(c);
        }
    }
    Ok(out)
}

fn json_str(s: &str) -> String {
    serde_json::to_string(s).expect("a string")
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn text(path: &Path) -> Result<String, String> {
    String::from_utf8(read(path)?).map_err(|e| format!("{}: {e}", path.display()))
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    std::fs::read(path).map_err(|e| {
        format!(
            "{}: {e} (built? cargo client-loader without --no-build)",
            path.display()
        )
    })
}

/// `bytes` written as `assets/<name>-<8 hex of its SHA-256>.<ext>`; the file's name.
fn put(assets: &Path, name: &str, ext: &str, bytes: &[u8]) -> Result<String, String> {
    let file = hashed(name, ext, bytes);
    std::fs::write(assets.join(&file), bytes).map_err(|e| format!("{file}: {e}"))?;
    Ok(file)
}

fn hashed(name: &str, ext: &str, bytes: &[u8]) -> String {
    format!("{name}-{}.{ext}", hex(&Sha256::digest(bytes)[..4]))
}

/// A worker's script: its first message carries the shell's compiled module (one download, one compile) and what
/// the entry starts with. (The client's also runs as a script of the page, with `?thread=main`: there other
/// messages reach the window, and only the one with a module is the start.)
fn worker_entry(glue: &str, entry: &str) -> String {
    format!(
        "import init, {{ {entry} }} from './{glue}';\n\
         self.onmessage = async (event) => {{\n  if (!event.data?.module) return;\n  self.onmessage = null;\n  await init({{ module_or_path: event.data.module }});\n  {entry}(event.data);\n}};\n"
    )
}

/// The service worker's script: `client-sw`'s classic glue (wasm-bindgen's no-modules target;
/// `tools/wasm-cache.sh` makes it), the build's id as `isolation-sw.js` spells it (so `stamp` writes it), and its
/// module compiled at once from its inlined bytes, then `sw_main`. A service
/// worker counts only the handlers added in its first evaluation, so nothing may be fetched or awaited first.
/// (`Uint8Array.fromBase64`: the script starts in 1.1 ms, against 8.9 with `atob` and a per-byte copy, its fallback.)
fn service_worker(glue: &str, wasm: &[u8]) -> String {
    format!(
        "{glue}\nconst BUILD = 'dev';\nconst MODULE = '{}';\nwasm_bindgen.initSync({{ module: new WebAssembly.Module(Uint8Array.fromBase64 ? Uint8Array.fromBase64(MODULE) : Uint8Array.from(atob(MODULE), (c) => c.charCodeAt(0))) }});\nwasm_bindgen.sw_main(BUILD);\n",
        base64(wasm)
    )
}

/// Standard base64 with padding (what `atob` reads).
fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                ABC[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    out
}

/// A hashed file's plain name: `client-worker-0a1b2c3d.js` is `client-worker.js`.
fn plain(file: &str) -> String {
    let (stem, ext) = file.rsplit_once('.').unwrap_or((file, ""));
    format!("{}.{ext}", &stem[..stem.len().saturating_sub(9)])
}

/// The static page with its one generated line (paths relative to the site's root, so the site works under any base):
/// the shell's glue imported and started, `shell_main` called with the site's other `files` by plain name.
fn page(
    template: &str,
    shell_glue: &str,
    shell_wasm: &str,
    files: &[&str],
) -> Result<String, String> {
    if template.matches(MARKER).count() != 1 {
        return Err(format!("web/pages/index.html: needs exactly one {MARKER}"));
    }
    // (`bundle.json` with the build's id, which the client reads its `bundle.json` by: `build` stamps it; 'dev', the
    // dev server's and a loader-only build's, means no bundle.)
    let files: Vec<String> = files
        .iter()
        .map(|f| format!("'{}': 'assets/{f}'", plain(f)))
        .chain([format!("'bundle.json': '{BUNDLE_DEV}'")])
        .collect();
    let line = format!(
        "<script type=\"module\">import init, {{ shell_main }} from './assets/{shell_glue}'; await init({{ module_or_path: './assets/{shell_wasm}' }}); await shell_main({{ {} }});</script>",
        files.join(", ")
    );
    Ok(template.replace(MARKER, &line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_service_worker_is_stamped_and_starts_at_once() {
        // Golden: btoa of the bytes.
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(&[0xff, 0xfe, 0x00, 0x3e]), "//4APg==");
        let sw = stamp(&service_worker("let wasm_bindgen;", b"\0asm"), "abc1234").unwrap();
        assert!(sw.starts_with("let wasm_bindgen;\nconst BUILD = 'abc1234';\n"));
        assert!(
            sw.contains("const MODULE = 'AGFzbQ==';")
                && sw.ends_with("wasm_bindgen.sw_main(BUILD);\n")
        );
    }

    #[test]
    fn the_packs_inputs_are_dropped_and_the_packs_kept() {
        let dir = std::env::temp_dir().join(format!("site-inputs-{}", std::process::id()));
        let keep = [
            "llm/lfm2.5-350m/model.llpkz",
            "voice/supertonic-3/tts.llpkz",
            "voice/en-us.lexz",
        ];
        for f in PACK_INPUTS.iter().chain(&keep) {
            std::fs::create_dir_all(dir.join(f).parent().unwrap()).unwrap();
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        drop_pack_inputs(&dir).unwrap();
        drop_pack_inputs(&dir).unwrap(); // (again: nothing left is no error)
        assert!(PACK_INPUTS.iter().all(|f| !dir.join(f).exists()));
        assert!(keep.iter().all(|f| dir.join(f).exists()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn names_are_what_the_service_worker_keeps() {
        let hashed_rule = hashed_rule();
        for name in [
            hashed("client-worker", "js", b"x"),
            hashed("client", "wasm", b"x"),
        ] {
            assert!(hashed_rule.is_match(&name), "{name}");
        }
        let name = hashed("client-worker", "js", b"x");
        assert_eq!(plain(&name), "client-worker.js");
        assert_ne!(
            hashed("client", "wasm", b"a"),
            hashed("client", "wasm", b"b")
        );
        assert!(!hashed_rule.is_match("manifest.json"));
        assert!(
            stamp("const BUILD = 'dev';", "abc1234-x")
                .unwrap()
                .contains("const BUILD = 'abc1234-x';")
        );
        assert!(stamp("const BUILD = 'v1';", "x").is_err());
    }

    #[test]
    fn the_page_gets_one_line_in_place_of_the_marker() {
        let files = ["client-0a1b2c3d.wasm", "client-worker-00ff00ff.js"];
        let out = page(&format!("<body>{MARKER}</body>"), "s.js", "s.wasm", &files).unwrap();
        assert!(out.starts_with(
            "<body><script type=\"module\">import init, { shell_main } from './assets/s.js';"
        ));
        assert!(out.contains(
            "shell_main({ 'client.wasm': 'assets/client-0a1b2c3d.wasm', 'client-worker.js': 'assets/client-worker-00ff00ff.js', 'bundle.json': 'bundle.json?v=dev' })"
        ));
        assert!(
            stamp_page(&out, "abc1234")
                .unwrap()
                .contains("'bundle.json': 'bundle.json?v=abc1234' })")
        );
        assert!(stamp_page("<body></body>", "abc1234").is_err());
        assert!(page("<body></body>", "s.js", "s.wasm", &files).is_err());
    }

    #[test]
    fn the_worklet_processor_needs_no_glue_and_matches_the_layout() {
        // The worklet scope cannot import wasm-bindgen's glue or fetch: the processor imports nothing.
        assert!(!WORKLET.contains("import"));
        assert!(!WORKLET.contains("fetch"));
        assert!(WORKLET.contains("registerProcessor('mixer', Mixer)"));
        // client-web's audio layout: header words 0 (written) and 1 (read), stats at word 64, records from byte 512.
        assert!(WORKLET.contains("new Uint8Array(o.ring, 512)"));
        assert!(WORKLET.contains("h.set(this.st, 64)"));
        assert!(WORKLET.contains("Atomics.load(h, 0)"));
        assert!(WORKLET.contains("Atomics.store(h, 1, at + n)"));
    }

    #[test]
    fn a_worker_entry_imports_its_glue_and_calls_its_entry() {
        let entry = worker_entry("client-0a1b2c3d.js", "job_main");
        assert!(entry.starts_with("import init, { job_main } from './client-0a1b2c3d.js';"));
        assert!(entry.contains("module_or_path: event.data.module"));
        assert!(entry.contains("job_main(event.data);"));
    }

    #[test]
    fn minify_keeps_order_numbers_and_strings() {
        // Golden: JSON.stringify(JSON.parse(x)) of the same text (cd web && bun -e).
        let x = "{\n  \"b\": [1, 2.5, -3e-7],\n  \"a\": \"x y\\\" \\\\ z\",\n  \"c\": {}\n}";
        assert_eq!(
            minify(x).unwrap(),
            r#"{"b":[1,2.5,-3e-7],"a":"x y\" \\ z","c":{}}"#
        );
        assert!(minify("{\"a\": }").is_err());
    }

    #[test]
    fn paths_resolve_and_spell_as_urls() {
        // Goldens: new URL(name, 'http://x/' + path).pathname.slice(1), and new URL(rel, 'http://x/').pathname.slice(1).
        assert_eq!(
            relative("content/base.json", "items.json"),
            "content/items.json"
        );
        assert_eq!(
            relative("assets/manifest.json", "packs/a/manifest.json"),
            "assets/packs/a/manifest.json"
        );
        assert_eq!(
            relative("assets/packs/a/manifest.json", "../b/m.json"),
            "assets/packs/b/m.json"
        );
        assert_eq!(
            url_path("assets/a b\"<>`{}é%.png"),
            "assets/a%20b%22%3C%3E%60%7B%7D%C3%A9%.png"
        );
        assert_eq!(url_path("assets/x-1_2.(3)~!.glb"), "assets/x-1_2.(3)~!.glb");
    }
}
