//! `?probe=assets&base=<url>&list=<url>` in a bench build: the loaders (RUST-PLAN.md R-04) on the real files in the
//! browser. `base` serves `cargo assets`' output (`optimized.json` and `opt/`), `list` a JSON file with the model
//! files to read (`{"models": [source paths]}`, `crates/client/render/tests/m0-lot.json`; `all`: every model of the
//! index). Every model is read from its copy and its pieces put into the mesh buffers, every texture's GPU-ready copy
//! into its array; the page's title then says what loaded, how long each part took and what the GPU reported
//! (`tools/bench/rs-assets.mjs`).

use super::Loop;
use client_render::assets::{ktx2, model, textures};
use client_render::device::wgpu;
use client_render::gpu::meshes::{CLUSTER_TRIS, Meshes, PULL_FROM};
use client_web::fetch::fetch_bytes;
use client_web::worker::ToShell;
use serde_json::json;
use std::rc::Rc;

fn param<'a>(url: &'a str, key: &str) -> Option<&'a str> {
    let (_, query) = url.split_once('?')?;
    query
        .split(['&', '#'])
        .filter_map(|p| p.split_once('='))
        .find_map(|(k, v)| (k == key).then_some(v))
}

pub fn asked(url: &str) -> bool {
    param(url, "probe") == Some("assets")
}

fn decoded(url: &str, key: &str) -> Option<String> {
    js_sys::decode_uri_component(param(url, key)?)
        .ok()
        .map(String::from)
}

fn now() -> f64 {
    js_sys::Date::now()
}

/// Fetches the files, reads them and uploads them; says how it went in the page's title.
pub async fn load(looped: Rc<Loop>, url: String) {
    let report = run(&looped, &url)
        .await
        .unwrap_or_else(|why| json!({ "ready": true, "failed": why }));
    let link = looped.client.borrow().link.clone();
    link.to_shell(&ToShell::Title(report.to_string()));
}

async fn run(looped: &Rc<Loop>, url: &str) -> Result<serde_json::Value, String> {
    let base = decoded(url, "base").ok_or("no base= in the URL")?;
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).map_err(|e| e.to_string());
    let get = |path: String| async move {
        fetch_bytes(&path)
            .await
            .map_err(|e| format!("{path}: {e:?}"))
    };
    let index_text = text(get(format!("{base}optimized.json")).await?)?;
    let index: serde_json::Value = serde_json::from_str(&index_text).map_err(|e| e.to_string())?;
    let files = index["files"]
        .as_object()
        .ok_or("optimized.json has no files")?;
    let models: Vec<String> = match decoded(url, "list").as_deref() {
        None | Some("all") => files
            .keys()
            .filter(|k| k.ends_with(".glb"))
            .cloned()
            .collect(),
        Some(list) => {
            let list: serde_json::Value =
                serde_json::from_str(&text(get(list.to_string()).await?)?)
                    .map_err(|e| e.to_string())?;
            list["models"]
                .as_array()
                .ok_or("the list has no models")?
                .iter()
                .filter_map(|m| m.as_str().map(String::from))
                .collect()
        }
    };
    let entries = textures::entries(&index_text)?;

    // The downloads first (the measure is the reading and the uploads).
    let started = now();
    let mut model_files = Vec::with_capacity(models.len());
    for source in &models {
        let copy = files
            .get(source)
            .and_then(|c| c.as_str())
            .ok_or_else(|| format!("{source}: no copy in the index"))?;
        model_files.push((source, get(format!("{base}{copy}")).await?));
    }
    let mut texture_files = Vec::with_capacity(entries.len());
    for e in &entries {
        texture_files.push(get(format!("{base}{}", e.copy)).await?);
    }
    let fetch_ms = now() - started;

    // (The client is held while reading and uploading, never across an await.)
    let (mut report, scope) = {
        let mut client = looped.client.borrow_mut();
        let renderer = client.renderer.as_mut().ok_or("no renderer")?;
        let gpu = &renderer.gpu;
        let scope = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut faults = Vec::new();

        let started = now();
        let mut loaded = Vec::with_capacity(model_files.len());
        let mut model_bytes = 0;
        for (source, bytes) in &model_files {
            model_bytes += bytes.len();
            match model::read(bytes) {
                Ok(file) => loaded.push(file),
                Err(e) => faults.push(format!("{source}: {e}")),
            }
        }
        let read_ms = now() - started;
        let started = now();
        let mut meshes = Meshes::new(gpu, 1 << 20, 1 << 22, CLUSTER_TRIS);
        let (mut pieces, mut triangles, mut cpu_bytes) = (0, 0, 0);
        for file in &loaded {
            cpu_bytes += file.bytes();
            for piece in &file.pieces {
                let vertices = model::vertices(&piece.data, 0);
                let tris = piece.data.indices.len() as u32 / 3;
                meshes
                    .add(
                        gpu,
                        None,
                        &vertices,
                        &piece.data.indices,
                        tris >= PULL_FROM,
                        true,
                    )
                    .ok_or("the mesh buffers are full")?;
                pieces += 1;
                triangles += tris;
            }
        }
        let mut write = |buffer: &wgpu::Buffer, at: u64, bytes: &[u8]| {
            gpu.queue.write_buffer(buffer, at, bytes)
        };
        meshes.table.flush(&gpu.device, &mut write);
        meshes.clusters.flush(&gpu.device, &mut write);
        let meshes_ms = now() - started;

        let started = now();
        let mut arrays = textures::TextureArrays::new(gpu, &entries)?;
        let mut texture_bytes = 0;
        let mut zstd_ms = 0.0;
        for (e, bytes) in entries.iter().zip(&texture_files) {
            texture_bytes += bytes.len();
            let read_at = now();
            let read = ktx2::read(bytes);
            zstd_ms += now() - read_at;
            match read.and_then(|k| arrays.upload(gpu, &e.source, &k)) {
                Ok(()) => {}
                Err(why) => faults.push(format!("{}: {why}", e.source)),
            }
        }
        let textures_ms = now() - started;
        let geometry = meshes.bytes();
        let filled = arrays
            .arrays
            .iter()
            .flat_map(|a| &a.filled)
            .filter(|&&f| f)
            .count();
        let classes: Vec<String> = arrays
            .arrays
            .iter()
            .map(|a| format!("{}x{}: {}", a.width, a.height, a.layers.len()))
            .collect();
        let texture_gpu = arrays.bytes();
        let features = format!("{:?}", gpu.features);
        let report = json!({
            "ready": true,
            "failed": faults,
            "features": features,
            "models": { "files": models.len(), "read": loaded.len(), "pieces": pieces, "triangles": triangles,
                "bytes": model_bytes, "cpuBytes": cpu_bytes, "readMs": read_ms, "uploadMs": meshes_ms,
                "gpuBytes": geometry },
            "textures": { "files": entries.len(), "uploaded": filled, "bytes": texture_bytes, "ms": textures_ms,
                "readMs": zstd_ms, "arrays": classes, "gpuBytes": texture_gpu },
            "fetchMs": fetch_ms,
        });
        (report, scope)
    };
    report["gpuError"] = json!(scope.pop().await.map(|e| e.to_string()));
    Ok(report)
}
