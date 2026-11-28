//! Checks against today's runtime: `fixtures.json` (written by `oracle.mjs` with ONNX Runtime) and the pack
//! (`cargo ml-pack llm`). Without the pack (a checkout without `bun run llm`) they say so and pass.

use super::cpu::{CpuLlm, argmax};
use super::pack::Pack;

pub(super) fn pack() -> Option<Pack> {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../web/public/llm/lfm2.5-350m/model.llpk");
    match std::fs::read(path) {
        Ok(b) => Some(Pack::read(b).expect("the pack reads")),
        Err(_) => {
            eprintln!("spike: no {path} (cargo ml-pack llm): skipped");
            None
        }
    }
}

/// `"key":[1,2,3]` out of the fixtures (numbers only).
pub(super) fn ids(json: &str, key: &str) -> Vec<usize> {
    let at = json.find(&format!("\"{key}\":[")).unwrap() + key.len() + 4;
    let end = at + json[at..].find(']').unwrap();
    json[at..end].split(',').filter(|s| !s.is_empty()).map(|s| s.trim().parse().unwrap()).collect()
}

pub(super) const FIXTURES: &str = include_str!("fixtures.json");

#[test]
fn cpu_writes_what_todays_runtime_writes() {
    let Some(p) = pack() else { return };
    let mut m = CpuLlm::new(&p).unwrap();
    let greedy = &FIXTURES[FIXTURES.find("\"greedy\"").unwrap()..];
    let prompt = ids(greedy, "prompt");
    let want = ids(greedy, "ids");
    let mut logits = vec![0.0; m.shape.vocab];
    for (i, &t) in prompt.iter().enumerate() {
        m.step(t, (i + 1 == prompt.len()).then_some(&mut logits[..]));
    }
    // The first step's best logit, as ONNX Runtime has it.
    let top: f32 = greedy[greedy.find("\"logit\":").unwrap() + 8..].split([',', '}']).next().unwrap().parse().unwrap();
    assert!((logits[argmax(&logits)] - top).abs() < 0.05, "top logit {} vs {top}", logits[argmax(&logits)]);
    let mut got = vec![];
    for _ in 0..want.len() {
        let id = argmax(&logits);
        got.push(id);
        m.step(id, Some(&mut logits));
    }
    assert_eq!(got, want);
}

/// A native device (Metal here), or none (a machine without a GPU: the GPU checks say so and pass).
pub(super) fn device() -> Option<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok()?;
    let info = adapter.get_info();
    let (d, q) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    Some((d, q, info))
}

pub(super) fn gpu_model(p: &Pack, ctx: usize) -> Option<super::gpu::GpuLlm> {
    let (d, q, _) = device()?;
    let m = pollster::block_on(super::gpu::GpuLlm::new(d, q, &p.header, ctx)).unwrap();
    for t in &p.header.tensors {
        m.upload(&t.name, 0, p.u8(&t.name).unwrap());
    }
    Some(m)
}

fn clock() -> impl Fn() -> f64 {
    let t = std::time::Instant::now();
    move || t.elapsed().as_secs_f64() * 1000.0
}

#[test]
fn gpu_writes_what_todays_runtime_writes() {
    let Some(p) = pack() else { return };
    let Some(mut m) = gpu_model(&p, 1024) else { return eprintln!("spike: no GPU: skipped") };
    let greedy = &FIXTURES[FIXTURES.find("\"greedy\"").unwrap()..];
    let prompt: Vec<u32> = ids(greedy, "prompt").iter().map(|&x| x as u32).collect();
    let want: Vec<u32> = ids(greedy, "ids").iter().map(|&x| x as u32).collect();
    let now = clock();
    let r = pollster::block_on(m.generate(&[prompt.clone()], super::gpu::Params::greedy(want.len()), &[], &now)).unwrap();
    assert_eq!(r.ids, want);
    // The same prompt in two parts: the second call reads only the last part, and writes the same.
    let (a, b) = prompt.split_at(10);
    let parts = [a.to_vec(), b.to_vec()];
    let r1 = pollster::block_on(m.generate(&parts, super::gpu::Params::greedy(want.len()), &[], &now)).unwrap();
    let r2 = pollster::block_on(m.generate(&parts, super::gpu::Params::greedy(want.len()), &[], &now)).unwrap();
    assert_eq!((r1.cached_tokens, r2.cached_tokens), (0, 10));
    assert_eq!(r1.ids, want);
    assert_eq!(r2.ids, want);
    // Sampled: a seed writes the same twice, another seed something else.
    let s = |seed| super::gpu::Params { max_tokens: 24, temperature: 0.7, top_k: 40, top_p: 0.9, penalty: 1.15, seed };
    let x1 = pollster::block_on(m.generate(&[prompt.clone()], s(5), &[], &now)).unwrap().ids;
    let x2 = pollster::block_on(m.generate(&[prompt.clone()], s(5), &[], &now)).unwrap().ids;
    let x3 = pollster::block_on(m.generate(&[prompt.clone()], s(6), &[], &now)).unwrap().ids;
    assert_eq!(x1, x2);
    assert_ne!(x1, x3);
}

/// The bench's lines (`fixtures.json` `lines`): each ask's parts as ids.
pub(super) fn lines() -> Vec<Vec<Vec<u32>>> {
    let at = FIXTURES.find("\"lines\":[").unwrap();
    let mut out = vec![];
    for chunk in FIXTURES[at..].split("\"parts\":").skip(1) {
        let end = chunk.find("]]").unwrap();
        let parts = chunk[1..end].split("],[").map(|p| p.trim_matches(['[', ']']).split(',').map(|x| x.parse().unwrap()).collect()).collect();
        out.push(parts);
    }
    out
}

/// `cargo test -p client-ml --release -- --ignored --nocapture bench_native`: the native numbers for gate-3.md.
#[test]
#[ignore]
fn bench_native() {
    let Some(p) = pack() else { return };
    let (d, q, info) = device().unwrap();
    let mut m = pollster::block_on(super::gpu::GpuLlm::new(d, q, &p.header, 1024)).unwrap();
    for t in &p.header.tensors {
        m.upload(&t.name, 0, p.u8(&t.name).unwrap());
    }
    println!("adapter {} ({:?}), dispatches a step {:?}, GPU bytes {:.1} MB", info.name, info.backend, m.dispatches(), m.gpu_bytes as f64 / 1e6);
    let now = clock();
    let long: Vec<u32> = ids(FIXTURES, "long").iter().map(|&x| x as u32).collect();
    let stops: Vec<u32> = ids(FIXTURES, "stops").iter().map(|&x| x as u32).collect();
    pollster::block_on(m.generate(&[vec![1, 2, 3]], super::gpu::Params::greedy(8), &[], &now)).unwrap();
    for run in 0..3 {
        let r = pollster::block_on(m.generate(&[long.clone()], super::gpu::Params::greedy(96), &[], &now)).unwrap();
        println!(
            "decode {run}: {} tokens in {:.1} ms = {:.1} tok/s; prefill {} tokens {:.1} ms; {} submits, waiting {:.1} ms",
            r.decode_tokens, r.decode_ms, r.decode_tokens as f64 / r.decode_ms * 1000.0, r.prompt_tokens, r.prefill_ms, r.submits, r.wait_ms
        );
    }
    let mut sum: std::collections::BTreeMap<String, (usize, f64)> = Default::default();
    for (k, n, ms) in m.profile(50, &now) {
        let e = sum.entry(format!("{k} ({n} groups)")).or_default();
        e.0 += 1;
        e.1 += ms;
    }
    let total: f64 = sum.values().map(|v| v.1).sum();
    for (k, (n, ms)) in &sum {
        println!("  {k}: {n} a step, {:.1} us each, {:.2} ms a step", ms * 1000.0 / *n as f64, ms);
    }
    println!("  sum of dispatches alone: {total:.2} ms a decode step");
    let game = super::gpu::Params { max_tokens: 160, temperature: 0.0, top_k: 40, top_p: 0.9, penalty: 1.15, seed: 1 };
    let quote: Vec<u32> = ids(FIXTURES, "quote").iter().map(|&x| x as u32).collect();
    let stops2: Vec<u32> = stops.iter().chain(&quote).copied().collect();
    for (i, parts) in lines().iter().enumerate() {
        let t = now();
        let r = pollster::block_on(m.generate(parts, game, &stops2, &now)).unwrap();
        println!(
            "line {}: {:.1} ms all, prompt {} ({} cached) {:.1} ms, {} tokens {:.1} ms ({:.1} tok/s), stop {} wasted {}: {}",
            i + 1, now() - t, r.prompt_tokens, r.cached_tokens, r.prefill_ms, r.ids.len(), r.decode_ms,
            r.decode_tokens as f64 / r.decode_ms.max(1e-9) * 1000.0, r.stop, r.wasted, super::text(&p, &r.ids)
        );
    }
}
