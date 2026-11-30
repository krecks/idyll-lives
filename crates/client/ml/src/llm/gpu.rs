//! LFM2.5's decode on wgpu: one buffer a tensor (written as the pack streams in), every bind group made at load,
//! a token as ~90 dispatches in one compute pass, and tokens chained on the GPU: the sampler writes the id where the
//! next step's embed reads it and moves the position on, so `CHAIN` steps go in one submit and their ids come back
//! in one readback.

use super::prefill::{Bufs, Prefill, TP};
use crate::spike::cpu::Shape;
use crate::spike::pack::Header;
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};
use wgpu::util::DeviceExt;

/// Decode steps a submit (RUST-PLAN.md 5: 8 ids come back at once; at most 7 written past a stop).
pub const CHAIN: usize = 8;
/// Prompt tokens a submit (at most; a kept prefix's end ends one too).
pub const PREFILL_CHAIN: usize = 64;

/// How the sampler picks (`GenParams` as the GPU reads it) and `generate.ts`'s rules it keeps on the GPU.
#[derive(Clone, Debug, Default)]
pub struct Sample {
    pub temperature: f32,
    pub top_k: u32,
    pub top_p: f32,
    pub penalty: f32,
    pub seed: u32,
    /// Sentences of plain speech asked for (0: any text).
    pub sentences: u32,
    /// Tokens the reply may not start with (at most `MAX_BARS`).
    pub bars: Vec<u32>,
}

/// `avoidStart` tokens a reply may have.
pub const MAX_BARS: usize = 48;

/// The run's state (`llm.wgsl`): 64 words, then a bit a token for those written (`SEEN`), a bit a token for the
/// barred starts (`BARS`), each output-layer workgroup's likeliest logit and its id (`PART`), and the prompt's plan
/// (`PLAN`: each prefill dispatch's token count).
const STATE: usize = 64;

fn state_words(vocab: usize, rpw: usize, ctx: usize) -> usize {
    STATE + 2 * vocab.div_ceil(32) + 2 * vocab / rpw + ctx + 1
}

fn state_consts(vocab: usize, rpw: usize) -> String {
    let bits = vocab.div_ceil(32);
    format!(
        "const SEEN: u32 = {STATE}u; const BARS: u32 = {}u; const PART: u32 = {}u; const NG: u32 = {}u; const PLAN: u32 = {}u;",
        STATE + bits,
        STATE + 2 * bits,
        vocab / rpw,
        plan_at(vocab, rpw)
    )
}

/// Where the prompt's plan starts in the state: each prefill dispatch's token count.
fn plan_at(vocab: usize, rpw: usize) -> usize {
    STATE + 2 * vocab.div_ceil(32) + 2 * vocab / rpw
}

/// A chain's tokens, and the step (from the reply's start) whose logits were not all numbers, if any.
#[derive(Clone, Debug, Default)]
pub struct Chain {
    pub ids: Vec<u32>,
    pub non_finite_at: Option<usize>,
}

/// A prefix `read_prompt` keeps: where it ends, its key, the key of the prefix it extends and where that ends.
#[derive(Clone, Debug)]
pub struct Keep {
    pub end: usize,
    pub key: String,
    pub parent: Option<(String, usize)>,
}

/// A kept prompt prefix (`generate.ts`'s `PrefixCache` entry): its tokens, the conv state after them, and the KV
/// rows from where its parent prefix ends (all of them without a parent).
struct Entry {
    key: String,
    parent: Option<String>,
    ids: Vec<u32>,
    base: usize,
    conv: wgpu::Buffer,
    kv: Option<wgpu::Buffer>,
}

pub(super) fn storage(device: &wgpu::Device, label: &str, size: u64) -> wgpu::Buffer {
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
pub(super) fn layout(
    device: &wgpu::Device,
    ro: &[bool],
    uniform: Option<u32>,
) -> wgpu::BindGroupLayout {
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
    /// The KV cache, a buffer an attention layer.
    kv: Vec<wgpu::Buffer>,
    rules: wgpu::Buffer,
    subs: wgpu::Buffer,
    readback: wgpu::Buffer,
    /// A prompt step's dispatches, and the extra ones of a decode step.
    body: Vec<Op>,
    prefill: Prefill,
    head: Vec<Op>,
    /// Decode steps a submit (`CHAIN`; at most 16).
    pub chain: usize,
    /// Bytes the model's buffers hold (weights, cache, scratch).
    pub gpu_bytes: u64,
    /// Kept prefixes, least recently used first; at most `max_prefixes`.
    prefixes: Vec<Entry>,
    pub max_prefixes: usize,
    /// Tokens whose KV rows are in the cache now (positions 0..live.len()).
    live: Vec<u32>,
    /// The prompt being read and the reply's tokens read back so far.
    prompt_ids: Vec<u32>,
    written: usize,
}

pub(super) const CONV_LAYER: u64 = 8192;

/// The limits the spike asks for: the defaults, with the adapter's storage buffers a stage (the voice GEMM binds 9).
pub fn limits(adapter: &wgpu::Adapter) -> wgpu::Limits {
    let a = adapter.limits();
    wgpu::Limits {
        max_storage_buffers_per_shader_stage: a.max_storage_buffers_per_shader_stage.min(10),
        ..Default::default()
    }
}

/// Lanes a row in the GEMV (`ML_LANES` natively, to try others).
pub(super) fn lanes() -> usize {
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
        if sh.hidden as u64 * 2 * 4 > CONV_LAYER
            || ctx > sh.positions
            || !sh.vocab.is_multiple_of(256 / lanes())
        {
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
        let rpw = 256 / lanes();
        let words = state_words(sh.vocab, rpw, ctx);
        let state = buf("state", words as u64 * 4);
        let prompt = buf("prompt", ctx as u64 * 4);
        let ids = buf("ids", ctx as u64 * 4);
        let nconv = sh.layers.iter().filter(|&&a| !a).count() as u64;
        let conv = buf("conv", nconv * CONV_LAYER);
        let rules = buf("rules", sh.vocab as u64 * 4);
        let subs = buf("subs", sh.vocab as u64 * 4);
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
            size: 128,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let consts = format!(
            "const H: u32 = {}u; const HEADS: u32 = {}u; const KVH: u32 = {}u; const D: u32 = {}u; const CTX: u32 = {ctx}u; const EPS: f32 = {:e}; const V: u32 = {}u; {}",
            sh.hidden,
            sh.heads,
            sh.kv_heads,
            sh.head_dim,
            sh.eps,
            sh.vocab,
            state_consts(sh.vocab, rpw)
        );
        let gemv_src = format!(
            "{}\nfn head_out(lid: u32, g: u32, r: u32, lane: u32, a: f32) {{}}",
            include_str!("wgsl/gemv.wgsl")
        );
        let gemv_src = gemv_src.as_str();
        let head_src = format!(
            "{}\n{}",
            include_str!("wgsl/gemv.wgsl"),
            include_str!("wgsl/head.wgsl")
        );
        let gemv_bgl = || layout(&device, &[true, true, true, true, true, false], None);
        let lanes = lanes();
        let gemv = |k: usize, rows: usize, mode: u32, norm: u32, pre: f32| {
            let shared = (k <= 2048) as u32;
            if norm == 1 && shared == 0 {
                unreachable!("a normed GEMV keeps its input in workgroup memory");
            }
            format!(
                "const K: u32 = {k}u; const ROWS: u32 = {rows}u; const MODE: u32 = {mode}u; const NORM: u32 = {norm}u; const PRE: f32 = {pre:?}; const EPS: f32 = {:e}; const LANES: u32 = {lanes}u; const SHARED: u32 = {shared}u; {}",
                sh.eps,
                state_consts(sh.vocab, 256 / lanes)
            )
        };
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
        const SAMPLE: usize = 10;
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
                &gemv(hs, sh.vocab, 3, 1, 2.0),
                &head_src,
                "main",
                layout(
                    &device,
                    &[true, true, true, true, true, false, false, true],
                    None,
                ),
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
                "sample",
                &consts,
                include_str!("wgsl/sample.wgsl"),
                "sample",
                layout(&device, &[false, false, false, true, true], Some(5)),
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
        // The last norm in the output layer (the export's reads the residual added to itself: PRE 2).
        let head = vec![
            op(
                G_HEAD,
                &[
                    &hb,
                    w("final_norm")?,
                    w("embed.q")?,
                    w("embed.s")?,
                    w("embed.z")?,
                    &logits,
                    &state,
                    &subs,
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
                            resource: rules.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: subs.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: params.as_entire_binding(),
                        },
                    ],
                }),
                count: 1,
            },
        ];
        let prefill = Prefill::new(
            &device,
            &sh,
            &consts,
            &weights,
            Bufs {
                state: &state,
                prompt: &prompt,
                conv: &conv,
                kv: &kv,
                ctx,
            },
        )
        .await?;
        gpu_bytes += prefill.gpu_bytes;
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
            kv,
            rules,
            subs,
            readback,
            body,
            prefill,
            head,
            gpu_bytes,
            chain: CHAIN,
            prefixes: vec![],
            max_prefixes: 8,
            live: vec![],
            prompt_ids: vec![],
            written: 0,
        })
    }

    /// Waits until the queue's work so far is done (a readback queued after it).
    pub async fn flush(&self) {
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.state, 0, &self.readback, 0, Some(4));
        self.queue.submit([enc.finish()]);
        read_back(&self.device, &self.readback, 4).await;
    }

    /// Dispatches a prompt chunk (`TP` tokens) and a decode step take.
    pub fn dispatches(&self) -> (usize, usize) {
        (self.prefill.dispatches(), self.body.len() + self.head.len())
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
            "sample",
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

    /// The prompt chunk's dispatches alone (`Prefill::profile`): (kernel index, ms).
    pub fn profile_prefill(&self, reps: usize, now: &dyn Fn() -> f64) -> Vec<(usize, f64)> {
        self.prefill.profile(&self.device, &self.queue, reps, now)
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

    fn record(&self, steps: usize) -> wgpu::CommandEncoder {
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for _ in 0..steps {
                for o in self.body.iter().chain(&self.head) {
                    pass.set_pipeline(&self.kernels[o.kernel].pipeline);
                    pass.set_bind_group(0, &o.group, &[]);
                    pass.dispatch_workgroups(o.count, 1, 1);
                }
            }
        }
        enc
    }

    /// The sampler's rule tables, one u32 a token each: `rules` the sentence automaton's transitions (a byte per
    /// start state: finished sentences << 2 | the state after), `subs` PLAIN, BARRED or the plain token instead.
    pub fn set_rules(&self, rules: &[u32], subs: &[u32]) {
        self.queue.write_buffer(&self.rules, 0, as_bytes(rules));
        self.queue.write_buffer(&self.subs, 0, as_bytes(subs));
    }

    /// Bytes the kept prefixes hold (conv states and KV rows).
    pub fn cache_bytes(&self) -> u64 {
        self.prefixes
            .iter()
            .map(|e| e.conv.size() + e.kv.as_ref().map_or(0, |b| b.size()))
            .sum()
    }

    pub fn cached_keys(&self) -> usize {
        self.prefixes.len()
    }

    fn find(&self, key: &str) -> Option<usize> {
        self.prefixes.iter().position(|e| e.key == key)
    }

    /// Bytes of a KV row range in one layer's cache: (offset, size) for keys or values (`t`) of a head.
    fn rows(&self, t: u64, head: u64, from: usize, n: usize) -> (u64, u64) {
        let (ctx, d) = (self.ctx as u64, self.shape.head_dim as u64);
        (
            ((t * self.shape.kv_heads as u64 + head) * ctx + from as u64) * d * 4,
            n as u64 * d * 4,
        )
    }

    /// Copies the KV rows `from..from + n` of every attention layer into `stash` (`to_stash`) or back.
    fn copy_rows(
        &self,
        enc: &mut wgpu::CommandEncoder,
        stash: &wgpu::Buffer,
        from: usize,
        n: usize,
        to_stash: bool,
    ) {
        let mut at = 0;
        for layer in &self.kv {
            for t in 0..2 {
                for head in 0..self.shape.kv_heads as u64 {
                    let (o, size) = self.rows(t, head, from, n);
                    if to_stash {
                        enc.copy_buffer_to_buffer(layer, o, stash, at, Some(size));
                    } else {
                        enc.copy_buffer_to_buffer(stash, at, layer, o, Some(size));
                    }
                    at += size;
                }
            }
        }
    }

    /// The state after the prefix `key` back in place (its KV rows and those of the prefixes it extends, unless
    /// they are there already, and its conv state); its length, or None if it is not kept (or a prefix it extends
    /// has gone). A hit is used again: it and the prefixes it extends become the most recent.
    pub fn cached(&mut self, key: &str) -> Option<usize> {
        let i = self.find(key)?;
        let mut chain = vec![];
        let mut at = Some(i);
        while let Some(k) = at {
            let e = &self.prefixes[k];
            if self.live.starts_with(&e.ids) {
                break;
            }
            chain.push(k);
            if e.base == 0 {
                break;
            }
            let Some(p) = e.parent.as_deref().and_then(|p| self.find(p)) else {
                // What it extends was dropped: it cannot be read back alone.
                self.prefixes.remove(i);
                return None;
            };
            at = Some(p);
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        for &k in chain.iter().rev() {
            let e = &self.prefixes[k];
            if let Some(kv) = &e.kv {
                self.copy_rows(&mut enc, kv, e.base, e.ids.len() - e.base, false);
            }
        }
        enc.copy_buffer_to_buffer(&self.prefixes[i].conv, 0, &self.conv, 0, None);
        self.queue.submit([enc.finish()]);
        let len = self.prefixes[i].ids.len();
        self.live = self.prefixes[i].ids.clone();
        // Most recent: the hit, then what it extends (so a prefix goes before those that extend it).
        let mut order = vec![i];
        let mut p = self.prefixes[i].parent.clone();
        while let Some(k) = p.as_deref().and_then(|p| self.find(p)) {
            order.push(k);
            p = self.prefixes[k].parent.clone();
        }
        let mut moved: Vec<Option<Entry>> = std::mem::take(&mut self.prefixes)
            .into_iter()
            .map(Some)
            .collect();
        let picked: Vec<Entry> = order.iter().map(|&k| moved[k].take().unwrap()).collect();
        self.prefixes = moved.into_iter().flatten().chain(picked).collect();
        Some(len)
    }

    /// Starts a reply to `prompt`, whose first `from` tokens are in place (`cached`; 0: nothing, the conv state
    /// cleared). The sampler's parameters and rules go with it.
    pub fn begin(&mut self, prompt: &[u32], from: usize, s: &Sample) -> Result<(), String> {
        if prompt.is_empty()
            || prompt.len() > self.ctx
            || from >= prompt.len()
            || s.bars.len() > MAX_BARS
        {
            return Err(format!(
                "a prompt of {} tokens ({from} read, {} barred starts): the cache holds {}",
                prompt.len(),
                s.bars.len(),
                self.ctx
            ));
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        if from == 0 {
            enc.clear_buffer(&self.conv, 0, None);
        }
        self.queue.submit([enc.finish()]);
        self.live.truncate(from);
        let mut ids = vec![0u32; self.ctx];
        ids[..prompt.len()].copy_from_slice(prompt);
        self.queue.write_buffer(&self.prompt, 0, as_bytes(&ids));
        // The state up to the workgroups' likeliest: the run, nothing written yet, the barred starts' bits.
        let v = self.shape.vocab;
        let mut st = vec![0u32; STATE + 2 * v.div_ceil(32)];
        st[0] = from as u32;
        st[2] = prompt.len() as u32;
        st[4] = s.seed;
        st[6] = s.sentences;
        st[9] = s.penalty.to_bits();
        for &b in &s.bars {
            if (b as usize) < v {
                st[STATE + v.div_ceil(32) + b as usize / 32] |= 1 << (b % 32);
            }
        }
        self.queue.write_buffer(&self.state, 0, as_bytes(&st));
        let mut pr = [0u8; 16];
        pr[..4].copy_from_slice(&s.temperature.to_le_bytes());
        pr[4..8].copy_from_slice(&s.top_p.to_le_bytes());
        pr[12..].copy_from_slice(&s.top_k.to_le_bytes());
        self.queue.write_buffer(&self.params, 0, &pr);
        self.prompt_ids = prompt.to_vec();
        self.written = 0;
        Ok(())
    }

    /// Reads the prompt from where `begin` left it to its last token (that one is the first written step's), `TP`
    /// tokens a dispatch, up to `PREFILL_CHAIN` a submit; keeps the state at each `keep` end (in order).
    pub fn read_prompt(&mut self, keep: &[Keep]) {
        let all = self.prompt_ids.clone();
        let last = all.len() - 1;
        // The plan: chunks of at most TP tokens, none across a kept end.
        let mut chunks = vec![];
        let mut at = self.live.len();
        while at < last {
            let end = keep
                .iter()
                .map(|k| k.end)
                .find(|&e| e > at)
                .unwrap_or(last)
                .min(last);
            let n = (end - at).min(TP);
            chunks.push((at, n));
            at += n;
        }
        if chunks.is_empty() {
            return;
        }
        let rpw = 256 / super::gpu::lanes();
        let mut plan: Vec<u32> = chunks.iter().map(|c| c.1 as u32).collect();
        plan.push(0);
        self.queue
            .write_buffer(&self.state, 44, as_bytes(&[0, plan[0]]));
        self.queue.write_buffer(
            &self.state,
            plan_at(self.shape.vocab, rpw) as u64 * 4,
            as_bytes(&plan),
        );
        let mut i = 0;
        while i < chunks.len() {
            // A submit: chunks up to PREFILL_CHAIN tokens, or to a kept end.
            let mut j = i;
            let mut tokens = 0;
            while j < chunks.len() && (j == i || tokens + chunks[j].1 <= PREFILL_CHAIN) {
                tokens += chunks[j].1;
                j += 1;
                if keep
                    .iter()
                    .any(|k| k.end == chunks[j - 1].0 + chunks[j - 1].1)
                {
                    break;
                }
            }
            let mut enc = self.device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                self.prefill.record(&mut pass, j - i);
            }
            let end = chunks[j - 1].0 + chunks[j - 1].1;
            if let Some(k) = keep.iter().find(|k| k.end == end) {
                let from = k.parent.as_ref().map_or(0, |p| p.1);
                let conv = storage(&self.device, "prefix conv", self.conv.size());
                enc.copy_buffer_to_buffer(&self.conv, 0, &conv, 0, None);
                let rows = end - from;
                let kv = (rows > 0).then(|| {
                    let b = storage(
                        &self.device,
                        "prefix kv",
                        self.rows(0, 0, 0, rows).1
                            * 2
                            * self.shape.kv_heads as u64
                            * self.kv.len() as u64,
                    );
                    self.copy_rows(&mut enc, &b, from, rows, true);
                    b
                });
                if let Some(old) = self.find(&k.key) {
                    self.prefixes.remove(old);
                }
                self.prefixes.push(Entry {
                    key: k.key.clone(),
                    parent: k.parent.as_ref().map(|p| p.0.clone()),
                    ids: all[..end].to_vec(),
                    base: from,
                    conv,
                    kv,
                });
                while self.prefixes.len() > self.max_prefixes {
                    self.prefixes.remove(0);
                }
            }
            self.queue.submit([enc.finish()]);
            i = j;
        }
        self.live = all[..last].to_vec();
    }

    /// The next `chain` written tokens (one submit, one readback).
    pub async fn chain(&mut self) -> Result<Chain, String> {
        let n = self.chain;
        if self.written + n > self.ctx {
            return Err("past the cache's positions".into());
        }
        let mut enc = self.record(n);
        enc.copy_buffer_to_buffer(
            &self.ids,
            self.written as u64 * 4,
            &self.readback,
            0,
            Some(n as u64 * 4),
        );
        // st[3] (tokens written) and st[5] (the first odd logit) after the ids.
        enc.copy_buffer_to_buffer(&self.state, 12, &self.readback, 64, Some(12));
        self.queue.submit([enc.finish()]);
        let bytes = read_back(&self.device, &self.readback, 76).await;
        if bytes.len() < 76 {
            return Err("readback failed".into());
        }
        let word = |i: usize| u32::from_le_bytes(bytes[i * 4..i * 4 + 4].try_into().unwrap());
        // A command buffer the GPU dropped (seen once natively while other processes loaded the GPU) leaves the
        // last chain's ids in the readback: refused, not written as text.
        if word(16) as usize != self.written + n {
            return Err(format!(
                "the GPU wrote {} tokens where {} were asked for: its work was lost",
                word(16),
                self.written + n
            ));
        }
        self.written += n;
        self.live = self.prompt_ids.clone();
        let odd = word(18);
        Ok(Chain {
            ids: (0..n).map(word).collect(),
            non_finite_at: (odd > 0).then(|| odd as usize - 1),
        })
    }
}

pub fn as_bytes(v: &[u32]) -> &[u8] {
    // SAFETY: u32 to bytes, same memory, length times 4.
    unsafe { std::slice::from_raw_parts(v.as_ptr() as *const u8, v.len() * 4) }
}
