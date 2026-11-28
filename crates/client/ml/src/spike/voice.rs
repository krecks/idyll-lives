//! One Supertonic ConvNeXt block (the vector estimator's first; the vocoder's ten are the same shape): on one CPU
//! thread (the reference, and OD-19's number) and on the GPU (three dispatches). gate-3.md scales its measured time
//! by the four graphs' multiply-adds (`cargo ml-pack voice` puts them in the pack's meta) into an estimate of a line.

use super::gpu::{Kernel, bind, read_back};
use super::pack::{Header, Pack, meta_num};

pub const C: usize = 512;
pub const F: usize = 2048;
const KS: usize = 5;
const PADL: usize = 2;
const EPS: f32 = 1e-6;
/// Frames a GEMM thread carries.
const TT: usize = 8;

/// Latent frames a second of speech (44.1 kHz, 512-sample hop, 6 frames a latent frame) and vocoder frames a second.
pub const LATENT_HZ: f64 = 44100.0 / 512.0 / 6.0;
pub const VOCODER_HZ: f64 = 44100.0 / 512.0;
/// Characters a second of speech (the text encoder's frames; about today's lines).
pub const CHARS_HZ: f64 = 15.0;
/// Flow-matching steps a line (`voice/supertonic.ts` STEPS).
pub const STEPS: f64 = 6.0;

/// Abramowitz and Stegun 7.1.26 (|error| < 1.5e-7), as the shader has it; its published constants.
#[allow(clippy::excessive_precision)]
pub fn erf(x: f32) -> f32 {
    let a = x.abs();
    let t = 1.0 / (1.0 + 0.3275911 * a);
    let y = 1.0
        - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t
            + 0.254829592)
            * t
            * (-a * a).exp();
    if x >= 0.0 { y } else { -y }
}

/// The block's weights, as f32 slices (CPU) out of the pack.
pub struct Weights<'a> {
    pub dw_w: &'a [f32],
    pub dw_b: &'a [f32],
    pub ln_w: &'a [f32],
    pub ln_b: &'a [f32],
    pub pw1_q: &'a [u8],
    pub pw1_s: &'a [f32],
    pub pw1_b: &'a [f32],
    pub pw2_q: &'a [u8],
    pub pw2_s: &'a [f32],
    pub pw2_b: &'a [f32],
    pub gamma: &'a [f32],
}

impl<'a> Weights<'a> {
    pub fn of(p: &'a Pack) -> Result<Self, String> {
        Ok(Weights {
            dw_w: p.f32("dw.w")?,
            dw_b: p.f32("dw.b")?,
            ln_w: p.f32("ln.w")?,
            ln_b: p.f32("ln.b")?,
            pw1_q: p.u8("pw1.q")?,
            pw1_s: p.f32("pw1.s")?,
            pw1_b: p.f32("pw1.b")?,
            pw2_q: p.u8("pw2.q")?,
            pw2_s: p.f32("pw2.s")?,
            pw2_b: p.f32("pw2.b")?,
            gamma: p.f32("gamma")?,
        })
    }
}

/// `y[t][n] = Σ_k W[n][k] x[t][k]` over 8-bit blocks of 32 (zero 128).
fn gemm8(q: &[u8], s: &[f32], n: usize, k: usize, x: &[f32], t: usize, y: &mut [f32]) {
    let nb = k / 32;
    let mut w = vec![0f32; k];
    for r in 0..n {
        for b in 0..nb {
            let sc = s[r * nb + b];
            for i in 0..32 {
                w[b * 32 + i] = (q[(r * nb + b) * 32 + i] as f32 - 128.0) * sc;
            }
        }
        for f in 0..t {
            let xs = &x[f * k..(f + 1) * k];
            let mut acc = [0f32; 8];
            for (wc, xc) in w.as_chunks::<8>().0.iter().zip(xs.as_chunks::<8>().0) {
                for i in 0..8 {
                    acc[i] += wc[i] * xc[i];
                }
            }
            y[f * n + r] = acc.iter().sum();
        }
    }
}

/// The block on one CPU thread: `x` [C][T] in, the output [C][T].
pub fn cpu_block(w: &Weights, x: &[f32], t: usize) -> Vec<f32> {
    let mut ln = vec![0f32; t * C];
    for f in 0..t {
        let mut v = [0f32; C];
        for c in 0..C {
            let mut acc = w.dw_b[c];
            for k in 0..KS {
                let at = f as isize + k as isize - PADL as isize;
                if at >= 0 && (at as usize) < t {
                    acc += w.dw_w[c * KS + k] * x[c * t + at as usize];
                }
            }
            v[c] = acc;
        }
        let mean = v.iter().sum::<f32>() / C as f32;
        let var = v.iter().map(|a| (a - mean) * (a - mean)).sum::<f32>() / C as f32;
        let inv = 1.0 / (var + EPS).sqrt();
        for c in 0..C {
            ln[f * C + c] = (v[c] - mean) * inv * w.ln_w[c] + w.ln_b[c];
        }
    }
    let mut g = vec![0f32; t * F];
    gemm8(w.pw1_q, w.pw1_s, F, C, &ln, t, &mut g);
    for f in 0..t {
        for n in 0..F {
            let z = g[f * F + n] + w.pw1_b[n];
            g[f * F + n] = 0.5 * z * (1.0 + erf(z * std::f32::consts::FRAC_1_SQRT_2));
        }
    }
    let mut u = vec![0f32; t * C];
    gemm8(w.pw2_q, w.pw2_s, C, F, &g, t, &mut u);
    let mut out = vec![0f32; C * t];
    for c in 0..C {
        for f in 0..t {
            out[c * t + f] = x[c * t + f] + w.gamma[c] * (u[f * C + c] + w.pw2_b[c]);
        }
    }
    out
}

/// Multiply-adds of one block over `t` frames.
pub fn block_macs(t: usize) -> f64 {
    (2 * C * F * t + C * KS * t) as f64
}

/// The four graphs' multiply-adds a frame, from the pack's meta: (duration, text, vector field, vocoder).
pub fn graph_macs(meta: &str) -> [f64; 4] {
    let at = |name: &str| {
        meta.find(&format!("\"{name}\":"))
            .map(|i| &meta[i..])
            .and_then(|m| meta_num(m, "macs"))
            .unwrap_or(0.0)
    };
    [
        at("duration_predictor"),
        at("text_encoder"),
        at("vector_estimator"),
        at("vocoder"),
    ]
}

/// The four graphs' matrix ops (a dispatch each at least): (duration + text, vector field, vocoder).
pub fn graph_ops(meta: &str) -> [f64; 3] {
    let at = |name: &str| {
        meta.find(&format!("\"{name}\":"))
            .map(|i| &meta[i..])
            .and_then(|m| meta_num(m, "ops"))
            .unwrap_or(0.0)
    };
    [
        at("duration_predictor") + at("text_encoder"),
        at("vector_estimator"),
        at("vocoder"),
    ]
}

/// The weights' stored bytes of the four graphs (what the GPU would hold, 8-bit as shipped).
pub fn graph_bytes(meta: &str) -> f64 {
    [
        "duration_predictor",
        "text_encoder",
        "vector_estimator",
        "vocoder",
    ]
    .iter()
    .map(|n| {
        meta.find(&format!("\"{n}\":"))
            .map(|i| &meta[i..])
            .and_then(|m| meta_num(m, "bytes"))
            .unwrap_or(0.0)
    })
    .sum()
}

/// Seconds of work for a line of `seconds`, given the block's multiply-adds a second at each graph's frame count
/// (`rate(frames)`): vector field `STEPS` times at the latent frames, vocoder at its frames, text encoder at the
/// characters (the duration predictor with it).
/// `dispatch`: seconds a dispatch costs at least, added once a matrix op a pass (conservative: the block's measured
/// time already holds its own three).
pub fn line_estimate(
    meta: &str,
    seconds: f64,
    rate: &dyn Fn(usize) -> f64,
    dispatch: f64,
) -> [f64; 3] {
    let [dp, te, ve, voc] = graph_macs(meta);
    let [ot, ov, oc] = graph_ops(meta);
    let tl = (seconds * LATENT_HZ).ceil() as usize;
    let tv = (seconds * VOCODER_HZ).ceil() as usize;
    let tc = (seconds * CHARS_HZ).ceil() as usize;
    [
        (dp + te) * tc as f64 / rate(tc) + ot * dispatch,
        (ve * tl as f64 / rate(tl) + ov * dispatch) * STEPS,
        voc * tv as f64 / rate(tv) + oc * dispatch,
    ]
}

/// The block on the GPU for `t` frames, every bind group made at load.
pub struct GpuBlock {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub t: usize,
    kernels: [Kernel; 3],
    groups: Vec<wgpu::BindGroup>,
    w1: wgpu::BindGroup,
    w2: wgpu::BindGroup,
    pub x: wgpu::Buffer,
    out: wgpu::Buffer,
    readback: wgpu::Buffer,
    pub gpu_bytes: u64,
}

fn buffer(device: &wgpu::Device, size: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: (size.max(4) as u64).next_multiple_of(4),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

fn storage_layout(device: &wgpu::Device, ro: &[bool]) -> wgpu::BindGroupLayout {
    let entries: Vec<_> = ro
        .iter()
        .enumerate()
        .map(|(i, &read_only)| wgpu::BindGroupLayoutEntry {
            binding: i as u32,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        })
        .collect();
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

impl GpuBlock {
    /// `tensor(name)`: the pack's bytes of a tensor (all in memory: the block is 2.4 MB).
    pub async fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        header: &Header,
        data: &[u8],
        t: usize,
    ) -> Result<GpuBlock, String> {
        let mut gpu_bytes = 0u64;
        let mut tensor = |name: &str| -> Result<wgpu::Buffer, String> {
            let e = header.get(name)?;
            let b = buffer(&device, e.bytes);
            queue.write_buffer(
                &b,
                0,
                data.get(e.offset..e.offset + e.bytes)
                    .ok_or("voice pack cut short")?,
            );
            gpu_bytes += e.bytes as u64;
            Ok(b)
        };
        let (dw_w, dw_b, ln_w, ln_b) = (
            tensor("dw.w")?,
            tensor("dw.b")?,
            tensor("ln.w")?,
            tensor("ln.b")?,
        );
        let (q1, s1, b1, q2, s2, b2, gamma) = (
            tensor("pw1.q")?,
            tensor("pw1.s")?,
            tensor("pw1.b")?,
            tensor("pw2.q")?,
            tensor("pw2.s")?,
            tensor("pw2.b")?,
            tensor("gamma")?,
        );
        let x = buffer(&device, C * t * 4);
        let ln = buffer(&device, t * C * 4);
        let g = buffer(&device, t * F * 4);
        let out = buffer(&device, C * t * 4);
        gpu_bytes += (C * t * 3 + t * F) as u64 * 4;
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: None,
            size: (C * t * 4) as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let src = include_str!("wgsl/voice.wgsl");
        let consts = |k: usize, n: usize| {
            format!(
                "const C: u32 = {C}u; const F: u32 = {F}u; const T: u32 = {t}u; const KS: u32 = {KS}u; const DIL: u32 = 1u; const PADL: u32 = {PADL}u; const EPS: f32 = {EPS:e}; const K: u32 = {k}u; const N: u32 = {n}u; const TT: u32 = {TT}u;"
            )
        };
        let g0 = || storage_layout(&device, &[true, true, true, true, true, false]);
        let g1 = || storage_layout(&device, &[true, true, true]);
        let make = |label: &'static str, entry: &'static str, k: usize, n: usize, two: bool| {
            let (device, consts) = (&device, consts(k, n));
            let (l0, l1) = (g0(), g1());
            async move {
                let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(label),
                    source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{src}").into()),
                });
                let layouts: Vec<Option<&wgpu::BindGroupLayout>> = if two {
                    vec![Some(&l0), Some(&l1)]
                } else {
                    vec![Some(&l0)]
                };
                let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: None,
                    bind_group_layouts: &layouts,
                    immediate_size: 0,
                });
                let pipeline = device
                    .create_compute_pipeline_async(&wgpu::ComputePipelineDescriptor {
                        label: Some(label),
                        layout: Some(&pl),
                        module: &module,
                        entry_point: Some(entry),
                        compilation_options: Default::default(),
                        cache: None,
                    })
                    .await;
                (
                    Kernel {
                        pipeline,
                        layout: l0,
                    },
                    l1,
                )
            }
        };
        let (k0, _) = make("dwln", "dwln", C, C, false).await;
        let (k1, l1a) = make("pw1", "pw1", C, F, true).await;
        let (k2, l1b) = make("pw2", "pw2", F, C, true).await;
        let groups = vec![
            bind(&device, &k0, &[&x, &dw_w, &dw_b, &ln_w, &ln_b, &ln]),
            bind(&device, &k1, &[&ln, &b1, &b1, &b1, &b1, &g]),
            bind(&device, &k2, &[&g, &b2, &gamma, &x, &x, &out]),
        ];
        let w = |l: &wgpu::BindGroupLayout,
                 q: &wgpu::Buffer,
                 s: &wgpu::Buffer,
                 input: &wgpu::Buffer| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: l,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: q.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: s.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: input.as_entire_binding(),
                    },
                ],
            })
        };
        let (w1, w2) = (w(&l1a, &q1, &s1, &ln), w(&l1b, &q2, &s2, &g));
        Ok(GpuBlock {
            device,
            queue,
            t,
            kernels: [k0, k1, k2],
            groups,
            w1,
            w2,
            x,
            out,
            readback,
            gpu_bytes,
        })
    }

    /// `reps` blocks in one pass (the same input each time: timing).
    pub fn encode(&self, reps: usize) -> wgpu::CommandEncoder {
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for _ in 0..reps {
                pass.set_pipeline(&self.kernels[0].pipeline);
                pass.set_bind_group(0, &self.groups[0], &[]);
                pass.dispatch_workgroups(self.t as u32, 1, 1);
                pass.set_pipeline(&self.kernels[1].pipeline);
                pass.set_bind_group(0, &self.groups[1], &[]);
                pass.set_bind_group(1, &self.w1, &[]);
                pass.dispatch_workgroups((F / 32) as u32, self.t.div_ceil(TT) as u32, 1);
                pass.set_pipeline(&self.kernels[2].pipeline);
                pass.set_bind_group(0, &self.groups[2], &[]);
                pass.set_bind_group(1, &self.w2, &[]);
                pass.dispatch_workgroups((C / 32) as u32, self.t.div_ceil(TT) as u32, 1);
            }
        }
        enc
    }

    /// `reps` lone depthwise+norm dispatches over one frame: what a dispatch costs at least.
    pub async fn dispatch_floor(&self, reps: usize, now: &dyn Fn() -> f64) -> f64 {
        let run = || {
            let mut enc = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.kernels[0].pipeline);
                pass.set_bind_group(0, &self.groups[0], &[]);
                for _ in 0..reps {
                    pass.dispatch_workgroups(1, 1, 1);
                }
            }
            enc.copy_buffer_to_buffer(&self.out, 0, &self.readback, 0, Some(4));
            self.queue.submit([enc.finish()]);
            read_back(&self.device, &self.readback, 4)
        };
        run().await;
        let t = now();
        run().await;
        (now() - t) / reps as f64
    }

    /// The median ms of `trials` runs of `reps` blocks.
    pub async fn time(&self, reps: usize, trials: usize, now: &dyn Fn() -> f64) -> f64 {
        self.run(reps).await;
        let mut v = vec![];
        for _ in 0..trials {
            let t = now();
            self.run(reps).await;
            v.push((now() - t) / reps as f64);
        }
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        v[v.len() / 2]
    }

    /// Runs `reps` blocks and reads the output back.
    pub async fn run(&self, reps: usize) -> Vec<f32> {
        let mut enc = self.encode(reps);
        enc.copy_buffer_to_buffer(&self.out, 0, &self.readback, 0, None);
        self.queue.submit([enc.finish()]);
        read_back(&self.device, &self.readback, (C * self.t * 4) as u64)
            .await
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect()
    }
}

/// A test input: smooth, bounded, the same everywhere.
pub fn input(t: usize) -> Vec<f32> {
    (0..C * t)
        .map(|i| ((i % 977) as f32 * 0.37).sin() * 0.8)
        .collect()
}
