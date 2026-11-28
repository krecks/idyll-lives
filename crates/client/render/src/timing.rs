//! GPU timing (RUST-PLAN.md 2.1 "Timing", R-01): one timing a named pass, by pass-level `timestampWrites` only
//! (`write_timestamp` panics on the web, so this wrapper does not offer it). A frame's time is its first pass' start
//! to its last pass' end (passes overlap on Apple GPUs: per-pass times do not add up, and are reported, not used
//! as acceptance numbers). Read back a few frames late through a ring of mapped buffers. Without Chrome's developer
//! flag timestamps are rounded to 100 µs (`coarse`). Without `timestamp-query`, the time from a submit to the
//! queue's "work done" is the frame's time. Measured only while someone asks (`measure`).

use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex};

/// Passes timed in a frame at most.
pub const MAX_PASSES: u32 = 32;
/// Frames in the recent average (`RenderStats.gpu_ms`).
const RECENT: usize = 60;
/// Readbacks in flight at most: a frame finding none free is not timed.
const RING: usize = 3;
/// A frame longer than this is a stall (a hidden tab), not a time.
const LONGEST_MS: f64 = 1000.0;
/// Chrome's rounding without `--enable-webgpu-developer-features` (ns).
const COARSE_NS: u64 = 100_000;

const FREE: u8 = 0;
const MAPPING: u8 = 1;
const READY: u8 = 2;

struct Read {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    names: Vec<&'static str>,
}

/// How the GPU is timed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// `timestamp-query`: pass by pass.
    Passes,
    /// Submit to "work done" (whole frames only, and including the queue's wait).
    Submitted,
}

pub struct Timing {
    pub mode: Mode,
    askers: u32,
    query: Option<wgpu::QuerySet>,
    resolve: Option<wgpu::Buffer>,
    reads: Vec<Read>,
    /// The readback this frame writes to, and its passes so far.
    current: Option<usize>,
    names: Vec<&'static str>,
    /// Nanoseconds a timestamp tick.
    period: f64,
    recent: [f64; RECENT],
    count: usize,
    /// Each timed pass' last time (ms).
    passes: Vec<(&'static str, f64)>,
    /// Every timestamp seen was a multiple of 100 µs.
    coarse: bool,
    /// Submitted mode: the frames' times as the callbacks give them.
    done: Arc<Mutex<Vec<f64>>>,
}

impl Timing {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, features: wgpu::Features) -> Timing {
        let passes = features.contains(wgpu::Features::TIMESTAMP_QUERY);
        let slots = u64::from(MAX_PASSES) * 2;
        let (query, resolve, reads) = if passes {
            let query = device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some("pass timing"),
                ty: wgpu::QueryType::Timestamp,
                count: MAX_PASSES * 2,
            });
            let resolve = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("pass timing resolve"),
                size: slots * 8,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let reads = (0..RING)
                .map(|_| Read {
                    buffer: device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("pass timing read"),
                        size: slots * 8,
                        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    }),
                    state: Arc::new(AtomicU8::new(FREE)),
                    names: Vec::with_capacity(MAX_PASSES as usize),
                })
                .collect();
            (Some(query), Some(resolve), reads)
        } else {
            (None, None, vec![])
        };
        Timing {
            mode: if passes {
                Mode::Passes
            } else {
                Mode::Submitted
            },
            askers: 0,
            query,
            resolve,
            reads,
            current: None,
            names: Vec::with_capacity(MAX_PASSES as usize),
            period: f64::from(queue.get_timestamp_period()),
            recent: [0.0; RECENT],
            count: 0,
            passes: Vec::with_capacity(MAX_PASSES as usize),
            coarse: true,
            done: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Someone wants GPU times (the F3 overlay, a bench), or no longer does. Off once nobody does.
    pub fn measure(&mut self, on: bool) {
        if on {
            self.askers += 1;
        } else {
            self.askers = self.askers.saturating_sub(1);
        }
        if self.askers == 0 {
            self.count = 0;
            self.passes.clear();
        }
    }

    pub fn on(&self) -> bool {
        self.askers > 0
    }

    /// The recent average frame (ms), while measured and once a frame was read.
    pub fn recent_ms(&self) -> Option<f64> {
        if !self.on() || self.count == 0 {
            return None;
        }
        let n = self.count.min(RECENT);
        Some(self.recent[..n].iter().sum::<f64>() / n as f64)
    }

    /// Frames timed so far and the newest one's time (ms), while measured (the bench's per-frame GPU times).
    pub fn latest(&self) -> Option<(usize, f64)> {
        (self.on() && self.count > 0).then(|| (self.count, self.recent[(self.count - 1) % RECENT]))
    }

    /// Each timed pass' last time (ms).
    pub fn passes(&self) -> &[(&'static str, f64)] {
        &self.passes
    }

    /// The times are rounded to 100 µs ("GPU ms (coarse)"). Submitted mode is always coarse.
    pub fn coarse(&self) -> bool {
        self.mode == Mode::Submitted || self.coarse
    }

    /// At a frame's start: the readbacks that came in are read.
    pub fn collect(&mut self) {
        if let Ok(mut done) = self.done.lock() {
            for ms in done.drain(..) {
                if ms < LONGEST_MS {
                    self.recent[self.count % RECENT] = ms;
                    self.count += 1;
                }
            }
        }
        for i in 0..self.reads.len() {
            if self.reads[i].state.load(Ordering::Acquire) != READY {
                continue;
            }
            let read = &self.reads[i];
            let n = read.names.len();
            let mut stamps = [0u64; MAX_PASSES as usize * 2];
            if let Ok(bytes) = read.buffer.slice(..(n as u64) * 16).get_mapped_range() {
                for (k, chunk) in bytes.as_chunks::<8>().0.iter().enumerate() {
                    stamps[k] = u64::from_le_bytes(*chunk);
                }
            }
            read.buffer.unmap();
            read.state.store(FREE, Ordering::Release);
            let names = std::mem::take(&mut self.reads[i].names);
            self.take(&names, &stamps[..n * 2]);
            self.reads[i].names = names;
            self.reads[i].names.clear();
        }
    }

    fn take(&mut self, names: &[&'static str], stamps: &[u64]) {
        if !self.on() || names.is_empty() {
            return;
        }
        let ms = |ticks: u64| ticks as f64 * self.period / 1e6;
        let (mut first, mut last) = (u64::MAX, 0);
        self.passes.clear();
        for (k, name) in names.iter().enumerate() {
            let (start, end) = (stamps[k * 2], stamps[k * 2 + 1]);
            self.coarse &= start % COARSE_NS == 0 && end % COARSE_NS == 0;
            first = first.min(start);
            last = last.max(end);
            self.passes.push((name, ms(end.saturating_sub(start))));
        }
        let frame = ms(last.saturating_sub(first));
        if frame < LONGEST_MS {
            self.recent[self.count % RECENT] = frame;
            self.count += 1;
        }
    }

    /// At a frame's start: a free readback for its passes (none free, or not measured: this frame is not timed).
    pub fn begin(&mut self) {
        self.names.clear();
        self.current = if self.on() {
            self.reads
                .iter()
                .position(|r| r.state.load(Ordering::Acquire) == FREE)
        } else {
            None
        };
    }

    fn slot(&mut self, name: &'static str) -> Option<(&wgpu::QuerySet, u32)> {
        self.current?;
        let k = self.names.len() as u32;
        if k >= MAX_PASSES {
            return None;
        }
        self.names.push(name);
        Some((self.query.as_ref()?, k * 2))
    }

    /// The timestamp writes of a render pass named `name` (none while not timed).
    pub fn render(&mut self, name: &'static str) -> Option<wgpu::RenderPassTimestampWrites<'_>> {
        let (query_set, at) = self.slot(name)?;
        Some(wgpu::RenderPassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(at),
            end_of_pass_write_index: Some(at + 1),
        })
    }

    /// The timestamp writes of a compute pass named `name`.
    pub fn compute(&mut self, name: &'static str) -> Option<wgpu::ComputePassTimestampWrites<'_>> {
        let (query_set, at) = self.slot(name)?;
        Some(wgpu::ComputePassTimestampWrites {
            query_set,
            beginning_of_pass_write_index: Some(at),
            end_of_pass_write_index: Some(at + 1),
        })
    }

    /// At the frame's end, before its submit: the frame's timestamps resolved and copied for reading.
    pub fn end(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let (Some(i), Some(query), Some(resolve)) = (self.current, &self.query, &self.resolve)
        else {
            return;
        };
        let n = self.names.len() as u32;
        if n == 0 {
            self.current = None;
            return;
        }
        encoder.resolve_query_set(query, 0..n * 2, resolve, 0);
        encoder.copy_buffer_to_buffer(resolve, 0, &self.reads[i].buffer, 0, u64::from(n) * 16);
        self.reads[i].names.clear();
        self.reads[i].names.extend_from_slice(&self.names);
    }

    /// After the frame's submit (`at`: the submit's time, ms): its readback is mapped, or in Submitted mode the
    /// queue's "work done" is awaited.
    pub fn submitted(&mut self, queue: &wgpu::Queue, at: f64, now: fn() -> f64) {
        match self.mode {
            Mode::Passes => {
                let Some(i) = self.current.take() else {
                    return;
                };
                let read = &self.reads[i];
                let state = read.state.clone();
                state.store(MAPPING, Ordering::Release);
                read.buffer
                    .slice(..u64::from(read.names.len() as u32) * 16)
                    .map_async(wgpu::MapMode::Read, move |result| {
                        state.store(if result.is_ok() { READY } else { FREE }, Ordering::Release);
                    });
            }
            Mode::Submitted if self.on() => {
                let done = self.done.clone();
                queue.on_submitted_work_done(move || {
                    if let Ok(mut done) = done.lock() {
                        done.push(now() - at);
                    }
                });
            }
            Mode::Submitted => {}
        }
    }
}
