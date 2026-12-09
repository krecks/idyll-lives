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
