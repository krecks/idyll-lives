//! The prompt read `TP` tokens a dispatch (`wgsl/prefill/*`): each weight read once for all of them where a decode
//! step reads it for one, with the same sums in the same order as a decode step's kernels, so the state it leaves
//! is the one a step at a time leaves (the checks' ids and lines do not move). A dispatch's real token count comes
//! from the state's plan (st[12], moved on by `advance`); the rest of the `TP` are worked out and only their state
//! writes skipped.

use super::gpu::{CONV_LAYER, Kernel, bind, kernel, lanes, layout, storage};
use crate::spike::cpu::Shape;
use std::collections::HashMap;

/// Prompt tokens a dispatch.
pub const TP: usize = 16;

struct Op {
    kernel: usize,
    group: wgpu::BindGroup,
    x: u32,
    y: u32,
}

pub(super) struct Prefill {
    kernels: Vec<Kernel>,
    ops: Vec<Op>,
    advance: Op,
    pub gpu_bytes: u64,
}

pub(super) struct Bufs<'a> {
    pub state: &'a wgpu::Buffer,
    pub prompt: &'a wgpu::Buffer,
    pub conv: &'a wgpu::Buffer,
    pub kv: &'a [wgpu::Buffer],
    pub ctx: usize,
}

impl Prefill {
    /// `consts`: the decode kernels' (H, HEADS, KVH, D, CTX, EPS, V and the state's offsets).
    pub async fn new(
        device: &wgpu::Device,
        sh: &Shape,
        consts: &str,
        weights: &HashMap<String, wgpu::Buffer>,
        b: Bufs<'_>,
    ) -> Result<Prefill, String> {
        let (hs, f) = (sh.hidden, sh.ffn);
        let nq = (sh.heads + 2 * sh.kv_heads) * sh.head_dim;
        let mut gpu_bytes = 0;
        let mut buf = |label: &str, floats: usize| {
            gpu_bytes += floats as u64 * 4;
            storage(device, label, floats as u64 * 4)
        };
        let h = buf("prefill h", TP * hs);
        let xn = buf("prefill x", TP * hs);
        let xf = buf("prefill x (ffn)", TP * f);
        let bs = buf("prefill sums", TP * f / 32);
        let t = buf("prefill t", TP * nq.max(3 * hs));
        let a = buf("prefill a", TP * hs);
        let fb = buf("prefill f", TP * f);
        let q = buf("prefill q", TP * sh.heads * sh.head_dim);
        let sc = buf("prefill scores", TP * sh.heads * b.ctx);
        let lanes = lanes();
        let rpw = 256 / lanes;
        let tpc = format!("const TP: u32 = {TP}u;");
        let gemm = |k: usize, rows: usize, mode: u32| {
            format!(
                "const K: u32 = {k}u; const ROWS: u32 = {rows}u; const MODE: u32 = {mode}u; const LANES: u32 = {lanes}u; {tpc}"
            )
        };
        let prep = |k: usize, norm: u32| {
            format!(
                "const K: u32 = {k}u; const NORM: u32 = {norm}u; const PRE: f32 = 1.0; const EPS: f32 = {:e}; const SHARED: u32 = {}u;",
                sh.eps,
                (k <= 2048) as u32
            )
        };
        let prep_src = include_str!("wgsl/prefill/prep.wgsl");
        let prep_l = || layout(device, &[true, true, false, false], None);
        let c = format!("{consts} {tpc}");
        let gemm_src = include_str!("wgsl/prefill/gemm.wgsl");
        let gemm_l = || layout(device, &[true, true, true, true, true, false], None);
        const EMBED: usize = 0;
        const ADVANCE: usize = 1;
        const PREP_N: usize = 2;
        const PREP: usize = 3;
        const PREP_F: usize = 4;
        const G_IN: usize = 5;
        const G_QKV: usize = 6;
        const G_ADD: usize = 7;
        const G_GU: usize = 8;
        const G_DOWN: usize = 9;
        const CONV: usize = 10;
        const ROPE: usize = 11;
        const ATTEND: usize = 12;
        let embed_src = include_str!("wgsl/prefill/embed.wgsl");
        let kernels = vec![
            kernel(
                device,
                "prefill embed",
                &c,
                embed_src,
                "main",
                layout(device, &[false, true, true, true, true, false], None),
            )
            .await,
            kernel(
                device,
                "prefill advance",
                &c,
                embed_src,
                "advance",
                layout(device, &[false], None),
            )
            .await,
            kernel(
                device,
                "prefill prep norm",
                &prep(hs, 1),
                prep_src,
                "main",
                prep_l(),
            )
            .await,
            kernel(
                device,
                "prefill prep",
                &prep(hs, 0),
                prep_src,
                "main",
                prep_l(),
            )
            .await,
            kernel(
                device,
                "prefill prep ffn",
                &prep(f, 0),
                prep_src,
                "main",
                prep_l(),
            )
            .await,
            kernel(
                device,
                "prefill gemm in",
                &gemm(hs, 3 * hs, 0),
                gemm_src,
                "main",
                gemm_l(),
            )
            .await,
            kernel(
                device,
                "prefill gemm qkv",
                &gemm(hs, nq, 0),
                gemm_src,
                "main",
                gemm_l(),
            )
            .await,
            kernel(
                device,
                "prefill gemm add",
                &gemm(hs, hs, 1),
                gemm_src,
                "main",
                gemm_l(),
            )
            .await,
            kernel(
                device,
                "prefill gemm gate-up",
                &gemm(hs, f, 2),
                gemm_src,
                "main",
                gemm_l(),
            )
            .await,
            kernel(
                device,
                "prefill gemm down",
                &gemm(f, hs, 1),
                gemm_src,
                "main",
                gemm_l(),
            )
            .await,
            kernel(
                device,
                "prefill conv",
                &c,
                include_str!("wgsl/prefill/conv.wgsl"),
                "main",
                layout(device, &[true, true, false, false, true], None),
            )
            .await,
            kernel(
                device,
                "prefill rope",
                &c,
                include_str!("wgsl/prefill/rope.wgsl"),
                "main",
                layout(
                    device,
                    &[true, true, true, true, true, true, false, false],
                    None,
                ),
            )
            .await,
            kernel(
                device,
                "prefill attend",
                &c,
                include_str!("wgsl/prefill/attend.wgsl"),
                "main",
                layout(device, &[true, true, true, false, false], None),
            )
            .await,
        ];
        let w = |n: &str| weights.get(n).ok_or_else(|| format!("pack: no {n}"));
        let op = |k: usize, bufs: &[&wgpu::Buffer], x: usize, y: usize| Op {
            kernel: k,
            group: bind(device, &kernels[k], bufs),
            x: x as u32,
            y: y as u32,
        };
        let mut ops = vec![op(
            EMBED,
            &[
                b.state,
                b.prompt,
                w("embed.q")?,
                w("embed.s")?,
                w("embed.z")?,
                &h,
            ],
            hs / 256,
            TP,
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
            ops.push(op(PREP_N, &[&h, norm_op, &xn, &bs], TP, 1));
            if attn {
                let [wq, ws, wz] = m("qkv")?;
                ops.push(op(G_QKV, &[&xn, &bs, wq, ws, wz, &t], nq / rpw, 1));
                let rope = [
                    b.state,
                    &t,
                    w(&format!("L{l}.qn"))?,
                    w(&format!("L{l}.kn"))?,
                    w("cos")?,
                    w("sin")?,
                    &q,
                    &b.kv[ai],
                ];
                ops.push(op(ROPE, &rope, sh.heads + sh.kv_heads, TP));
                ops.push(op(ATTEND, &[b.state, &q, &b.kv[ai], &sc, &a], sh.heads, TP));
                ops.push(op(PREP, &[&a, norm_op, &xn, &bs], TP, 1));
                let [wq, ws, wz] = m("o")?;
                ops.push(op(G_ADD, &[&xn, &bs, wq, ws, wz, &h], hs / rpw, 1));
                ai += 1;
            } else {
                let [wq, ws, wz] = m("in")?;
                ops.push(op(G_IN, &[&xn, &bs, wq, ws, wz, &t], 3 * hs / rpw, 1));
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
                                buffer: b.conv,
                                offset: ci * CONV_LAYER,
                                size: wgpu::BufferSize::new(CONV_LAYER),
                            }),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: a.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: b.state.as_entire_binding(),
                        },
                    ],
                });
                ops.push(Op {
                    kernel: CONV,
                    group,
                    x: (hs / 256) as u32,
                    y: 1,
                });
                ops.push(op(PREP, &[&a, norm_op, &xn, &bs], TP, 1));
                let [wq, ws, wz] = m("out")?;
                ops.push(op(G_ADD, &[&xn, &bs, wq, ws, wz, &h], hs / rpw, 1));
                ci += 1;
            }
            ops.push(op(
                PREP_N,
                &[&h, w(&format!("L{l}.norm_ffn"))?, &xn, &bs],
                TP,
                1,
            ));
            let [wq, ws, wz] = m("gu")?;
            ops.push(op(G_GU, &[&xn, &bs, wq, ws, wz, &fb], f / rpw, 1));
            let [wq, ws, wz] = m("down")?;
            ops.push(op(PREP_F, &[&fb, norm_op, &xf, &bs], TP, 1));
            ops.push(op(G_DOWN, &[&xf, &bs, wq, ws, wz, &h], hs / rpw, 1));
        }
        let advance = op(ADVANCE, &[b.state], 1, 1);
        Ok(Prefill {
            kernels,
            ops,
            advance,
            gpu_bytes,
        })
    }

    /// Dispatches a `TP`-token chunk takes.
    pub fn dispatches(&self) -> usize {
        self.ops.len() + 1
    }

    /// Each dispatch of a chunk run `reps` times alone: (kernel, ms a dispatch). Natively (the device waits).
    pub fn profile(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        reps: usize,
        now: &dyn Fn() -> f64,
    ) -> Vec<(usize, f64)> {
        let run = |o: &Op| {
            let mut enc = device.create_command_encoder(&Default::default());
            {
                let mut pass = enc.begin_compute_pass(&Default::default());
                pass.set_pipeline(&self.kernels[o.kernel].pipeline);
                pass.set_bind_group(0, &o.group, &[]);
                for _ in 0..reps {
                    pass.dispatch_workgroups(o.x, o.y, 1);
                }
            }
            queue.submit([enc.finish()]);
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });
        };
        self.ops
            .iter()
            .filter(|o| o.kernel != 1)
            .map(|o| {
                run(o);
                let t = now();
                run(o);
                (o.kernel, (now() - t) / reps as f64)
            })
            .collect()
    }

    /// `chunks` dispatches of the prompt (each followed by `advance`).
    pub fn record(&self, pass: &mut wgpu::ComputePass<'_>, chunks: usize) {
        for _ in 0..chunks {
            for o in self.ops.iter().chain(std::iter::once(&self.advance)) {
                pass.set_pipeline(&self.kernels[o.kernel].pipeline);
                pass.set_bind_group(0, &o.group, &[]);
                pass.dispatch_workgroups(o.x, o.y, 1);
            }
        }
    }
}
