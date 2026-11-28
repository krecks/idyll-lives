//! `cargo client-loader [--dev] [--bench] [--no-build]`: the Rust client's site in `web/.rs/` (RUST-PLAN.md 1.5),
//! laid out as it is deployed: the page `rs/index.html` and the hashed files `assets/<name>-<8 hex>.{js,wasm}`.
//!
//! - Builds the shell's and the client's wasm packages through `tools/wasm-cache.sh` (release; `--dev` in the
//!   `client-dev` profile without wasm-opt; `--bench` the client with its `bench` feature). `--no-build` takes
//!   the packages as they are in `web/.rs/pkg/`.
//! - Copies each module and its wasm-bindgen glue under its content hash, so the isolation service worker keeps
//!   them across builds (its `HASHED` rule: names directly under `assets/`).
//! - Writes the generated JavaScript, the only JavaScript the client has: one entry script a worker kind (import
//!   the glue, take the shell's compiled module, call the entry) and the page's one line (import the shell's glue,
//!   start it, call `shell_main` with the client's files), put in place of `<!-- client-loader -->` in the static
//!   page `web/rs/index.html`.
//!
//! The Vite build copies `web/.rs/` into `dist/` (`rustClient` in web/vite.config.ts) and the dev server serves it.
//! Taken over by `cargo site` at T-02.

use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;

/// The modules: their package under `web/.rs/pkg/`, the library's file stem, and the name they ship under.
const MODULES: [(&str, &str, &str); 3] = [
    ("shell", "client_shell", "client-shell"),
    ("client", "client", "client"),
    ("ml", "client_ml", "client-ml"),
];
/// The worker entries: the script's name, the module it starts, and the module's entry function.
const WORKERS: [(&str, &str, &str); 3] = [
    ("client-worker", "client", "client_main"),
    ("job-worker", "client", "job_main"),
    ("ml-worker", "client-ml", "ml_main"),
];
/// The model bench pages (ML-01): `web/rs/<name>.html`, each with the ML module's line.
const BENCH_PAGES: [&str; 2] = ["llm-bench", "voice-bench"];
/// Where the page's generated line goes in `web/rs/index.html`.
const MARKER: &str = "<!-- client-loader -->";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(err) = run(&args) {
        eprintln!("client-loader: {err}");
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<(), String> {
    let (mut dev, mut bench, mut build) = (false, false, true);
    for arg in args {
        match arg.as_str() {
            "--dev" => dev = true,
            "--bench" => bench = true,
            "--no-build" => build = false,
            _ => {
                return Err(format!(
                    "unknown argument {arg} (--dev, --bench, --no-build)"
                ));
            }
        }
    }
    let root = ll_tools::repo_root();
    if build {
        for (pkg, _, _) in MODULES {
            let mut cmd = Command::new(root.join("tools/wasm-cache.sh"));
            cmd.arg(pkg).current_dir(&root);
            cmd.env("LL_RS_PROFILE", if dev { "client-dev" } else { "release" });
            cmd.env("LL_RS_FEATURES", if bench { "bench" } else { "" });
            let status = cmd
                .status()
                .map_err(|e| format!("tools/wasm-cache.sh: {e}"))?;
            if !status.success() {
                return Err(format!("tools/wasm-cache.sh {pkg} failed"));
            }
        }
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

    let template = root.join("web/rs/index.html");
    let page = page(
        &String::from_utf8(read(&template)?).map_err(|e| format!("{}: {e}", template.display()))?,
        &glue[0],
        &wasm[0],
        &wasm[1],
        &workers[0],
    )?;
    std::fs::write(site.join("rs/index.html"), page).map_err(|e| format!("rs/index.html: {e}"))?;
    for name in BENCH_PAGES {
        let template = root.join(format!("web/rs/{name}.html"));
        let html = String::from_utf8(read(&template)?)
            .map_err(|e| format!("{}: {e}", template.display()))?;
        let html = bench_page(&html, &glue[2], &wasm[2], &workers[2])?;
        std::fs::write(site.join(format!("rs/{name}.html")), html)
            .map_err(|e| format!("rs/{name}.html: {e}"))?;
    }
    for file in glue.iter().chain(&wasm).chain(&workers) {
        let size = std::fs::metadata(assets.join(file))
            .map(|m| m.len())
            .unwrap_or(0);
        println!("web/.rs/assets/{file} {:.1} KB", size as f64 / 1024.0);
    }
    Ok(())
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
    let hash = Sha256::digest(bytes);
    let hex: String = hash[..4].iter().map(|b| format!("{b:02x}")).collect();
    format!("{name}-{hex}.{ext}")
}

/// A worker's script: its first message carries the shell's compiled module (one download, one compile).
fn worker_entry(glue: &str, entry: &str) -> String {
    format!(
        "import init, {{ {entry} }} from './{glue}';\n\
         self.onmessage = async (event) => {{\n  self.onmessage = null;\n  await init({{ module_or_path: event.data.module }});\n  {entry}();\n}};\n"
    )
}

/// The static page with its one generated line (paths relative to `rs/`, so the site works under any base).
fn page(
    template: &str,
    shell_glue: &str,
    shell_wasm: &str,
    client_wasm: &str,
    client_worker: &str,
) -> Result<String, String> {
    if template.matches(MARKER).count() != 1 {
        return Err(format!("web/rs/index.html: needs exactly one {MARKER}"));
    }
    let line = format!(
        "<script type=\"module\">import init, {{ shell_main }} from '../assets/{shell_glue}'; await init({{ module_or_path: '../assets/{shell_wasm}' }}); await shell_main('../assets/{client_wasm}', '../assets/{client_worker}');</script>"
    );
    Ok(template.replace(MARKER, &line))
}

/// A model bench page: its one line starts the ML module on the page, which sets the hooks and starts ML workers.
fn bench_page(template: &str, glue: &str, wasm: &str, worker: &str) -> Result<String, String> {
    if template.matches(MARKER).count() != 1 {
        return Err(format!("a bench page needs exactly one {MARKER}"));
    }
    let line = format!(
        "<script type=\"module\">import init, {{ ml_page_main }} from '../assets/{glue}'; await init({{ module_or_path: '../assets/{wasm}' }}); ml_page_main(new URL('../assets/{worker}', location.href).href);</script>"
    );
    Ok(template.replace(MARKER, &line))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_what_the_service_worker_keeps() {
        // isolation-sw.js HASHED: /^[^/]+-[\w-]{8}\.(?:js|css|wasm|woff2)$/
        let name = hashed("client-worker", "js", b"x");
        let (stem, ext) = name.rsplit_once('.').unwrap();
        let hash = &stem[stem.len() - 8..];
        assert_eq!(ext, "js");
        assert_eq!(&stem[..stem.len() - 9], "client-worker");
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(
            hashed("client", "wasm", b"a"),
            hashed("client", "wasm", b"b")
        );
    }

    #[test]
    fn the_page_gets_one_line_in_place_of_the_marker() {
        let out = page(
            &format!("<body>{MARKER}</body>"),
            "s.js",
            "s.wasm",
            "c.wasm",
            "w.js",
        )
        .unwrap();
        assert!(out.starts_with(
            "<body><script type=\"module\">import init, { shell_main } from '../assets/s.js';"
        ));
        assert!(out.contains("shell_main('../assets/c.wasm', '../assets/w.js')"));
        assert!(page("<body></body>", "s.js", "s.wasm", "c.wasm", "w.js").is_err());
    }

    #[test]
    fn a_bench_page_starts_the_ml_module_with_its_worker() {
        let page = bench_page(
            "<body><!-- client-loader --></body>",
            "client-ml-1.js",
            "client-ml-2.wasm",
            "ml-worker-3.js",
        )
        .unwrap();
        assert!(page.contains("import init, { ml_page_main } from '../assets/client-ml-1.js'"));
        assert!(
            page.contains("ml_page_main(new URL('../assets/ml-worker-3.js', location.href).href)")
        );
        assert!(bench_page("<body></body>", "a", "b", "c").is_err());
    }

    #[test]
    fn a_worker_entry_imports_its_glue_and_calls_its_entry() {
        let entry = worker_entry("client-0a1b2c3d.js", "job_main");
        assert!(entry.starts_with("import init, { job_main } from './client-0a1b2c3d.js';"));
        assert!(entry.contains("module_or_path: event.data.module"));
    }
}
