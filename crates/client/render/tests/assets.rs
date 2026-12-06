//! The loaders on the shipped files (R-04): the M0 lot's models (`m0-lot.json`) read from their compressed copies
//! agree with their sources, and every texture's GPU-ready copy is uploaded into the arrays, its blocks where
//! they belong. Needs the copies: `cargo assets` writes them into web/.assets/out (`#[ignore]`d for that:
//! `cargo test -p client-render --test assets -- --ignored`).

use client_render::assets::{ktx2, model, textures};
use client_render::device::{Gpu, Hooks};
use client_scene::model_parts_a::VData;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

fn web() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web")
}

fn index() -> serde_json::Value {
    let path = web().join(".assets/out/optimized.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e} (run `cargo assets` first)", path.display()));
    serde_json::from_str(&text).unwrap()
}

fn read(rel: &str) -> Vec<u8> {
    std::fs::read(web().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
}

/// Every triangle of `source` has one in `copy` whose middle is within `reach` (any order): the copies reorder
/// their vertices. Returns the triangles compared.
fn same_triangles(source: &VData, copy: &VData, reach: f64) -> Result<usize, String> {
    if source.indices.len() != copy.indices.len() {
        return Err(format!(
            "{} triangles, the source has {}",
            copy.indices.len() / 3,
            source.indices.len() / 3
        ));
    }
    let middle = |d: &VData, t: &[u32]| -> [f64; 3] {
        [0, 1, 2].map(|k| {
            t.iter()
                .map(|&i| d.positions.get(i as usize * 3 + k))
                .sum::<f64>()
                / 3.0
        })
    };
    let cell = (reach * 4.0).max(1e-5);
    let key = |m: [f64; 3]| m.map(|x| (x / cell).floor() as i64);
    let mut cells: HashMap<[i64; 3], Vec<[f64; 3]>> = HashMap::new();
    for t in source.indices.chunks(3) {
        let m = middle(source, t);
        cells.entry(key(m)).or_default().push(m);
    }
    for t in copy.indices.chunks(3) {
        let m = middle(copy, t);
        let k = key(m);
        let near = (-1..=1).flat_map(|x| {
            (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [k[0] + x, k[1] + y, k[2] + z]))
        });
        let found = near
            .filter_map(|c| cells.get(&c))
            .flatten()
            .any(|s| (0..3).all(|i| (s[i] - m[i]).abs() <= reach));
        if !found {
            return Err(format!("a triangle at {m:?} is not in the source"));
        }
    }
    Ok(copy.indices.len() / 3)
}

fn span(d: &VData) -> f64 {
    let p = d.positions.to_vec();
    (0..3)
        .map(|k| {
            let axis = p.iter().skip(k).step_by(3);
            axis.clone().fold(f64::MIN, |a, &b| a.max(b)) - axis.fold(f64::MAX, |a, &b| a.min(b))
        })
        .fold(0.0, f64::max)
}

fn check_models(sources: &[String]) -> (usize, usize, f64) {
    let index = index();
    let files = index["files"].as_object().unwrap();
    let (mut triangles, mut bytes, mut ms) = (0, 0, 0.0);
    let mut faults = Vec::new();
    for source in sources {
        let copy = files
            .get(source)
            .and_then(|c| c.as_str())
            .unwrap_or_else(|| panic!("{source}: no copy"));
        let bytes_in = read(&format!(".assets/out/{copy}"));
        let started = Instant::now();
        let made = model::read(&bytes_in);
        ms += started.elapsed().as_secs_f64() * 1e3;
        let made = match made {
            Ok(m) => m,
            Err(e) => {
                faults.push(format!("{source}: {e}"));
                continue;
            }
        };
        bytes += bytes_in.len();
        let original = model::read(&read(&format!("public/assets/{source}"))).unwrap();
        if made.pieces.len() != original.pieces.len() || made.parts.len() != original.parts.len() {
            faults.push(format!(
                "{source}: {} pieces / {} parts, the source {} / {}",
                made.pieces.len(),
                made.parts.len(),
                original.pieces.len(),
                original.parts.len()
            ));
            continue;
        }
        // 14 bits of the box of the mesh a piece is in (`cargo assets`: a mesh's primitives share one), and the
        // floats' rounding through the nodes: within the file's largest piece's step.
        let reach = original
            .pieces
            .iter()
            .map(|p| span(&p.data))
            .fold(0.0, f64::max)
            / 4096.0
            + 1e-5;
        for (a, b) in original.pieces.iter().zip(&made.pieces) {
            // (The copy holds each mesh in a node of its own under its node, of the same name: `cargo assets`.)
            let mut nodes = b.nodes.clone();
            nodes.dedup();
            assert_eq!(
                (&a.material_name, &a.nodes, a.part),
                (&b.material_name, &nodes, b.part),
                "{source}"
            );
            match same_triangles(&a.data, &b.data, reach) {
                Ok(n) => triangles += n,
                Err(e) => faults.push(format!("{source}, {}: {e}", a.material_name)),
            }
            assert_eq!(
                model::vertices(&b.data, 0).len(),
                b.data.positions.len() / 3
            );
        }
        for ((name, a), (_, b)) in original.clips.iter().zip(&made.clips) {
            assert_eq!(a, b, "{source}: clip {name} (animations keep their floats)");
        }
    }
    assert!(
        faults.is_empty(),
        "{} of {} models:\n{}",
        faults.len(),
        sources.len(),
        faults.join("\n")
    );
    (triangles, bytes, ms)
}

#[test]
#[ignore = "needs `cargo assets`' copies in web/.assets/out"]
fn the_m0_lots_models_read_from_their_copies_as_from_their_sources() {
    let lot: serde_json::Value = serde_json::from_str(include_str!("m0-lot.json")).unwrap();
    let models: Vec<String> = lot["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m.as_str().unwrap().to_string())
        .collect();
    let (triangles, bytes, ms) = check_models(&models);
    println!(
        "[assets] the M0 lot: {} model files, {triangles} triangles, {} KB, read in {ms:.1} ms",
        models.len(),
        bytes / 1024
    );
}

#[test]
#[ignore = "needs `cargo assets`' copies in web/.assets/out"]
fn every_shipped_model_reads_from_its_copy_as_from_its_source() {
    let index = index();
    let models: Vec<String> = index["files"]
        .as_object()
        .unwrap()
        .keys()
        .filter(|k| k.ends_with(".glb"))
        .cloned()
        .collect();
    let (triangles, bytes, ms) = check_models(&models);
    println!(
        "[assets] every model: {} files, {triangles} triangles, {} KB, read in {ms:.1} ms",
        models.len(),
        bytes / 1024
    );
}

fn gpu() -> Option<Gpu> {
    let hooks = Hooks {
        lost: |m| panic!("{m}"),
        error: |m| panic!("{m}"),
        now: || 0.0,
    };
    match pollster::block_on(Gpu::new(None, 64, 64, hooks)) {
        Ok(gpu) => Some(gpu),
        Err(why) => {
            eprintln!("[assets] no GPU here ({why}): the textures are not uploaded");
            None
        }
    }
}

#[test]
#[ignore = "needs `cargo assets`' copies in web/.assets/out"]
fn every_texture_is_uploaded_into_its_arrays_layer() {
    let index = index();
    let entries = textures::entries(&index.to_string()).unwrap();
    assert!(entries.len() >= 100, "{} GPU-ready textures", entries.len());
    let Some(gpu) = gpu() else { return };
    let mut arrays = textures::TextureArrays::new(&gpu, &entries).unwrap();
    let (mut bytes, mut ms) = (0, 0.0);
    let mut files = HashMap::new();
    for e in &entries {
        let file = read(&format!(".assets/out/{}", e.copy));
        let started = Instant::now();
        let k = ktx2::read(&file).unwrap_or_else(|why| panic!("{}: {why}", e.source));
        ms += started.elapsed().as_secs_f64() * 1e3;
        bytes += file.len();
        arrays.upload(&gpu, &e.source, &k).unwrap();
        files.insert(e.source.clone(), k);
    }
    assert!(arrays.arrays.iter().all(|a| a.filled.iter().all(|&f| f)));
    // The last layer of each array, its largest level read back: the file's blocks, where they belong.
    for array in &arrays.arrays {
        let layer = array.layers.len() - 1;
        let want = &files[&array.layers[layer]].levels[0];
        let row = array.width / 4 * 16;
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: want.len() as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &array.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: layer as u32,
                },
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buffer,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: Some(array.height / 4),
                },
            },
            wgpu::Extent3d {
                width: array.width,
                height: array.height,
                depth_or_array_layers: 1,
            },
        );
        gpu.queue.submit([encoder.finish()]);
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.unwrap());
        gpu.device
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        assert!(
            buffer.slice(..).get_mapped_range().unwrap()[..] == want[..],
            "{}",
            array.layers[layer]
        );
    }
    let classes: Vec<String> = arrays
        .arrays
        .iter()
        .map(|a| format!("{}x{}: {}", a.width, a.height, a.layers.len()))
        .collect();
    println!(
        "[assets] {} textures, {} KB of files, read in {ms:.1} ms; arrays {classes:?}, {} MB on the GPU",
        entries.len(),
        bytes / 1024,
        arrays.bytes() / (1 << 20)
    );
}

/// FNV-1a of an array's bytes, as `tools/bench/ts-loader-dump.ts` writes it: `<type>:<bytes>:<hash>`.
fn fnv(kind: &str, bytes: &[u8]) -> String {
    let mut h: u32 = 0x811c9dc5;
    for b in bytes {
        h = (h ^ *b as u32).wrapping_mul(0x01000193);
    }
    format!("{kind}:{}:{h:x}", bytes.len())
}

fn floats(f: &client_scene::model_parts_a::Floats) -> String {
    use client_scene::model_parts_a::Floats;
    match f {
        Floats::F32(v) => fnv("Float32Array", bytemuck::cast_slice(v)),
        Floats::F64(v) => fnv("Float64Array", bytemuck::cast_slice(v)),
    }
}

fn mat(m: &[f64; 16]) -> String {
    let f: Vec<f32> = m.iter().map(|&x| x as f32).collect();
    fnv("Float32Array", bytemuck::cast_slice(&f))
}

fn digest(d: &VData) -> serde_json::Value {
    let o = |x: &Option<client_scene::model_parts_a::Floats>| x.as_ref().map(floats);
    serde_json::json!({
        "positions": floats(&d.positions),
        "normals": o(&d.normals),
        "uvs": o(&d.uvs),
        "colors": o(&d.colors),
        "tangents": o(&d.tangents),
        "indices": fnv("Uint32Array", bytemuck::cast_slice(&d.indices)),
    })
}

/// A file as the TS dump has it: its pieces' arrays by hash, its parts, named nodes and clips.
fn digest_file(f: &model::LoadedFile) -> serde_json::Value {
    serde_json::json!({
        "pieces": f.pieces.iter().map(|p| serde_json::json!({
            "material": p.material_name,
            "part": p.part,
            "nodes": p.nodes,
            "data": digest(&p.data),
            "full": p.full.as_ref().map(digest),
        })).collect::<Vec<_>>(),
        "parts": f.parts.iter().map(|p| serde_json::json!({
            "name": p.name, "pivot": p.pivot, "rest": mat(&p.rest),
        })).collect::<Vec<_>>(),
        "named": f.named.iter().map(|(n, m)| serde_json::json!([n, mat(m)])).collect::<Vec<_>>(),
        "clips": f.clips.iter().map(|(n, c)| serde_json::json!({
            "name": n,
            "duration": c.duration,
            "tracks": c.tracks.iter().map(|t| serde_json::json!({
                "part": t.part, "depth": t.depth, "poses": fnv("Float32Array", bytemuck::cast_slice(&t.poses)),
            })).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// Equal JSON, numbers by value (an integer and its float are one; serde_json's float parsing may miss the last bit).
fn same(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value as V;
    match (a, b) {
        (V::Number(x), V::Number(y)) => {
            let (x, y) = (x.as_f64().unwrap(), y.as_f64().unwrap());
            (x - y).abs() <= 4.0 * f64::EPSILON * x.abs().max(y.abs())
        }
        (V::Array(x), V::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(x, y)| same(x, y))
        }
        (V::Object(x), V::Object(y)) => {
            x.len() == y.len() && x.iter().all(|(k, v)| y.get(k).is_some_and(|w| same(v, w)))
        }
        _ => a == b,
    }
}

/// The files of `golden` (source → the TS loader's digest) read here from their copies: equal, bit for bit.
fn check_against_ts(golden: &serde_json::Value) -> usize {
    let index = index();
    let files = index["files"].as_object().unwrap();
    let mut faults = Vec::new();
    for (source, want) in golden.as_object().unwrap() {
        let copy = files[source].as_str().unwrap();
        let got = digest_file(&model::read(&read(&format!(".assets/out/{copy}"))).unwrap());
        if !same(&got, want) {
            faults.push(format!("{source}:\n  rs {got}\n  ts {want}"));
        }
    }
    assert!(
        faults.is_empty(),
        "{} files differ:\n{}",
        faults.len(),
        faults.join("\n")
    );
    golden.as_object().unwrap().len()
}

/// "Vertices equal the TS loader's on 20 sampled models" (R-04, P1): `ts-loader.json` is what `importFile`
/// (`web/src/render/pc/models.ts`, run in bun by `tools/bench/ts-loader-dump.ts`) reads from the same copies.
/// `R04_TS_DUMP=<file>` checks a whole dump (all 843 models) instead.
#[test]
#[ignore = "needs `cargo assets`' copies in web/.assets/out"]
fn sampled_models_read_as_the_ts_loader_reads_them() {
    let golden: serde_json::Value = match std::env::var("R04_TS_DUMP") {
        Ok(path) => serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap(),
        Err(_) => serde_json::from_str(include_str!("ts-loader.json")).unwrap(),
    };
    let n = check_against_ts(&golden);
    println!("[assets] {n} model files read as the TS loader reads them, bit for bit");
}

/// "Model copies held ≤ 43 MB" (R-04, P1; RUST-PLAN.md 7: the TS village's CPU copies). The mesh buffers keep no
/// model's vertices (`cpu_copy`): the copies are the held files (`model::HeldFile`, as fetched). The TS village held
/// 392 files at its steady end (`three-before/gameplay`, `modelFiles.files`): any 392 of the shipped files, the
/// largest, held here, against 43 MB; and what the same files read to (the TS's `pieceBytes` + `clipBytes`: the
/// arrays are the TS's, bit for bit) and the cost of reading one again (each build or reader).
#[test]
#[ignore = "needs `cargo assets`' copies in web/.assets/out"]
fn model_copies_held_for_the_villages_file_count_stay_under_43_mb() {
    const VILLAGE_FILES: usize = 392;
    const HELD_MAX: usize = 43 << 20;
    let index = index();
    let mut files: Vec<(model::HeldFile, usize, f64)> = index["files"]
        .as_object()
        .unwrap()
        .iter()
        .filter(|(k, _)| k.ends_with(".glb"))
        .map(|(_, copy)| {
            let (held, file) =
                model::HeldFile::new(read(&format!(".assets/out/{}", copy.as_str().unwrap())))
                    .unwrap();
            let started = Instant::now();
            let again = held.read();
            let ms = started.elapsed().as_secs_f64() * 1e3;
            assert_eq!(again.bytes(), file.bytes());
            (held, file.bytes(), ms)
        })
        .collect();
    files.sort_by_key(|f| std::cmp::Reverse(f.0.bytes()));
    let mb = |b: usize| b as f64 / (1 << 20) as f64;
    let sum = |f: &[(model::HeldFile, usize, f64)]| {
        (
            f.iter().map(|f| f.0.bytes()).sum::<usize>(),
            f.iter().map(|f| f.1).sum::<usize>(),
        )
    };
    let (held, read_to) = sum(&files[..VILLAGE_FILES]);
    let (all_held, all_read_to) = sum(&files);
    let mut ms: Vec<f64> = files.iter().map(|f| f.2).collect();
    ms.sort_by(f64::total_cmp);
    println!(
        "[assets] the {VILLAGE_FILES} largest files: held {:.1} MB (read: {:.1} MB); all {}: held {:.1} MB (read: {:.1} MB); \
         reading one again: median {:.2} ms, p95 {:.2}, most {:.2}",
        mb(held),
        mb(read_to),
        files.len(),
        mb(all_held),
        mb(all_read_to),
        ms[ms.len() / 2],
        ms[ms.len() * 95 / 100],
        ms[ms.len() - 1]
    );
    assert!(held <= HELD_MAX, "{:.1} MB held", mb(held));
}
