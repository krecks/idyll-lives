//! Checks against today's runtime (`fixtures/`, written by `oracle.mjs` with ONNX Runtime on the CPU) and the
//! check:voice cases (`check_voice`). Without the pack (`cargo ml-pack tts`, after `bun run voice`) they say so and
//! pass. Run them in release (`cargo test -p client-ml --release tts`): the CPU path is a reference, not quick.

use super::plan::{self, Names, Op, Plan};
use super::*;
use crate::spike::pack::Pack;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/tts/fixtures/");

pub(super) fn pack() -> Option<Pack> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/voice/supertonic-3/tts.llpk"
    );
    match std::fs::read(path) {
        Ok(b) => Some(Pack::read(b).expect("the pack reads")),
        Err(_) => {
            eprintln!("tts: no {path} (cargo ml-pack tts): skipped");
            None
        }
    }
}

fn bin(name: &str) -> Vec<f32> {
    let b = std::fs::read(format!("{FIX}{name}")).unwrap();
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

/// (largest difference, rms of the difference over the reference's rms).
pub(super) fn diff(got: &[f32], want: &[f32]) -> (f32, f32) {
    assert_eq!(got.len(), want.len());
    let (mut max, mut e, mut r) = (0f32, 0f64, 0f64);
    for (a, b) in got.iter().zip(want) {
        max = max.max((a - b).abs());
        e += ((a - b) as f64).powi(2);
        r += (*b as f64).powi(2);
    }
    (max, (e / r.max(1e-30)).sqrt() as f32)
}

fn cases() -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(format!("{FIX}index.json")).unwrap();
    serde_json::from_str::<serde_json::Value>(&text)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

/// `[c][t]` (ONNX's layout) to `[t][c]`.
fn rows(x: &[f32], c: usize) -> Vec<f32> {
    let t = x.len() / c;
    let mut out = vec![0f32; x.len()];
    for ci in 0..c {
        for ti in 0..t {
            out[ti * c + ci] = x[ci * t + ti];
        }
    }
    out
}

fn weights(p: &Pack) -> &[u8] {
    &p.bytes[p.header.data_at..]
}

#[test]
fn text_ids_as_todays() {
    let Some(p) = pack() else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    for c in cases() {
        let want: Vec<i32> = c["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let prepared = text::prepare(c["text"].as_str().unwrap(), &m.nfkd);
        assert_eq!(prepared, c["prepared"].as_str().unwrap());
        assert_eq!(m.ids(c["text"].as_str().unwrap()), want);
    }
}

/// Each graph alone on the CPU against ONNX Runtime's output for the same input.
#[test]
fn cpu_graphs_match_todays_runtime() {
    let Some(p) = pack() else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let nm = Names { header: &m.header };
    for (ci, c) in cases().iter().enumerate() {
        let mut b = CpuBackend {
            weights: weights(&p),
            arena: vec![],
        };
        m.init(&mut b);
        let text = c["text"].as_str().unwrap();
        let style = c["style"].as_str().unwrap();
        let ids = m.ids(text);
        let n = ids.len() as u32;
        let mut pl = Plan {
            ops: vec![],
            size: m.load.size,
        };
        let fr = plan::front(&mut pl, &nm, &m.fixed, n);
        let (te, dp) = m.embed(&ids);
        let (_, ttl, sdp) = m.style(style).unwrap();
        b.ensure(pl.size);
        b.write(fr.dp_x + 64, &dp);
        b.write(fr.te_x, &te);
        b.write(fr.style, ttl);
        b.run(&pl.ops);
        let enc = b.arena[fr.dp_x as usize..fr.dp_x as usize + 64].to_vec();
        let conv = b.arena[fr.dp_c as usize..fr.dp_c as usize + 64].to_vec();
        let d = m.duration(&enc, &conv, sdp);
        let want_d = c["duration"].as_f64().unwrap() as f32;
        eprintln!("case {ci}: duration {d} vs {want_d}");
        assert!(
            (d - want_d).abs() < 1e-4 * want_d.max(1.0),
            "duration {d} vs {want_d}"
        );
        let emb = &b.arena[fr.text_emb as usize..(fr.text_emb + n * 256) as usize];
        let want = rows(&bin(c["textEmb"].as_str().unwrap()), 256);
        let (max, rel) = diff(emb, &want);
        eprintln!("case {ci}: text_emb max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-4, "text_emb rel {rel}");
        // The vector field from today's text encoding, one step, then all six.
        b.write(fr.text_emb, &want);
        let f = c["frames"].as_u64().unwrap() as u32;
        pl.ops.clear();
        let bk = plan::back(&mut pl, &nm, &m.fixed, &fr, n, f);
        b.ensure(pl.size);
        let noise = rows(&bin(c["noise"].as_str().unwrap()), 144);
        b.write(bk.lat, &noise);
        let flows: Vec<usize> = pl
            .ops
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o, Op::Flow { .. }))
            .map(|(i, _)| i)
            .collect();
        b.run(&pl.ops[..=flows[0]]);
        let lat = |b: &CpuBackend| b.arena[bk.lat as usize..(bk.lat + f * 144) as usize].to_vec();
        let (max, rel) = diff(&lat(&b), &rows(&bin(c["step0"].as_str().unwrap()), 144));
        eprintln!("case {ci}: step 0 max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-4, "step 0 rel {rel}");
        b.run(&pl.ops[flows[0] + 1..=flows[plan::STEPS - 1]]);
        let (max, rel) = diff(&lat(&b), &rows(&bin(c["latent"].as_str().unwrap()), 144));
        eprintln!("case {ci}: six steps max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-3, "latent rel {rel}");
        // The vocoder from today's latent.
        b.write(bk.lat, &rows(&bin(c["latent"].as_str().unwrap()), 144));
        b.run(&pl.ops[flows[plan::STEPS - 1] + 1..]);
        let wav = &b.arena[bk.wav as usize..(bk.wav + f * 6 * 512) as usize];
        let (max, rel) = diff(wav, &bin(c["wav"].as_str().unwrap()));
        eprintln!("case {ci}: wav max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-3, "wav rel {rel}");
    }
}

/// A native device (Metal here), or none (a machine without a GPU: the GPU checks say so and pass).
pub(super) fn gpu(p: &Pack) -> Option<gpu::GpuBackend> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok();
    let Some(adapter) = adapter else {
        eprintln!("tts: no GPU: skipped");
        return None;
    };
    let (d, q) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    let gpu_bytes = meta_num(&p.header.meta, "gpu_bytes").unwrap() as u64;
    let b = pollster::block_on(gpu::GpuBackend::new(d, q, gpu_bytes));
    b.upload(0, &weights(p)[..gpu_bytes as usize]);
    Some(b)
}

/// The GPU's line against the CPU's: each program's outputs within float rounding of each other.
#[test]
fn gpu_matches_cpu() {
    let Some(p) = pack() else { return };
    let Some(mut g) = gpu(&p) else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let mut c = CpuBackend {
        weights: weights(&p),
        arena: vec![],
    };
    m.init(&mut c);
    m.init(&mut g);
    let fx = &cases()[0];
    let text = fx["text"].as_str().unwrap();
    let style = fx["style"].as_str().unwrap();
    let now = || 0.0;
    let (wc, tc) = pollster::block_on(speak(&m, &mut c, text, style, 1.0, &now)).unwrap();
    let (wg, tg) = pollster::block_on(speak(&m, &mut g, text, style, 1.0, &now)).unwrap();
    eprintln!(
        "duration cpu {} gpu {}; frames {} {}",
        tc.duration, tg.duration, tc.frames, tg.frames
    );
    assert_eq!(tc.frames, tg.frames);
    let (max, rel) = diff(&wg, &wc);
    eprintln!(
        "gpu vs cpu wav: max {max:.2e} rel {rel:.2e}; {} dispatches",
        g.dispatches
    );
    assert!(rel < 1e-3, "gpu vs cpu rel {rel}");
    let (max, rel) = diff(&wg, &bin(fx["wav"].as_str().unwrap()));
    eprintln!("gpu vs today's wav: max {max:.2e} rel {rel:.2e}");
    assert!(rel < 1e-3, "gpu vs today's rel {rel}");
    // The same line again on the same device: the same samples.
    let (again, _) = pollster::block_on(speak(&m, &mut g, text, style, 1.0, &now)).unwrap();
    assert!(
        again == wg,
        "the GPU gave different samples for the same line"
    );
}
