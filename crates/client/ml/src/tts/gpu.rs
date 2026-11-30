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
const ENTRIES: [&str; 10] = [
    "gemm", "dwln", "ln", "bn", "attend", "rope", "flow", "vocin", "copy", "load",
];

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

/// An op's entry point, parameters and workgroups.
fn encode(op: &Op) -> (usize, [u32; WORDS], [u32; 3]) {
    let mut p = [0u32; WORDS];
    let opt = |o: Option<u32>| o.unwrap_or(NONE);
    // Workgroups for `n` elements, 256 a group, wrapped past 65535.
    let flat = |n: u32| {
        let g = n.div_ceil(256).max(1);
        [g.min(65535), g.div_ceil(65535), 1]
    };
    let per_row = |rows: u32| [rows.clamp(1, 65535), rows.div_ceil(65535).max(1), 1];
    match *op {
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
            ];
            p[..v.len()].copy_from_slice(&v);
            (0, p, [g.n.div_ceil(64), g.rows.div_ceil(32), 1])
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
    }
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

    /// Writes pack bytes at `offset` of the weights (from the pack's data start).
    pub fn upload(&self, offset: u64, bytes: &[u8]) {
        self.queue.write_buffer(&self.weights, offset, bytes);
    }

    /// Bytes of GPU memory the runtime holds.
    pub fn bytes(&self) -> u64 {
        self.weights.size() + self.arena.size() + self.params.size() + self.readback.size()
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
        let bytes = size as u64 * 4;
        if self.arena.size() >= bytes {
            return;
        }
        let next = buffer(
            &self.device,
            "tts arena",
            bytes.max(self.arena.size() * 3 / 2),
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
            let (pipe, p, groups) = encode(op);
            words[i * WORDS..(i + 1) * WORDS].copy_from_slice(&p);
            calls.push((pipe, groups));
        }
        let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
        self.queue.write_buffer(&self.params, 0, &bytes);
        let mut enc = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = enc.begin_compute_pass(&Default::default());
            for (i, (pipe, [x, y, z])) in calls.iter().enumerate() {
                pass.set_pipeline(&self.pipelines[*pipe]);
                pass.set_bind_group(0, &self.group, &[(i as u64 * SLOT) as u32]);
                pass.dispatch_workgroups(*x, *y, *z);
            }
        }
        self.queue.submit([enc.finish()]);
        self.dispatches += ops.len();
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
