//! The ops on the GPU: the weights in one buffer (written as the pack streams in), the arena in another, every op one
//! dispatch with its parameters at a dynamic offset of a third, one bind group for all; a program (a line's front or
//! back) is one compute pass and one submit.

use super::Backend;
use super::plan::{Act, Op, Wt};
use crate::spike::gpu::{kernel, read_back};
use std::future::Future;

/// Words of parameters an op; its slot's bytes (the dynamic offset's alignment).
const WORDS: usize = 64;
const SLOT: u64 = 256;
const NONE: u32 = u32::MAX;
const ENTRIES: [&str; 11] = [
    "gemm", "dwln", "ln", "bn", "attend", "rope", "flow", "vocin", "copy", "load", "gemm_sum",
];
/// Workgroups a GEMM aims at before it splits its blocks (the M3 Pro's 18 cores, several each; in Chrome 80 gave
/// 36.9x real time, 160 35.6x, none 26.8x).
pub static FILL: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(80);

/// The outputs a GEMM workgroup covers along n, and its rows.
const TILE_N: u32 = 128;
const TILE_R: u32 = 32;

/// How many ways a GEMM's k blocks are split: enough workgroups to fill the GPU, at least 4 blocks a split.
pub fn splits(rows: u32, k: u32, n: u32) -> u32 {
    let groups = n.div_ceil(TILE_N) * rows.div_ceil(TILE_R);
    let blocks = k.div_ceil(32);
    let fill = FILL.load(std::sync::atomic::Ordering::Relaxed);
    let s = fill.div_ceil(groups).min(blocks / 4).max(1);
    // The split count the kernel's blocks-a-split rounding gives (no empty split).
    blocks.div_ceil(blocks.div_ceil(s))
}

pub struct GpuBackend {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pipelines: Vec<wgpu::ComputePipeline>,
    layout: wgpu::BindGroupLayout,
    pub weights: wgpu::Buffer,
    arena: wgpu::Buffer,
    params: wgpu::Buffer,
    readback: wgpu::Buffer,
    group: wgpu::BindGroup,
    /// Dispatches recorded so far.
    pub dispatches: usize,
    /// The most f32s of the arena a plan has asked for.
    used: u32,
    /// A clock (ms) for `run_ms`, the CPU time spent recording and submitting programs.
    pub clock: Option<fn() -> f64>,
    pub run_ms: f64,
}

const STORE: wgpu::BufferUsages = wgpu::BufferUsages::STORAGE
    .union(wgpu::BufferUsages::COPY_DST)
    .union(wgpu::BufferUsages::COPY_SRC);
const READ: wgpu::BufferUsages = wgpu::BufferUsages::MAP_READ.union(wgpu::BufferUsages::COPY_DST);

fn buffer(
    device: &wgpu::Device,
    label: &str,
    size: u64,
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: size.max(SLOT).next_multiple_of(SLOT),
        usage,
        mapped_at_creation: false,
    })
}

/// The f32s of partial sums an op needs (a split GEMM's).
fn partials(op: &Op) -> u32 {
    match op {
        Op::Gemm(g) => match splits(g.rows, g.k, g.n) {
            1 => 0,
            s => s * g.rows * g.n,
        },
        _ => 0,
    }
}

/// An op's entry point, parameters and workgroups (a split GEMM: then its sum, the same parameters).
fn encode(op: &Op, part: u32) -> (usize, [u32; WORDS], [u32; 3], Option<[u32; 3]>) {
    let mut p = [0u32; WORDS];
    let opt = |o: Option<u32>| o.unwrap_or(NONE);
    // Workgroups for `n` elements, 256 a group, wrapped past 65535.
    let flat = |n: u32| {
        let g = n.div_ceil(256).max(1);
        [g.min(65535), g.div_ceil(65535), 1]
    };
    let per_row = |rows: u32| [rows.clamp(1, 65535), rows.div_ceil(65535).max(1), 1];
    let (pipe, p, groups) = match *op {
        Op::Gemm(ref g) => {
            let (conv, cin, dil, pad) = match g.conv {
                Some((c, d, pd)) => (1, c, d, pd),
                None => (0, 0, 0, 0),
            };
            let (f32w, q, s, kp) = match g.w {
                Wt::Q8 { q, s, kp } => (0, q, s, kp),
                Wt::F32 { w } => (1, w, 0, 0),
            };
            let (act, slope) = match g.act {
                Act::None => (0, 0),
                Act::Gelu => (1, 0),
                Act::Relu => (2, 0),
                Act::Tanh => (3, 0),
                Act::Prelu(s) => (4, s),
            };
            let v = [
                g.x,
                g.xs,
                conv,
                cin,
                dil,
                pad,
                g.rows,
                g.k,
                g.n,
                f32w,
                q,
                s,
                kp,
                opt(g.bias),
                act,
                slope,
                g.out,
                g.os,
                g.residual as u32,
                opt(g.gamma),
                opt(g.add),
                splits(g.rows, g.k, g.n),
                part,
            ];
            p[..v.len()].copy_from_slice(&v);
            let s = v[21];
            let sum = (s > 1).then(|| flat(g.rows * g.n));
            return (
                0,
                p,
                [g.n.div_ceil(TILE_N), g.rows.div_ceil(TILE_R), s],
                sum,
            );
        }
        Op::DwLn {
            x,
            out,
            batches,
            frames,
            c,
            taps,
            dil,
            pad,
            w,
            b,
            lnw,
            lnb,
        } => {
            p[..12].copy_from_slice(&[x, out, batches, frames, c, taps, dil, pad, w, b, lnw, lnb]);
            (1, p, per_row(batches * frames))
        }
        Op::Ln { x, rows, c, w, b } => {
            p[..5].copy_from_slice(&[x, rows, c, w, b]);
            (2, p, per_row(rows))
        }
        Op::Bn {
            x,
            rows,
            c,
            mean,
            var,
            w,
            b,
        } => {
            p[..7].copy_from_slice(&[x, rows, c, mean, var, w, b]);
            (3, p, flat(rows * c))
        }
        Op::Attend {
            q,
            qs,
            rows,
            qpb,
            k,
            ks,
            v,
            vs,
            kpb,
            heads,
            dim,
            div,
            rel,
            out,
            os,
            scratch,
        } => {
            let (r, ek, ev) = rel.map_or((0, 0, 0), |(a, b)| (1, a, b));
            let v = [
                q,
                qs,
                rows,
                qpb,
                k,
                ks,
                v,
                vs,
                kpb,
                heads,
                dim,
                div.to_bits(),
                r,
                ek,
                ev,
                out,
                os,
                scratch,
            ];
            p[..v.len()].copy_from_slice(&v);
            (4, p, [rows, heads, 1])
        }
        Op::Rope {
            x,
            xs,
            rows,
            rpb,
            heads,
            dim,
            theta,
        } => {
            p[..7].copy_from_slice(&[x, xs, rows, rpb, heads, dim, theta]);
            (5, p, flat(rows * heads * dim / 2))
        }
        Op::Flow {
            lat,
            v,
            frames,
            c,
            dt,
        } => {
            p[..5].copy_from_slice(&[lat, v, frames, c, dt.to_bits()]);
            (6, p, flat(frames * c))
        }
        Op::VocIn {
            lat,
            out,
            frames,
            scale,
            mean,
            std,
        } => {
            p[..6].copy_from_slice(&[lat, out, frames, scale, mean, std]);
            (7, p, flat(frames * 6 * 24))
        }
        Op::Copy { from, to, len, add } => {
            p[..4].copy_from_slice(&[from, to, len, add as u32]);
            (8, p, flat(len))
        }
        Op::Load { w, to, len } => {
            p[..3].copy_from_slice(&[w, to, len]);
            (9, p, flat(len))
        }
    };
    (pipe, p, groups, None)
}

impl GpuBackend {
    /// The pipelines (made through `createComputePipelineAsync` on the web) and a weights buffer of `weight_bytes`,
    /// written by `upload` as the pack streams in.
    pub async fn new(device: wgpu::Device, queue: wgpu::Queue, weight_bytes: u64) -> GpuBackend {
        let entry = |binding: u32, read_only: bool, dynamic: bool| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only },
                has_dynamic_offset: dynamic,
                min_binding_size: if dynamic {
                    std::num::NonZeroU64::new(SLOT)
                } else {
                    None
                },
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("tts"),
            entries: &[
                entry(0, true, true),
                entry(1, true, false),
                entry(2, false, false),
            ],
        });
        let src = include_str!("tts.wgsl");
        let mut pipelines = vec![];
        for e in ENTRIES {
            pipelines.push(
                kernel(&device, e, "", src, e, layout.clone())
                    .await
                    .pipeline,
            );
        }
        let weights = buffer(&device, "tts weights", weight_bytes, STORE);
        let arena = buffer(&device, "tts arena", SLOT, STORE);
        let params = buffer(&device, "tts params", SLOT * 64, STORE);
        let readback = buffer(&device, "tts readback", SLOT, READ);
        let group = Self::bind(&device, &layout, &params, &weights, &arena);
        GpuBackend {
            device,
            queue,
            pipelines,
            layout,
            weights,
            arena,
            params,
            readback,
            group,
            dispatches: 0,
            used: 0,
            clock: None,
            run_ms: 0.0,
        }
    }

    fn bind(
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        params: &wgpu::Buffer,
        weights: &wgpu::Buffer,
        arena: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("tts"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: params,
                        offset: 0,
                        size: std::num::NonZeroU64::new(SLOT),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: weights.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: arena.as_entire_binding(),
                },
            ],
        })
    }

    /// A weights buffer of `size` bytes in place of the one made (the size is known once the pack's header is in).
    pub fn reserve(&mut self, size: u64) {
        self.weights = buffer(&self.device, "tts weights", size, STORE);
        self.rebind();
    }

    /// Writes pack bytes at `offset` of the weights (from the pack's data start).
    pub fn upload(&self, offset: u64, bytes: &[u8]) {
        self.queue.write_buffer(&self.weights, offset, bytes);
    }

    /// Bytes of GPU memory the runtime holds.
    pub fn bytes(&self) -> u64 {
        self.weights.size() + self.arena.size() + self.params.size() + self.readback.size()
    }

    /// Each op's time alone (ms, `reps` dispatches of it in one pass, by the caller's clock), for the profile.
    pub fn profile(&mut self, ops: &[Op], reps: usize, now: &dyn Fn() -> f64) -> Vec<f64> {
        let mut out = vec![];
        let part = self.used.next_multiple_of(64);
        let used = self.used;
        self.ensure(part + ops.iter().map(partials).max().unwrap_or(0));
        self.used = used;
        for op in ops {
            let (pipe, p, [x, y, z], sum) = encode(op, part);
            let bytes: Vec<u8> = p.iter().flat_map(|w| w.to_le_bytes()).collect();
            self.queue.write_buffer(&self.params, 0, &bytes);
            let mut time = 0.0;
            for round in 0..2 {
                let t = now();
                let mut enc = self.device.create_command_encoder(&Default::default());
                {
                    let mut pass = enc.begin_compute_pass(&Default::default());
                    pass.set_pipeline(&self.pipelines[pipe]);
                    pass.set_bind_group(0, &self.group, &[0]);
                    for _ in 0..reps {
                        pass.set_pipeline(&self.pipelines[pipe]);
                        pass.dispatch_workgroups(x, y, z);
                        if let Some([a, b, c]) = sum {
                            pass.set_pipeline(&self.pipelines[10]);
                            pass.dispatch_workgroups(a, b, c);
                        }
                    }
                }
                self.queue.submit([enc.finish()]);
                let _ = self.device.poll(wgpu::PollType::Wait {
                    submission_index: None,
                    timeout: None,
                });
                if round == 1 {
                    time = (now() - t) / reps as f64;
                }
            }
            out.push(time);
        }
        out
    }

    fn rebind(&mut self) {
        self.group = Self::bind(
            &self.device,
            &self.layout,
            &self.params,
            &self.weights,
            &self.arena,
        );
    }
}

impl Backend for GpuBackend {
    fn ensure(&mut self, size: u32) {
        self.used = self.used.max(size);
        let bytes = size as u64 * 4;
        if self.arena.size() >= bytes {
            return;
        }
        // Exactly what is asked (in whole MB): GPU memory is the budget (a longer line grows it once).
        let next = buffer(
            &self.device,
            "tts arena",
            bytes.next_multiple_of(1 << 20),
            STORE,
        );
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.arena, 0, &next, 0, self.arena.size());
        self.queue.submit([enc.finish()]);
        self.arena = next;
        self.rebind();
    }

    fn write(&mut self, at: u32, data: &[f32]) {
        let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
        self.queue.write_buffer(&self.arena, at as u64 * 4, &bytes);
    }

    fn run(&mut self, ops: &[Op]) {
        let t = self.clock.map(|c| c());
        // The split GEMMs' partial sums go past what the plan uses.
        let part = self.used.next_multiple_of(64);
        let most = ops.iter().map(partials).max().unwrap_or(0);
        let used = self.used;
        self.ensure(part + most);
        self.used = used;
        let need = ops.len() as u64 * SLOT;
        if self.params.size() < need {
            self.params = buffer(
                &self.device,
                "tts params",
                need.max(self.params.size() * 2),
                STORE,
            );
            self.rebind();
        }
        let mut words = vec![0u32; ops.len() * WORDS];
        let mut calls = Vec::with_capacity(ops.len());
        for (i, op) in ops.iter().enumerate() {
            let (pipe, p, groups, sum) = encode(op, part);
            words[i * WORDS..(i + 1) * WORDS].copy_from_slice(&p);
            calls.push((i, pipe, groups));
            if let Some(g) = sum {
                calls.push((i, 10, g));
            }
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.queue.write_buffer(&self.params, 0, &bytes);
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for (i, pipe, [x, y, z]) in &calls {
                pass.set_pipeline(&self.pipelines[*pipe]);
                pass.set_bind_group(0, &self.group, &[(*i as u64 * SLOT) as u32]);
                pass.dispatch_workgroups(*x, *y, *z);
            }
        }
        self.queue.submit([enc.finish()]);
        self.dispatches += calls.len();
        if let (Some(c), Some(t)) = (self.clock, t) {
            self.run_ms += c() - t;
        }
    }

    fn read(&mut self, at: u32, len: u32) -> impl Future<Output = Vec<f32>> {
        let bytes = len as u64 * 4;
        if self.readback.size() < bytes {
            self.readback = buffer(&self.device, "tts readback", bytes, READ);
        }
        let mut enc = self.device.create_command_encoder(&Default::default());
        enc.copy_buffer_to_buffer(&self.arena, at as u64 * 4, &self.readback, 0, bytes);
        self.queue.submit([enc.finish()]);
        let wait = read_back(&self.device, &self.readback, bytes);
        async move {
            wait.await
                .as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes(*c))
                .collect()
        }
    }
}
