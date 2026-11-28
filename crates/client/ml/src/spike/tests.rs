//! Checks against today's runtime: `fixtures.json` (written by `oracle.mjs` with ONNX Runtime) and the pack
//! (`cargo ml-pack llm`). Without the pack (a checkout without `bun run llm`) they say so and pass.

use super::cpu::{CpuLlm, argmax};
use super::pack::Pack;

pub(super) fn pack() -> Option<Pack> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/llm/lfm2.5-350m/model.llpk"
    );
    match std::fs::read(path) {
        Ok(b) => Some(Pack::read(b).expect("the pack reads")),
        Err(_) => {
            eprintln!("spike: no {path} (cargo ml-pack llm): skipped");
            None
        }
    }
}

use super::{FIXTURES, fixture_ids_in as ids, fixture_lines as lines};

#[test]
fn cpu_writes_what_todays_runtime_writes() {
    let Some(p) = pack() else { return };
    let mut m = CpuLlm::new(&p, 256).unwrap();
    let greedy = &FIXTURES[FIXTURES.find("\"greedy\"").unwrap()..];
    let prompt = ids(greedy, "prompt");
    let want = ids(greedy, "ids");
    let mut logits = vec![0.0; m.shape.vocab];
    for (i, &t) in prompt.iter().enumerate() {
        m.step(t, (i + 1 == prompt.len()).then_some(&mut logits[..]));
    }
    // The first step's best logit, as ONNX Runtime has it.
    let top: f32 = greedy[greedy.find("\"logit\":").unwrap() + 8..]
        .split([',', '}'])
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(
        (logits[argmax(&logits)] - top).abs() < 0.05,
        "top logit {} vs {top}",
        logits[argmax(&logits)]
    );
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
    let desc = wgpu::DeviceDescriptor {
        required_limits: super::gpu::limits(&adapter),
        ..Default::default()
    };
    let (d, q) = pollster::block_on(adapter.request_device(&desc)).ok()?;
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
    let Some(mut m) = gpu_model(&p, 1024) else {
        return eprintln!("spike: no GPU: skipped");
    };
    let greedy = &FIXTURES[FIXTURES.find("\"greedy\"").unwrap()..];
    let prompt: Vec<u32> = ids(greedy, "prompt").iter().map(|&x| x as u32).collect();
    let want: Vec<u32> = ids(greedy, "ids").iter().map(|&x| x as u32).collect();
    let now = clock();
    let r = pollster::block_on(m.generate(
        std::slice::from_ref(&prompt),
        super::gpu::Params::greedy(want.len()),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap();
    assert_eq!(r.ids, want);
    // The same prompt in two parts: the second call reads only the last part, and writes the same.
    let (a, b) = prompt.split_at(10);
    let parts = [a.to_vec(), b.to_vec()];
    let r1 = pollster::block_on(m.generate(
        &parts,
        super::gpu::Params::greedy(want.len()),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap();
    let r2 = pollster::block_on(m.generate(
        &parts,
        super::gpu::Params::greedy(want.len()),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap();
    assert_eq!((r1.cached_tokens, r2.cached_tokens), (0, 10));
    assert_eq!(r1.ids, want);
    assert_eq!(r2.ids, want);
    // Sampled: a seed writes the same twice, another seed something else.
    let s = |seed| super::gpu::Params {
        max_tokens: 24,
        temperature: 0.7,
        top_k: 40,
        top_p: 0.9,
        penalty: 1.15,
        seed,
    };
    let x1 = pollster::block_on(m.generate(
        std::slice::from_ref(&prompt),
        s(5),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap()
    .ids;
    let x2 = pollster::block_on(m.generate(
        std::slice::from_ref(&prompt),
        s(5),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap()
    .ids;
    let x3 = pollster::block_on(m.generate(
        std::slice::from_ref(&prompt),
        s(6),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap()
    .ids;
    assert_eq!(x1, x2);
    assert_ne!(x1, x3);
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
    println!(
        "adapter {} ({:?}), dispatches a step {:?}, GPU bytes {:.1} MB",
        info.name,
        info.backend,
        m.dispatches(),
        m.gpu_bytes as f64 / 1e6
    );
    let now = clock();
    let long: Vec<u32> = ids(FIXTURES, "long").iter().map(|&x| x as u32).collect();
    let stops: Vec<u32> = ids(FIXTURES, "stops").iter().map(|&x| x as u32).collect();
    pollster::block_on(m.generate(
        &[vec![1, 2, 3]],
        super::gpu::Params::greedy(8),
        &|_: &[u32]| None,
        &now,
    ))
    .unwrap();
    for run in 0..3 {
        let r = pollster::block_on(m.generate(
            std::slice::from_ref(&long),
            super::gpu::Params::greedy(96),
            &|_: &[u32]| None,
            &now,
        ))
        .unwrap();
        println!(
            "decode {run}: {} tokens in {:.1} ms = {:.1} tok/s; prefill {} tokens {:.1} ms; {} submits, waiting {:.1} ms",
            r.decode_tokens,
            r.decode_ms,
            r.decode_tokens as f64 / r.decode_ms * 1000.0,
            r.prompt_tokens,
            r.prefill_ms,
            r.submits,
            r.wait_ms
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
        println!(
            "  {k}: {n} a step, {:.1} us each, {:.2} ms a step",
            ms * 1000.0 / *n as f64,
            ms
        );
    }
    println!("  sum of dispatches alone: {total:.2} ms a decode step");
    let game = super::gpu::Params {
        max_tokens: 160,
        temperature: 0.0,
        top_k: 40,
        top_p: 0.9,
        penalty: 1.15,
        seed: 1,
    };
    let quote: Vec<u32> = ids(FIXTURES, "quote").iter().map(|&x| x as u32).collect();
    let stops2: Vec<u32> = stops.iter().chain(&quote).copied().collect();
    let stop = |ids: &[u32]| ids.iter().position(|i| stops2.contains(i));
    for (i, parts) in lines().iter().enumerate() {
        let t = now();
        let r = pollster::block_on(m.generate(parts, game, &stop, &now)).unwrap();
        println!(
            "line {}: {:.1} ms all, prompt {} ({} cached) {:.1} ms, {} tokens {:.1} ms ({:.1} tok/s), stop {} wasted {}: {}",
            i + 1,
            now() - t,
            r.prompt_tokens,
            r.cached_tokens,
            r.prefill_ms,
            r.ids.len(),
            r.decode_ms,
            r.decode_tokens as f64 / r.decode_ms.max(1e-9) * 1000.0,
            r.stop,
            r.wasted,
            super::text(&p, &r.ids)
        );
    }
}

pub(super) fn voice_pack() -> Option<Pack> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/voice/supertonic-3/block.llpk"
    );
    std::fs::read(path)
        .ok()
        .map(|b| Pack::read(b).unwrap())
        .or_else(|| {
            eprintln!("spike: no {path} (cargo ml-pack voice): skipped");
            None
        })
}

#[test]
fn voice_block_on_the_gpu_is_the_cpu_block() {
    use super::voice::*;
    let Some(p) = voice_pack() else { return };
    let Some((d, q, _)) = device() else { return };
    let t = 43;
    let x = input(t);
    let want = cpu_block(&Weights::of(&p).unwrap(), &x, t);
    let b = pollster::block_on(GpuBlock::new(d, q, &p.header, &p.bytes, t)).unwrap();
    b.queue.write_buffer(&b.x, 0, unsafe {
        std::slice::from_raw_parts(x.as_ptr() as *const u8, x.len() * 4)
    });
    let got = pollster::block_on(b.run(1));
    let worst = got
        .iter()
        .zip(&want)
        .map(|(a, b)| (a - b).abs() / (1.0 + b.abs()))
        .fold(0f32, f32::max);
    assert!(worst < 1e-4, "worst relative difference {worst}");
    // The block changes its input (not a copy through).
    assert!(got.iter().zip(&x).any(|(a, b)| (a - b).abs() > 1e-3));
}

/// `cargo test -p client-ml --release -- --ignored --nocapture bench_voice_native`.
#[test]
#[ignore]
fn bench_voice_native() {
    use super::voice::*;
    let Some(p) = voice_pack() else { return };
    let w = Weights::of(&p).unwrap();
    let mut gpu_rate = std::collections::BTreeMap::new();
    let mut floor = 0.0;
    let mut cpu_rate = std::collections::BTreeMap::new();
    for t in [15, 43, 129, 258] {
        let x = input(t);
        let now = clock();
        let t0 = now();
        let reps = 3;
        for _ in 0..reps {
            std::hint::black_box(cpu_block(&w, &x, t));
        }
        let cpu_ms = (now() - t0) / reps as f64;
        let (d, q, _) = device().unwrap();
        let b = pollster::block_on(GpuBlock::new(d, q, &p.header, &p.bytes, t)).unwrap();
        b.queue.write_buffer(&b.x, 0, unsafe {
            std::slice::from_raw_parts(x.as_ptr() as *const u8, x.len() * 4)
        });
        let gpu_ms = pollster::block_on(b.time(40, 5, &now));
        if t == 15 {
            floor = pollster::block_on(b.dispatch_floor(400, &now)) / 1000.0;
            println!("dispatch floor {:.1} us", floor * 1e6);
        }
        println!(
            "block T={t}: CPU one thread {cpu_ms:.2} ms ({:.1} GMAC/s), GPU {:.3} ms ({:.1} GMAC/s)",
            block_macs(t) / cpu_ms / 1e6,
            gpu_ms,
            block_macs(t) / gpu_ms / 1e6
        );
        gpu_rate.insert(t, block_macs(t) / gpu_ms * 1000.0);
        cpu_rate.insert(t, block_macs(t) / cpu_ms * 1000.0);
    }
    let pick = |m: &std::collections::BTreeMap<usize, f64>, t: usize| {
        *m.iter().min_by_key(|(k, _)| k.abs_diff(t)).unwrap().1
    };
    for (name, m, f) in [("GPU", &gpu_rate, floor), ("CPU", &cpu_rate, 0.0)] {
        let e = line_estimate(&p.header.meta, 3.0, &|t| pick(m, t), f);
        let total: f64 = e.iter().sum();
        println!(
            "{name} estimate, a 3 s line: text {:.1} ms, vector field {:.1} ms, vocoder {:.1} ms = {:.1} ms, {:.1}x real time",
            e[0] * 1e3,
            e[1] * 1e3,
            e[2] * 1e3,
            total * 1e3,
            3.0 / total
        );
    }
    println!(
        "voice weights stored: {:.1} MB",
        graph_bytes(&p.header.meta) / 1e6
    );
}
