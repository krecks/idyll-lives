//! Checks against ONNX Runtime: `fixtures.json` (written by `oracle.mjs` with ONNX Runtime) and the pack
//! (`cargo ml-pack llm`). Without the pack (a checkout without `cargo fetch-llm`) they say so and pass.

use super::cpu::{CpuLlm, argmax};
use super::pack::Pack;

pub(crate) fn pack() -> Option<Pack> {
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

use super::{FIXTURES, fixture_ids_in as ids};

#[test]
fn cpu_writes_what_the_reference_runtime_writes() {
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
pub(crate) fn device() -> Option<(wgpu::Device, wgpu::Queue, wgpu::AdapterInfo)> {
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

pub(crate) fn clock() -> impl Fn() -> f64 {
    let t = std::time::Instant::now();
    move || t.elapsed().as_secs_f64() * 1000.0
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
