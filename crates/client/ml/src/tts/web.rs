//! The speech runtime in the ML worker: `window.__voicePerf(options)` on the bench page (today's report,
//! `web/src/voice/bench.ts` `VoiceReport`, plus `client: "rs"`), so `bun tools/voice/bench.mjs --url …/rs` measures
//! it as it measures today's. The pack streams to the GPU (fetch → `DecompressionStream` → 8 MB staging →
//! `writeBuffer`); only its CPU section stays in wasm memory. `device: "cpu"` runs one CPU thread (OD-19's number),
//! the whole pack in wasm memory.

use super::gpu::GpuBackend;
use super::{Backend, CpuBackend, Line, Model, Voice, synthesize};
use crate::spike::pack::{self, Pack, meta_num};
use crate::spike::web::{
    Step, get, gpu, isolated, mark, now, num, obj, site_root, stream, wasm_memory,
};
use js_sys::{Array, Object};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsValue;

/// Bytes staged before a `writeBuffer` (wasm memory never shrinks: kept small).
pub(crate) const STAGE: usize = 2 << 20;

/// `BENCH_LINES` (`web/src/voice/bench.ts`): name, text, style, pitch, depth, speed.
const LINES: [(&str, &str, &str, f32, f32, f64); 8] = [
    ("arlo-short", "Hello there!", "M1", 1.0, 1.0, 1.0),
    (
        "ada-hungry",
        "I'm so hungry, I could eat a whole pizza by myself.",
        "F1",
        1.0,
        1.0,
        1.0,
    ),
    (
        "child-garden",
        "What a lovely garden. I should water the roses before it gets dark.",
        "F1",
        1.3,
        1.08,
        1.04,
    ),
    (
        "ben-work",
        "Another long day at the office. The printer jammed twice, and my boss wanted the report by noon. I just want to sit down.",
        "M2",
        1.0,
        1.0,
        1.0,
    ),
    (
        "cleo-joke",
        "Ha! That's the funniest thing I've heard all week, Tom.",
        "F3",
        1.0,
        1.0,
        1.0,
    ),
    (
        "dex-cook",
        "The sauce needs more garlic. Maybe a little basil too. Let's see how it tastes now. Perfect, if I say so myself!",
        "M4",
        0.95,
        1.0,
        0.95,
    ),
    (
        "elsie-long",
        "I met the new neighbours this morning. They have two dogs and a little boy who loves trains. We talked about the weather, the bakery on the corner and the school. I think we'll get along just fine. Maybe I'll bring them a cake on Sunday.",
        "F5",
        1.0,
        1.0,
        1.05,
    ),
    (
        "ezra-tired",
        "I'm exhausted. Bed sounds wonderful right now.",
        "M5",
        1.0,
        1.0,
        0.9,
    ),
];

fn base64(x: &[f32]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    let mut s = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    s
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// The pack streamed: its header first, the GPU section to the weights buffer in `STAGE` chunks, the rest kept.
pub(crate) struct Loader {
    pub(crate) head: Vec<u8>,
    pub(crate) header: Option<pack::Header>,
    pub(crate) gpu_end: usize,
    pub(crate) at: usize,
    pub(crate) stage: Vec<u8>,
    pub(crate) staged_at: usize,
    pub(crate) tail: Vec<u8>,
    pub(crate) backend: Rc<RefCell<GpuBackend>>,
}

impl Loader {
    pub(crate) fn flush(&mut self) {
        if self.stage.is_empty() {
            return;
        }
        self.stage.resize(self.stage.len().next_multiple_of(4), 0);
        self.backend
            .borrow()
            .upload(self.staged_at as u64, &self.stage);
        self.stage.clear();
    }

    pub(crate) fn feed(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        if self.header.is_none() {
            self.head.extend_from_slice(bytes);
            if self.head.len() < 12 || self.head.len() < pack::header_len(&self.head)? {
                return Ok(());
            }
            let h = pack::header(&self.head)?;
            self.gpu_end = h.data_at
                + meta_num(&h.meta, "gpu_bytes").ok_or("tts pack: no gpu_bytes")? as usize;
            self.backend
                .borrow_mut()
                .reserve(meta_num(&h.meta, "gpu_bytes").unwrap() as u64);
            let head = std::mem::take(&mut self.head);
            self.header = Some(h);
            return self.feed(&head);
        }
        let data_at = self.header.as_ref().unwrap().data_at;
        while !bytes.is_empty() {
            if self.at < data_at {
                let skip = (data_at - self.at).min(bytes.len());
                self.at += skip;
                bytes = &bytes[skip..];
            } else if self.at < self.gpu_end {
                if self.stage.is_empty() {
                    self.staged_at = self.at - data_at;
                }
                let take = (self.gpu_end - self.at)
                    .min(bytes.len())
                    .min(STAGE - self.stage.len());
                self.stage.extend_from_slice(&bytes[..take]);
                self.at += take;
                bytes = &bytes[take..];
                if self.stage.len() == STAGE || self.at == self.gpu_end {
                    self.flush();
                }
            } else {
                self.tail.extend_from_slice(bytes);
                self.at += bytes.len();
                bytes = &[];
            }
        }
        Ok(())
    }
}

async fn fetch_all(url: &str) -> Result<Vec<u8>, String> {
    let out = Rc::new(RefCell::new(Vec::new()));
    let o2 = out.clone();
    stream(url, true, move |c| {
        o2.borrow_mut().extend_from_slice(c);
        None::<Step>
    })
    .await?;
    Ok(std::mem::take(&mut *out.borrow_mut()))
}

/// Each bench line `runs` times: today's `LineSample` fields.
async fn lines<B: Backend>(
    m: &Model,
    b: &mut B,
    g2p: &voice::G2p,
    runs: usize,
    bytes: &dyn Fn(&B) -> f64,
) -> Result<(Array, f64, Object, f64, f64), String> {
    let out = Array::new();
    let (mut secs_all, mut ms_all, mut peak) = (0.0, 0.0, 0.0f64);
    let mut per: [Vec<f64>; 5] = Default::default();
    let mut warmup = 0.0;
    mark("voice:start");
    for (i, (name, text, style, pitch, depth, speed)) in LINES.iter().enumerate() {
        let v = Voice {
            style: style.to_string(),
            pitch: *pitch,
            depth: *depth,
            speed: *speed,
        };
        if i == 0 {
            let t = now();
            synthesize(m, b, g2p, text, &v, &now).await?;
            warmup = now() - t;
        }
        let rs = Array::new();
        let mut first: Option<Line> = None;
        let (mut stable, mut times) = (true, vec![]);
        for _ in 0..runs {
            let t = now();
            let line = synthesize(m, b, g2p, text, &v, &now).await?;
            let ms = now() - t;
            peak = peak.max(bytes(b));
            let finish = ms - line.timing.front - line.timing.back;
            let secs = line.samples.len() as f64 / voice::SAMPLE_RATE as f64;
            for (k, x) in [0.0, line.timing.front, line.timing.back, 0.0, finish]
                .into_iter()
                .enumerate()
            {
                per[k].push(x / secs.max(1e-3));
            }
            rs.push(&obj(&[
                ("ms", ms.into()),
                (
                    "timing",
                    obj(&[
                        ("duration", 0.into()),
                        ("text", line.timing.front.into()),
                        ("vector", line.timing.back.into()),
                        ("vocoder", 0.into()),
                        ("finish", finish.into()),
                        ("frames", line.timing.frames.into()),
                        ("ids", (line.timing.ids as u32).into()),
                    ])
                    .into(),
                ),
            ]));
            times.push(ms);
            match &first {
                Some(f) => stable &= f.samples == line.samples,
                None => first = Some(line),
            }
        }
        let first = first.unwrap();
        let secs = first.samples.len() as f64 / voice::SAMPLE_RATE as f64;
        let ms = median(times);
        secs_all += secs;
        ms_all += ms;
        out.push(&obj(&[
            ("name", (*name).into()),
            ("seconds", secs.into()),
            ("runs", rs.into()),
            ("ms", ms.into()),
            ("speed", (secs / (ms / 1000.0)).into()),
            ("stable", stable.into()),
            ("samples", base64(&first.samples).into()),
        ]));
    }
    mark("voice:end");
    let [d, t, v, c, f] = per.map(median);
    // (Front: the duration predictor and the text encoder; back: the vector field and the vocoder, each one submit.)
    let parts = obj(&[
        ("duration", d.into()),
        ("text", t.into()),
        ("vector", v.into()),
        ("vocoder", c.into()),
        ("finish", f.into()),
    ]);
    Ok((out, secs_all / (ms_all / 1000.0), parts, peak, warmup))
}

/// `__voicePerf(options)` in the ML worker.
pub async fn bench(options: &JsValue, base: &str) -> Result<Object, String> {
    let root = site_root(base);
    let runs = num(options, "runs", 3.0).max(1.0) as usize;
    let cpu = get(options, "device").as_string().as_deref() == Some("cpu");
    // (`fill`: the workgroups a GEMM aims at before splitting its k blocks.)
    super::gpu::FILL.store(
        num(options, "fill", 80.0) as u32,
        std::sync::atomic::Ordering::Relaxed,
    );
    let started = now();
    let lex = String::from_utf8(fetch_all(&format!("{root}voice/en-us.lexz")).await?)
        .map_err(|e| e.to_string())?;
    let g2p = voice::G2p::new(voice::Lexicon::parse(&lex));
    drop(lex);
    let url = format!("{root}voice/supertonic-3/tts.llpkz");
    let (device, queue, adapter) = gpu().await?;
    let report = |load_ms: f64,
                  loaded: f64,
                  after: f64,
                  worker: f64,
                  (lines, speed, per, peak, warm): (Array, f64, Object, f64, f64),
                  dispatches: f64| {
        obj(&[
            ("client", "rs".into()),
            ("device", (if cpu { "cpu" } else { "gpu" }).into()),
            ("adapter", adapter.clone().into()),
            ("isolated", isolated().into()),
            (
                "userAgent",
                get(&get(&js_sys::global(), "navigator"), "userAgent"),
            ),
            ("loadMs", load_ms.into()),
            ("warmupMs", warm.into()),
            ("gpuLoaded", loaded.into()),
            ("gpuPeak", peak.into()),
            ("gpuAfter", after.into()),
            ("workerLoaded", worker.into()),
            ("workerAfter", (wasm_memory() as f64).into()),
            ("lines", lines.into()),
            ("speed", speed.into()),
            ("perSecond", per.into()),
            ("dispatchesPerLine", dispatches.into()),
        ])
    };
    if cpu {
        let p = Pack::read(fetch_all(&url).await?)?;
        let m = Model::new(p.header.clone(), &p.bytes, 0)?;
        let mut b = CpuBackend {
            weights: &p.bytes[p.header.data_at..],
            arena: vec![],
        };
        m.init(&mut b);
        let load_ms = now() - started;
        let worker = wasm_memory() as f64;
        let r = lines(&m, &mut b, &g2p, runs, &|_| 0.0).await?;
        return Ok(report(load_ms, 0.0, 0.0, worker, r, 0.0));
    }
    let backend = Rc::new(RefCell::new(GpuBackend::new(device, queue, 0).await));
    let loader = Rc::new(RefCell::new(Loader {
        head: vec![],
        header: None,
        gpu_end: 0,
        at: 0,
        stage: Vec::with_capacity(STAGE),
        staged_at: 0,
        tail: vec![],
        backend: backend.clone(),
    }));
    let l2 = loader.clone();
    stream(&url, true, move |c| match l2.borrow_mut().feed(c) {
        Ok(()) => None,
        Err(e) => Some(Box::pin(async move { Err(e) }) as Step),
    })
    .await?;
    let held = "tts: the loader still held";
    let mut l = Rc::try_unwrap(loader).map_err(|_| held)?.into_inner();
    l.flush();
    let header = l.header.take().ok_or("tts pack: no header")?;
    let m = Model::new(header, &l.tail, l.gpu_end)?;
    drop(l);
    let mut b = Rc::try_unwrap(backend).map_err(|_| held)?.into_inner();
    b.clock = Some(now);
    m.init(&mut b);
    let _ = b.read(0, 1).await;
    let load_ms = now() - started;
    let loaded = b.bytes() as f64;
    let worker = wasm_memory() as f64;
    let (before, run0) = (b.dispatches, b.run_ms);
    let r = lines(&m, &mut b, &g2p, runs, &|b: &GpuBackend| b.bytes() as f64).await?;
    let count = (LINES.len() * runs + 1) as f64;
    let per_line = (b.dispatches - before) as f64 / count;
    let out = report(load_ms, loaded, b.bytes() as f64, worker, r, per_line);
    // The CPU time a line spends recording and submitting its two programs.
    crate::spike::web::set(&out, "recordMsPerLine", (b.run_ms - run0) / count);
    Ok(out)
}
