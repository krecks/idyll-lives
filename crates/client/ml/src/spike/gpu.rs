//! LFM2.5's decode on wgpu: one buffer a tensor (written as the pack streams in), every bind group made at load,
//! a token as ~90 dispatches in one compute pass, and tokens chained on the GPU: the sampler writes the id where the
//! next step's embed reads it and moves the position on, so `CHAIN` steps go in one submit and their ids come back
//! in one readback.

use super::cpu::Shape;
use super::pack::Header;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use wgpu::util::DeviceExt;

/// Decode steps a submit (RUST-PLAN.md 5: 8 ids come back at once; at most 7 written past a stop).
pub const CHAIN: usize = 8;
/// Prompt steps a submit.
pub const PREFILL_CHAIN: usize = 64;

/// What a line is written with (as `GenParams`; the sentence and start rules are ML-03's).
#[derive(Clone, Copy, Debug)]
pub struct Params {
    pub max_tokens: usize,
    pub temperature: f32,
    pub top_k: u32,
    pub top_p: f32,
    pub penalty: f32,
    pub seed: u32,
}

impl Params {
    pub fn greedy(max_tokens: usize) -> Params {
        Params {
            max_tokens,
            temperature: 0.0,
            top_k: 40,
            top_p: 0.9,
            penalty: 1.0,
            seed: 1,
        }
    }
}

/// A reply and its times (ms, by the caller's clock).
#[derive(Clone, Debug, Default)]
pub struct Reply {
    pub ids: Vec<u32>,
    pub prompt_tokens: usize,
    pub cached_tokens: usize,
    pub prefill_ms: f64,
    /// Tokens written after the first chain, in `decode_ms` (with the wasted ones: the GPU wrote them).
    pub decode_tokens: usize,
    pub decode_ms: f64,
    /// Decode submits, and the time spent waiting on their readbacks after the first.
    pub submits: usize,
    pub wait_ms: f64,
    pub stop: &'static str,
    /// Tokens the GPU wrote past the stop (wasted).
    pub wasted: usize,
}

fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(4).next_multiple_of(4),
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    })
}

/// A bind group layout of storage buffers (`true`: read-only), and a uniform at `uniform` if given.
fn layout(device: &wgpu::Device, ro: &[bool], uniform: Option<u32>) -> wgpu::BindGroupLayout {
    let mut entries: Vec<wgpu::BindGroupLayoutEntry> = ro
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
    if let Some(b) = uniform {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        });
    }
    device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: None,
        entries: &entries,
    })
}

/// A pipeline and its layout.
pub struct Kernel {
    pub pipeline: wgpu::ComputePipeline,
    pub layout: wgpu::BindGroupLayout,
}

/// `consts` are prepended to `src`; made through `createComputePipelineAsync` on the web (OD-3's patch).
pub async fn kernel(
    device: &wgpu::Device,
    label: &str,
    consts: &str,
    src: &str,
    entry: &str,
    bgl: wgpu::BindGroupLayout,
) -> Kernel {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(format!("{consts}\n{src}").into()),
    });
    let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: None,
        bind_group_layouts: &[Some(&bgl)],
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
    Kernel {
        pipeline,
        layout: bgl,
    }
}

pub fn bind(device: &wgpu::Device, k: &Kernel, buffers: &[&wgpu::Buffer]) -> wgpu::BindGroup {
    let entries: Vec<wgpu::BindGroupEntry> = buffers
        .iter()
        .enumerate()
        .map(|(i, b)| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: b.as_entire_binding(),
        })
        .collect();
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &k.layout,
        entries: &entries,
    })
}

/// A recorded dispatch: kernel, its bind group, workgroups.
struct Op {
    kernel: usize,
    group: wgpu::BindGroup,
    count: u32,
}

/// Read `size` bytes of `buf` (MAP_READ) once the GPU is done with it.
pub fn read_back(
    device: &wgpu::Device,
    buf: &wgpu::Buffer,
    size: u64,
) -> impl Future<Output = Vec<u8>> {
    struct Slot {
        done: Option<bool>,
        waker: Option<Waker>,
    }
    struct Wait(Arc<Mutex<Slot>>);
    impl Future for Wait {
        type Output = bool;
        fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<bool> {
            let mut s = self.0.lock().unwrap();
            match s.done {
                Some(ok) => Poll::Ready(ok),
                None => {
                    s.waker = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        }
    }
    let slot = Arc::new(Mutex::new(Slot {
        done: None,
        waker: None,
    }));
    let s2 = slot.clone();
    buf.slice(..size).map_async(wgpu::MapMode::Read, move |r| {
        let mut s = s2.lock().unwrap();
        s.done = Some(r.is_ok());
        if let Some(w) = s.waker.take() {
            w.wake();
        }
    });
    // Natively the callback runs inside poll; on the web from the event loop (poll does nothing there).
    let _ = device.poll(wgpu::PollType::Wait {
        submission_index: None,
        timeout: None,
    });
    let buf = buf.clone();
    async move {
        let ok = Wait(slot).await;
        let out = if ok {
            buf.slice(..size)
                .get_mapped_range()
                .map(|v| v.to_vec())
                .unwrap_or_default()
        } else {
            vec![]
        };
        buf.unmap();
        out
    }
}

/// The model on the GPU.
pub struct GpuLlm {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub shape: Shape,
    pub ctx: usize,
    /// One buffer a pack tensor, by name.
    pub weights: HashMap<String, wgpu::Buffer>,
    kernels: Vec<Kernel>,
    state: wgpu::Buffer,
    prompt: wgpu::Buffer,
    ids: wgpu::Buffer,
    params: wgpu::Buffer,
    conv: wgpu::Buffer,
    saved: Vec<wgpu::Buffer>,
    readback: wgpu::Buffer,
    /// A prompt step's dispatches, and the extra ones of a decode step.
    body: Vec<Op>,
    advance: Op,
    head: Vec<Op>,
    /// Decode steps a submit (`CHAIN`; at most 16).
    pub chain: usize,
    /// Bytes the model's buffers hold (weights, cache, scratch).
    pub gpu_bytes: u64,
    /// The prefix cache: token ids read up to each kept part, and its saved conv state.
    prefixes: Vec<(Vec<u32>, usize)>,
}

const CONV_LAYER: u64 = 8192;

/// The limits the spike asks for: the defaults, with the adapter's storage buffers a stage (the voice GEMM binds 9).
pub fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let a = adapter.limits();
    wgpu::Limits {
        max_storage_buffers_per_shader_stage: a.max_storage_buffers_per_shader_stage.min(10),
        ..Default::default()
    }
}

/// Lanes a row in the GEMV (`ML_LANES` natively, to try others).
fn lanes() -> usize {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(n) = std::env::var("ML_LANES").ok().and_then(|v| v.parse().ok()) {
        return n;
    }
    8
}

impl GpuLlm {
    /// Every buffer and pipeline from the pack's header; the weights are written after (`upload`), as they stream in.
    pub async fn new(
        device: wgpu::Device,
        queue: wgpu::Queue,
        header: &Header,
        ctx: usize,
    ) -> Result<GpuLlm, String> {
        let sh = Shape::of(&header.meta)?;
        let (h, d) = (sh.hidden as u64, sh.head_dim as u64);
        if sh.hidden as u64 * 2 * 4 > CONV_LAYER || ctx > sh.positions {
            return Err("spike: shape out of its bounds".into());
        }
        let mut gpu_bytes = 0;
        let mut weights = HashMap::new();
        for t in &header.tensors {
            if t.name.starts_with("vocab") {
                continue;
            }
            gpu_bytes += t.bytes as u64;
            weights.insert(t.name.clone(), storage(&device, &t.name, t.bytes as u64));
        }
        let mut buf = |label: &str, size: u64| {
            gpu_bytes += size;
            storage(&device, label, size)
        };
        let hb = buf("h", h * 4);
        let t = buf("t", 2 * sh.ffn as u64 * 4);
        let a = buf("a", sh.ffn as u64 * 4);
        let logits = buf("logits", sh.vocab as u64 * 4);
        let sc = buf("scores", sh.heads as u64 * ctx as u64 * 4);
        let state = buf("state", 64);
        let prompt = buf("prompt", ctx as u64 * 4);
        let ids = buf("ids", ctx as u64 * 4);
        let nconv = sh.layers.iter().filter(|&&a| !a).count() as u64;
        let conv = buf("conv", nconv * CONV_LAYER);
        let saved = (0..2)
            .map(|_| buf("conv saved", nconv * CONV_LAYER))
            .collect();
        let kv: Vec<wgpu::Buffer> = sh
            .layers
            .iter()
            .filter(|&&a| a)
            .map(|_| buf("kv", 2 * sh.kv_heads as u64 * ctx as u64 * d * 4))
            .collect();
        let params = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("params"),
            contents: &[0u8; 16],
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("readback"),
            size: 64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let consts = format!(
            "const H: u32 = {}u; const HEADS: u32 = {}u; const KVH: u32 = {}u; const D: u32 = {}u; const CTX: u32 = {ctx}u; const EPS: f32 = {:e}; const V: u32 = {}u;",
            sh.hidden, sh.heads, sh.kv_heads, sh.head_dim, sh.eps, sh.vocab
        );
        let gemv_src = include_str!("wgsl/gemv.wgsl");
        let gemv_bgl = || layout(&device, &[true, true, true, true, true, false], None);
        let lanes = lanes();
        let gemv = |k: usize, rows: usize, mode: u32, norm: u32, pre: f32| {
            let shared = (k <= 2048) as u32;
            if norm == 1 && shared == 0 {
                unreachable!("a normed GEMV keeps its input in workgroup memory");
            }
            format!(
                "const K: u32 = {k}u; const ROWS: u32 = {rows}u; const MODE: u32 = {mode}u; const NORM: u32 = {norm}u; const PRE: f32 = {pre:?}; const EPS: f32 = {:e}; const LANES: u32 = {lanes}u; const SHARED: u32 = {shared}u;",
                sh.eps
            )
        };
        let rpw = 256 / lanes;
        let (hs, f, nq) = (
            sh.hidden,
            sh.ffn,
            sh.heads * sh.head_dim + 2 * sh.kv_heads * sh.head_dim,
        );
        // Kernel indices, in this order.
        const G_IN: usize = 0;
        const G_ADD: usize = 1;
        const G_QKV: usize = 2;
        const G_GU: usize = 3;
        const G_DOWN: usize = 4;
        const G_HEAD: usize = 5;
        const EMBED: usize = 6;
        const CONV: usize = 7;
        const ROPE: usize = 8;
        const ATTEND: usize = 9;
        const NORM: usize = 10;
        const SAMPLE: usize = 11;
        const ADVANCE: usize = 12;
        let kernels = vec![
            kernel(
                &device,
                "gemv in",
                &gemv(hs, 3 * hs, 0, 1, 1.0),
                gemv_src,
                "main",
                gemv_bgl(),
            )
            .await,
            kernel(
                &device,
                "gemv add",
                &gemv(hs, hs, 1, 0, 1.0),
                gemv_src,
                "main",
                gemv_bgl(),
            )
            .await,
            kernel(
                &device,
                "gemv qkv",
                &gemv(hs, nq, 0, 1, 1.0),
                gemv_src,
                "main",
                gemv_bgl(),
            )
            .await,
            kernel(
                &device,
                "gemv gate-up",
                &gemv(hs, f, 2, 1, 1.0),
                gemv_src,
                "main",
                gemv_bgl(),
            )
            .await,
            kernel(
                &device,
                "gemv down",
                &gemv(f, hs, 1, 0, 1.0),
                gemv_src,
                "main",
                gemv_bgl(),
            )
            .await,
            kernel(
                &device,
                "gemv head",
                &gemv(hs, sh.vocab, 0, 0, 1.0),
                gemv_src,
                "main",
                gemv_bgl(),
            )
            .await,
            kernel(
                &device,
                "embed",
                &consts,
                include_str!("wgsl/llm.wgsl"),
                "embed",
                layout(&device, &[false, true, true, true, true, false], None),
            )
            .await,
            kernel(
                &device,
                "conv",
                &consts,
                include_str!("wgsl/conv.wgsl"),
                "main",
                layout(&device, &[true, true, false, false], None),
            )
            .await,
            kernel(
                &device,
                "rope",
                &consts,
                include_str!("wgsl/attn.wgsl"),
                "rope",
                layout(
                    &device,
                    &[true, true, true, true, true, true, false, false],
                    None,
                ),
            )
            .await,
            kernel(
                &device,
                "attend",
                &consts,
                include_str!("wgsl/attend.wgsl"),
                "main",
                layout(&device, &[true, true, true, false, false], None),
            )
            .await,
            kernel(
                &device,
                "norm",
                &consts,
                include_str!("wgsl/norm.wgsl"),
                "main",
                layout(&device, &[true, true, false], None),
            )
            .await,
            kernel(
                &device,
                "sample",
                &consts,
                include_str!("wgsl/sample.wgsl"),
                "sample",
                layout(&device, &[false, false, false], Some(3)),
            )
            .await,
            kernel(
                &device,
                "advance",
                &consts,
                include_str!("wgsl/sample.wgsl"),
                "advance",
                layout(&device, &[false], None),
            )
            .await,
        ];
        let w = |n: &str| weights.get(n).ok_or_else(|| format!("pack: no {n}"));
        let op = |k: usize, bufs: &[&wgpu::Buffer], count: usize| Op {
            kernel: k,
            group: bind(&device, &kernels[k], bufs),
            count: count as u32,
        };
        let mut body = vec![op(
            EMBED,
            &[
                &state,
                &prompt,
                w("embed.q")?,
                w("embed.s")?,
                w("embed.z")?,
                &hb,
            ],
            hs / 256,
        )];
        let (mut ci, mut ai) = (0u64, 0usize);
        for (l, &attn) in sh.layers.iter().enumerate() {
            let m = |s: &str| -> Result<[&wgpu::Buffer; 3], String> {
                Ok([
                    w(&format!("L{l}.{s}.q"))?,
                    w(&format!("L{l}.{s}.s"))?,
                    w(&format!("L{l}.{s}.z"))?,
                ])
            };
            let norm_op = w(&format!("L{l}.norm_op"))?;
            if attn {
                let [q, s, z] = m("qkv")?;
                body.push(op(G_QKV, &[&hb, norm_op, q, s, z, &t], nq / rpw));
                let rope_bufs = [
                    &state,
                    &t,
                    w(&format!("L{l}.qn"))?,
                    w(&format!("L{l}.kn"))?,
                    w("cos")?,
                    w("sin")?,
                    &a,
                    &kv[ai],
                ];
                body.push(op(ROPE, &rope_bufs, sh.heads + sh.kv_heads));
                body.push(op(ATTEND, &[&state, &a, &kv[ai], &sc, &t], sh.heads));
                let [q, s, z] = m("o")?;
                body.push(op(G_ADD, &[&t, norm_op, q, s, z, &hb], hs / rpw));
                ai += 1;
            } else {
                let [q, s, z] = m("in")?;
                body.push(op(G_IN, &[&hb, norm_op, q, s, z, &t], 3 * hs / rpw));
                let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &kernels[CONV].layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: t.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: w(&format!("L{l}.conv"))?.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                buffer: &conv,
                                offset: ci * CONV_LAYER,
                                size: wgpu::BufferSize::new(CONV_LAYER),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: a.as_entire_binding(),
                        },
                    ],
                });
                body.push(Op {
                    kernel: CONV,
                    group,
                    count: (hs / 256) as u32,
                });
                let [q, s, z] = m("out")?;
                body.push(op(G_ADD, &[&a, norm_op, q, s, z, &hb], hs / rpw));
                ci += 1;
            }
            let [q, s, z] = m("gu")?;
            body.push(op(
                G_GU,
                &[&hb, w(&format!("L{l}.norm_ffn"))?, q, s, z, &a],
                f / rpw,
            ));
            let [q, s, z] = m("down")?;
            body.push(op(G_DOWN, &[&a, norm_op, q, s, z, &hb], hs / rpw));
        }
        let head = vec![
            op(NORM, &[&hb, w("final_norm")?, &t], 1),
            op(
                G_HEAD,
                &[
                    &t,
                    w("final_norm")?,
                    w("embed.q")?,
                    w("embed.s")?,
                    w("embed.z")?,
                    &logits,
                ],
                sh.vocab / rpw,
            ),
            Op {
                kernel: SAMPLE,
                group: device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &kernels[SAMPLE].layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: state.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: logits.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: ids.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: params.as_entire_binding(),
                        },
                    ],
                }),
                count: 1,
            },
        ];
        let advance = op(ADVANCE, &[&state], 1);
        Ok(GpuLlm {
            device,
            queue,
            shape: sh,
            ctx,
            weights,
            kernels,
            state,
            prompt,
            ids,
            params,
            conv,
            saved,
            readback,
            body,
            advance,
            head,
            gpu_bytes,
            chain: CHAIN,
            prefixes: vec![],
        })
    }

    /// Waits until the queue's work so far is done (a readback queued after it).
    pub async fn flush(&self) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.state, 0, &self.readback, 0, Some(4));
        self.queue.submit([enc.finish()]);
        read_back(&self.device, &self.readback, 4).await;
    }

    /// Dispatches a prompt step and a decode step take.
    pub fn dispatches(&self) -> (usize, usize) {
        (self.body.len() + 1, self.body.len() + self.head.len())
    }

    /// Each dispatch of a decode step run `reps` times alone: (kernel label, workgroups, ms a dispatch). Natively
    /// (the device waits); the kernel work ML-01b starts from.
    pub fn profile(&self, reps: usize, now: &dyn Fn() -> f64) -> Vec<(String, u32, f64)> {
        let names = [
            "gemv in",
            "gemv add",
            "gemv qkv",
            "gemv gate-up",
            "gemv down",
            "gemv head",
            "embed",
            "conv",
            "rope",
            "attend",
            "norm",
            "sample",
            "advance",
        ];
        let mut out = vec![];
        for o in self.body.iter().chain(&self.head) {
            let mut enc = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.kernels[o.kernel].pipeline);
                pass.set_bind_group(0, &o.group, &[]);
                for _ in 0..reps {
                    pass.dispatch_workgroups(o.count, 1, 1);
                }
            }
            self.queue.submit([enc.finish()]);
            let _ = self.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            let t = now();
            let mut enc = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.kernels[o.kernel].pipeline);
                pass.set_bind_group(0, &o.group, &[]);
                for _ in 0..reps {
                    pass.dispatch_workgroups(o.count, 1, 1);
                }
            }
            self.queue.submit([enc.finish()]);
            let _ = self.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
            out.push((
                names[o.kernel].to_string(),
                o.count,
                (now() - t) / reps as f64,
            ));
        }
        out
    }

    /// Writes `bytes` at `offset` into the tensor's buffer (a multiple of 4 long, or the tensor's end).
    pub fn upload(&self, name: &str, offset: u64, bytes: &[u8]) {
        if let Some(b) = self.weights.get(name) {
            if bytes.len().is_multiple_of(4) {
                self.queue.write_buffer(b, offset, bytes);
            } else {
                let mut padded = bytes.to_vec();
                padded.resize(bytes.len().next_multiple_of(4), 0);
                self.queue.write_buffer(b, offset, &padded);
            }
        }
    }

    fn record(&self, steps: usize, decode: bool) -> wgpu::CommandEncoder {
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for _ in 0..steps {
                let tail: &[Op] = if decode {
                    &self.head
                } else {
                    std::slice::from_ref(&self.advance)
                };
                for o in self.body.iter().chain(tail) {
                    pass.set_pipeline(&self.kernels[o.kernel].pipeline);
                    pass.set_bind_group(0, &o.group, &[]);
                    pass.dispatch_workgroups(o.count, 1, 1);
                }
            }
        }
        enc
    }

    /// Writes a reply to the prompt `parts` (token ids; the state after every part but the last is kept, and a call
    /// that starts with the same parts reads only what differs). `stop(ids)`: the reply's length if it ends within
    /// these ids (checked after each chain). `now`: a clock in ms.
    pub async fn generate(
        &mut self,
        parts: &[Vec<u32>],
        p: Params,
        stop: &dyn Fn(&[u32]) -> Option<usize>,
        now: &dyn Fn() -> f64,
    ) -> Result<Reply, String> {
        let t0 = now();
        let all: Vec<u32> = parts.concat();
        if all.len() + p.max_tokens > self.ctx || all.is_empty() {
            return Err(format!(
                "spike: {} prompt tokens and {} to write, the cache holds {}",
                all.len(),
                p.max_tokens,
                self.ctx
            ));
        }
        // The deepest kept part this prompt starts with (the kept parts are one chain: each starts with the last).
        let mut from = 0;
        let mut slot = None;
        for (i, (ids, _)) in self.prefixes.iter().enumerate().rev() {
            if all.len() > ids.len() && all[..ids.len()] == ids[..] {
                from = ids.len();
                slot = Some(i);
                break;
            }
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        if let Some(i) = slot {
            enc.copy_buffer_to_buffer(&self.saved[self.prefixes[i].1], 0, &self.conv, 0, None);
            self.prefixes.truncate(i + 1);
        } else {
            enc.clear_buffer(&self.conv, 0, None);
            self.prefixes.clear();
        }
        self.queue.submit([enc.finish()]);
        let mut prompt = vec![0u32; self.ctx];
        prompt[..all.len()].copy_from_slice(&all);
        self.queue.write_buffer(&self.prompt, 0, as_bytes(&prompt));
        self.queue.write_buffer(
            &self.state,
            0,
            as_bytes(&[from as u32, 0, all.len() as u32, 0, p.seed, 0, 0, 0]),
        );
        let mut pr = [0u8; 16];
        pr[..4].copy_from_slice(&p.temperature.to_le_bytes());
        pr[4..8].copy_from_slice(&p.top_p.to_le_bytes());
        pr[8..12].copy_from_slice(&p.penalty.to_le_bytes());
        pr[12..].copy_from_slice(&p.top_k.to_le_bytes());
        self.queue.write_buffer(&self.params, 0, &pr);
        // The prompt, all but its last token, in chains; the state kept at the end of each kept part.
        let mut at = from;
        let mut ends: Vec<usize> = parts
            .iter()
            .scan(0, |n, x| {
                *n += x.len();
                Some(*n)
            })
            .collect();
        ends.pop();
        while at < all.len() - 1 {
            let next_end = ends
                .iter()
                .copied()
                .find(|&e| e > at)
                .unwrap_or(all.len() - 1)
                .min(all.len() - 1);
            let n = (next_end - at).min(PREFILL_CHAIN);
            let mut enc = self.record(n, false);
            at += n;
            if ends.contains(&at) && self.prefixes.len() < self.saved.len() {
                let s = self.prefixes.len();
                enc.copy_buffer_to_buffer(&self.conv, 0, &self.saved[s], 0, None);
                self.prefixes.push((all[..at].to_vec(), s));
            }
            self.queue.submit([enc.finish()]);
        }
        let mut reply = Reply {
            prompt_tokens: all.len(),
            cached_tokens: from,
            stop: "length",
            ..Default::default()
        };
        let mut t1 = now();
        let mut first_chain = 0;
        let mut first_wait = true;
        let mut done = false;
        let mut first = true;
        while !done {
            let chain = self.chain as u64;
            let mut enc = self.record(self.chain, true);
            let have = reply.ids.len() as u64;
            enc.copy_buffer_to_buffer(&self.ids, have * 4, &self.readback, 0, Some(chain * 4));
            self.queue.submit([enc.finish()]);
            let w0 = now();
            let bytes = read_back(&self.device, &self.readback, chain * 4).await;
            if first {
                // Until the first ids are back: the prompt and the first chain (its tokens are not counted in the
                // decode speed, which runs from here).
                reply.prefill_ms = now() - t0;
                t1 = now();
                first = false;
                first_chain = self.chain;
            }
            if !first_wait {
                reply.wait_ms += now() - w0;
            }
            first_wait = false;
            reply.submits += 1;
            if bytes.len() < self.chain * 4 {
                return Err("spike: readback failed".into());
            }
            let before = reply.ids.len();
            reply.ids.extend(
                bytes
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|c| u32::from_le_bytes(*c)),
            );
            if let Some(keep) = stop(&reply.ids) {
                reply.wasted = reply.ids.len() - keep;
                reply.ids.truncate(keep);
                reply.stop = "stop";
                done = true;
            } else if reply.ids.len() >= p.max_tokens {
                reply.wasted = reply.ids.len() - p.max_tokens;
                reply.ids.truncate(p.max_tokens);
                done = true;
            }
            let _ = before;
        }
        reply.decode_ms = now() - t1;
        reply.decode_tokens = (reply.ids.len() + reply.wasted).saturating_sub(first_chain);
        Ok(reply)
    }
}

pub fn as_bytes(v: &[u32]) -> &[u8] {
    // SAFETY: u32 to bytes, same memory, length times 4.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 4) }
}
