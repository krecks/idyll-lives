//! The audio worklet's two ends (RUST-PLAN.md 1.1, 1.2): `connect` makes the mixer's node on a context (the main
//! thread owns the `AudioContext`), and `Ring` and `Stage` feed it from any thread that holds their
//! `SharedArrayBuffer`s (the client worker, once A-02 posts them there).
//!
//! The ring: a header of i32 words, then `CAP` records of 16 bytes (`audio-engine`'s `wire`). The producer writes
//! records and then `WRITTEN` (a count that wraps); the processor copies what is new into the engine with one
//! `set` a quantum, stores `READ`, and copies the engine's 64 stats words to `STATS`. The stage: sounds' samples,
//! written once by the producer and copied into the engine's arena a slice a quantum.

use js_sys::{Atomics, Float32Array, Int32Array, Object, Reflect, SharedArrayBuffer, Uint32Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    AudioContext, AudioContextOptions, AudioWorkletNode, AudioWorkletNodeOptions, BaseAudioContext,
};

/// The header's words: records written, records read (both counts, wrapping), the output's latency in µs as the
/// context's owner last saw it, and from `STATS` the engine's stats (`audio_engine::STATS` words).
pub const WRITTEN: u32 = 0;
pub const READ: u32 = 1;
pub const LATENCY: u32 = 2;
/// The context's state as the shell last saw it (`CTX_*`), for the client worker (the context is the main thread's).
pub const CTX: u32 = 3;
pub const CTX_NONE: i32 = 0;
pub const CTX_SUSPENDED: i32 = 1;
pub const CTX_RUNNING: i32 = 2;
pub const CTX_INTERRUPTED: i32 = 3;
pub const CTX_CLOSED: i32 = 4;
pub const STATS: u32 = 64;
pub const STATS_LEN: usize = 64;
/// The records start here (bytes), `CAP` of them (a power of two: the processor takes a count modulo it).
pub const RECORDS_AT: u32 = 512;
pub const CAP: u32 = 4096;
/// The stage's size in floats (32 MB).
pub const STAGE: u32 = 8 << 20;
/// The processor's name in the worklet (`cargo client-loader`'s worklet template registers it).
pub const PROCESSOR: &str = "mixer";

/// The producer's end of the ring.
pub struct Ring {
    header: Int32Array,
    records: Uint32Array,
    written: u32,
}

impl Ring {
    pub fn buffer() -> SharedArrayBuffer {
        SharedArrayBuffer::new(RECORDS_AT + CAP * 16)
    }

    /// The producer's end of `buffer`, carrying on from what was written to it.
    pub fn on(buffer: &SharedArrayBuffer) -> Ring {
        let header = Int32Array::new_with_byte_offset_and_length(buffer, 0, RECORDS_AT / 4);
        let written = Atomics::load(&header, WRITTEN).unwrap_or(0) as u32;
        Ring {
            header,
            records: Uint32Array::new_with_byte_offset_and_length(buffer, RECORDS_AT, CAP * 4),
            written,
        }
    }

    /// `records` written in order, as many as there is room for (all, unless the worklet has stopped reading);
    /// how many. One copy, or two across the ring's end, then one store.
    pub fn push(&mut self, records: &[[u32; 4]]) -> usize {
        let read = Atomics::load(&self.header, READ).unwrap_or(0) as u32;
        let room = CAP - self.written.wrapping_sub(read);
        let n = records.len().min(room as usize);
        let words = records[..n].as_flattened();
        let at = (self.written % CAP) as usize * 4;
        let first = words.len().min(CAP as usize * 4 - at);
        self.records
            .subarray(at as u32, (at + first) as u32)
            .copy_from(&words[..first]);
        if first < words.len() {
            self.records
                .subarray(0, (words.len() - first) as u32)
                .copy_from(&words[first..]);
        }
        self.written = self.written.wrapping_add(n as u32);
        let _ = Atomics::store(&self.header, WRITTEN, self.written as i32);
        n
    }

    /// The engine's stats as of its last quantum (`audio_engine::S_*`).
    pub fn stats(&self) -> [i32; STATS_LEN] {
        let mut out = [0; STATS_LEN];
        self.header
            .subarray(STATS, STATS + STATS_LEN as u32)
            .copy_to(&mut out);
        out
    }

    /// Frames the worklet has made.
    pub fn frames(&self) -> u64 {
        let s = self.stats();
        s[0] as u32 as u64 | (s[1] as u32 as u64) << 32
    }

    /// The output's latency (`baseLatency + outputLatency`) for the other threads (heel strikes are timed on it).
    pub fn set_latency(&self, seconds: f64) {
        let _ = Atomics::store(&self.header, LATENCY, (seconds * 1e6) as i32);
    }

    /// The latency the context's owner last wrote (s).
    pub fn latency(&self) -> f64 {
        f64::from(Atomics::load(&self.header, LATENCY).unwrap_or(0)) / 1e6
    }

    /// Header word `word` written (the context's state: `CTX`).
    pub fn set_word(&self, word: u32, value: i32) {
        let _ = Atomics::store(&self.header, word, value);
    }

    pub fn word(&self, word: u32) -> i32 {
        Atomics::load(&self.header, word).unwrap_or(0)
    }
}

/// The producer's end of the stage.
/// shortcut: written once front to back, never reused; fine for a spike's sounds, AU-02 reuses what the engine
/// has taken.
pub struct Stage {
    data: Float32Array,
    used: u32,
}

impl Stage {
    pub fn buffer() -> SharedArrayBuffer {
        SharedArrayBuffer::new(STAGE * 4)
    }

    pub fn on(buffer: &SharedArrayBuffer) -> Stage {
        Stage {
            data: Float32Array::new(buffer),
            used: 0,
        }
    }

    /// `channels` written one after the other at float `at` (the producer keeps track of what is free: a sound is
    /// free once the engine has taken it, `S_UPLOADS_DONE`).
    pub fn put_at(&self, at: usize, channels: &[&[f32]]) {
        let mut at = at as u32;
        for c in channels {
            self.data.subarray(at, at + c.len() as u32).copy_from(c);
            at += c.len() as u32;
        }
    }

    /// A sound's channels written one after the other; where it starts (for `wire::upload`), or None if full.
    pub fn put(&mut self, channels: &[&[f32]]) -> Option<u32> {
        let floats: usize = channels.iter().map(|c| c.len()).sum();
        if self.used as usize + floats > STAGE as usize {
            return None;
        }
        let start = self.used;
        for c in channels {
            self.data
                .subarray(self.used, self.used + c.len() as u32)
                .copy_from(c);
            self.used += c.len() as u32;
        }
        Some(start)
    }
}

/// The mixer's node, playing into its context's destination, and the ends that feed it.
pub struct Output {
    pub node: AudioWorkletNode,
    pub ring_buffer: SharedArrayBuffer,
    pub stage_buffer: SharedArrayBuffer,
    pub ring: Ring,
    pub stage: Stage,
}

/// The context the game plays in: `latencyHint: "interactive"` (as today's `new AudioContext()`).
pub fn context() -> Result<AudioContext, JsValue> {
    let options = AudioContextOptions::new();
    options.set_latency_hint(&"interactive".into());
    AudioContext::new_with_context_options(&options)
}

/// The engine's module compiled while it downloads (main thread; it is posted to the worklet whole).
pub async fn engine(url: &str) -> Result<js_sys::WebAssembly::Module, JsValue> {
    let window = web_sys::window().ok_or("no window")?;
    let response = JsFuture::from(window.fetch_with_str(url)).await?;
    Ok(
        JsFuture::from(js_sys::WebAssembly::compile_streaming(&response.into()))
            .await?
            .unchecked_into(),
    )
}

/// The mixer on `context`: the generated processor at `worklet` loaded, the node made with the engine and the two
/// buffers (and `clock`, a Float64Array's buffer another thread keeps at `performance.now()`, when the processor
/// should time its quanta), connected to the destination.
pub async fn connect(
    context: &BaseAudioContext,
    worklet: &str,
    engine: &js_sys::WebAssembly::Module,
    clock: Option<&SharedArrayBuffer>,
) -> Result<Output, JsValue> {
    JsFuture::from(context.audio_worklet()?.add_module(worklet)?).await?;
    let ring_buffer = Ring::buffer();
    let stage_buffer = Stage::buffer();
    let given = Object::new();
    Reflect::set(&given, &"module".into(), engine)?;
    Reflect::set(&given, &"ring".into(), &ring_buffer)?;
    Reflect::set(&given, &"stage".into(), &stage_buffer)?;
    if let Some(clock) = clock {
        Reflect::set(&given, &"clock".into(), clock)?;
    }
    let options = AudioWorkletNodeOptions::new();
    options.set_number_of_inputs(0);
    options.set_number_of_outputs(1);
    options.set_output_channel_count(&js_sys::Array::of1(&2.into()));
    options.set_processor_options(Some(&given));
    let node = AudioWorkletNode::new_with_options(context, PROCESSOR, &options)?;
    node.connect_with_audio_node(&context.destination())?;
    Ok(Output {
        node,
        ring: Ring::on(&ring_buffer),
        stage: Stage::on(&stage_buffer),
        ring_buffer,
        stage_buffer,
    })
}
