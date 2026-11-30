//! The speech runtime (ML-02): Supertone's Supertonic 3 as hand-written layers (`plan.rs`) over its pack (`cargo
//! ml-pack tts`, `crates/tools/src/mltts.rs`), run by the GPU (`gpu.rs`, one dispatch a layer step) or one CPU thread
//! (`cpu.rs`). A line as today's `synthesizeLine` (`web/src/voice/supertonic.ts`) makes it: the text cleaned and
//! indexed, the duration predicted, the text encoded with the voice's style, `STEPS` flow passes from the seeded
//! noise (classifier-free guidance, 4·with − 3·without), the vocoder; then `crates/voice` finishes it (24 kHz,
//! trimmed, pitch and size, level, mouth shapes).

pub mod cpu;
pub mod gpu;
pub mod plan;
#[cfg(test)]
mod tests;
pub mod text;
#[cfg(target_arch = "wasm32")]
pub mod web;

use crate::spike::pack::{Header, meta_num};
use client_media::supertonic_noise::{hash_string, noise};
use plan::{Fixed, Names, Op, Plan};
use std::future::Future;

/// The reference's speaking rate; a voice's speed is a factor on it.
pub const BASE_SPEED: f64 = 1.05;
/// The voice styles, as the pack's files name them.
pub const STYLE_IDS: [&str; 10] = ["F1", "F2", "F3", "F4", "F5", "M1", "M2", "M3", "M4", "M5"];

/// What runs the ops: an arena of f32s (kept when it grows) and the weights.
pub trait Backend {
    /// The arena holds at least `size` f32s afterwards, its contents kept.
    fn ensure(&mut self, size: u32);
    fn write(&mut self, at: u32, data: &[f32]);
    /// Runs the ops in order (on the GPU: one submit).
    fn run(&mut self, ops: &[Op]);
    fn read(&mut self, at: u32, len: u32) -> impl Future<Output = Vec<f32>>;
}

/// The CPU-side tensors and the persistent plan.
pub struct Model {
    pub header: Header,
    pub sample_rate: u32,
    te_emb_q: Vec<u8>,
    te_emb_s: Vec<f32>,
    dp_emb: Vec<u16>,
    dp_proj: Vec<f32>,
    pred: [Vec<f32>; 5],
    styles: Vec<(String, Vec<f32>, Vec<f32>)>,
    indexer: Vec<i32>,
    nfkd: Vec<u32>,
    /// `[STEPS][4][512]`: each step's time vector for each group of the vector field.
    time: Vec<f32>,
    pub fixed: Fixed,
    pub load: Plan,
}

fn half(h: u16) -> f32 {
    let (s, e, m) = ((h >> 15) as u32, ((h >> 10) & 31) as i32, (h & 1023) as u32);
    let v = match e {
        0 => m as f32 * 2f32.powi(-24),
        31 => f32::INFINITY,
        _ => f32::from_bits(((e - 15 + 127) as u32) << 23 | m << 13),
    };
    if s == 1 { -v } else { v }
}

/// Tensors out of the pack's bytes from `at` on (the CPU section, or the whole file).
struct Tail<'a> {
    h: &'a Header,
    bytes: &'a [u8],
    at: usize,
}

impl Tail<'_> {
    fn raw(&self, name: &str) -> Result<&[u8], String> {
        let e = self.h.get(name)?;
        e.offset
            .checked_sub(self.at)
            .and_then(|o| self.bytes.get(o..o + e.bytes))
            .ok_or_else(|| format!("tts pack: {name} not in the bytes held"))
    }
    fn f32(&self, name: &str) -> Result<Vec<f32>, String> {
        Ok(self
            .raw(name)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| f32::from_le_bytes(*c))
            .collect())
    }
    fn u32(&self, name: &str) -> Result<Vec<u32>, String> {
        Ok(self
            .raw(name)?
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect())
    }
}

/// `y = W·x + b` for a row-major `[n][k]` W.
fn linear(w: &[f32], b: Option<&[f32]>, x: &[f32]) -> Vec<f32> {
    let k = x.len();
    (0..w.len() / k)
        .map(|o| {
            w[o * k..(o + 1) * k]
                .iter()
                .zip(x)
                .map(|(a, b)| a * b)
                .sum::<f32>()
                + b.map_or(0.0, |b| b[o])
        })
        .collect()
}

impl Model {
    /// From the pack's header and its bytes from `tail_at` on: at least the CPU section (`meta.gpu_bytes` after the
    /// data's start), or the whole file (`tail_at` 0).
    pub fn new(header: Header, bytes: &[u8], tail_at: usize) -> Result<Model, String> {
        let t = Tail {
            h: &header,
            bytes,
            at: tail_at,
        };
        let te = "te:text_encoder.text_embedder.char_embedder.weight";
        let te_emb_q = t.raw(&format!("{te}.q"))?.to_vec();
        let te_emb_s = t.f32(&format!("{te}.s"))?;
        let dp_emb = t
            .raw("dp:sentence_encoder.text_embedder.char_embedder.weight.h")?
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .collect();
        let dp_proj = t.f32("dp:sentence_encoder.proj_out.net.weight")?;
        let pred = [
            t.f32("dp:predictor.layers.0.weight")?,
            t.f32("dp:predictor.layers.0.bias")?,
            t.f32("dp:predictor.activation.weight")?,
            t.f32("dp:predictor.layers.1.weight")?,
            t.f32("dp:predictor.layers.1.bias")?,
        ];
        let mut styles = vec![];
        for id in STYLE_IDS {
            styles.push((
                id.to_string(),
                t.f32(&format!("style:{id}.ttl"))?,
                t.f32(&format!("style:{id}.dp"))?,
            ));
        }
        let indexer = t.u32("indexer")?.into_iter().map(|v| v as i32).collect();
        let nfkd = t.u32("nfkd")?;
        // The time vectors: the step's sinusoid (t·1000 times each frequency), a Mish MLP, each group's linear.
        let freqs = t.f32("ve:time.freqs")?;
        let scale = t.f32("ve:time.scale")?[0];
        let vf = "ve:vector_field.time_encoder.mlp";
        let (w0, b0) = (
            t.f32(&format!("{vf}.0.linear.weight"))?,
            t.f32(&format!("{vf}.0.linear.bias"))?,
        );
        let (w2, b2) = (
            t.f32(&format!("{vf}.2.linear.weight"))?,
            t.f32(&format!("{vf}.2.linear.bias"))?,
        );
        let mut lin = vec![];
        for b in [1, 7, 13, 19] {
            let m = format!("ve:vector_field.main_blocks.{b}.linear.linear");
            let q = t.raw(&format!("{m}.q"))?;
            let s = t.f32(&format!("{m}.s"))?;
            let w: Vec<f32> = (0..512 * 64)
                .map(|i| (q[i] as f32 - 128.0) * s[i / 32])
                .collect();
            lin.push((w, t.f32(&format!("{m}.bias"))?));
        }
        let mut time = vec![];
        for step in 0..plan::STEPS {
            let at = step as f32 / plan::STEPS as f32 * scale;
            let args: Vec<f32> = freqs.iter().map(|f| at * f).collect();
            let e: Vec<f32> = args
                .iter()
                .map(|&a| libm::sinf(a))
                .chain(args.iter().map(|&a| libm::cosf(a)))
                .collect();
            let h: Vec<f32> = linear(&w0, Some(&b0), &e)
                .into_iter()
                .map(|x| x * libm::tanhf(libm::logf(libm::expf(x) + 1.0)))
                .collect();
            let te = linear(&w2, Some(&b2), &h);
            for (w, b) in &lin {
                time.extend(linear(w, Some(b), &te));
            }
        }
        let nm = Names { header: &header };
        let (load, fixed) = plan::load(&nm);
        let sample_rate = meta_num(&header.meta, "sample_rate").unwrap_or(44100.0) as u32;
        Ok(Model {
            header,
            sample_rate,
            te_emb_q,
            te_emb_s,
            dp_emb,
            dp_proj,
            pred,
            styles,
            indexer,
            nfkd,
            time,
            fixed,
            load,
        })
    }

    /// Readies a backend: the persistent tensors.
    pub fn init<B: Backend>(&self, b: &mut B) {
        b.ensure(self.load.top);
        b.write(self.fixed.time, &self.time);
        b.run(&self.load.ops);
    }

    /// The model's text ids of a line's plain text.
    pub fn ids(&self, plain: &str) -> Vec<i32> {
        text::ids(&text::prepare(plain, &self.nfkd), &self.indexer)
    }

    fn style(&self, id: &str) -> Result<&(String, Vec<f32>, Vec<f32>), String> {
        self.styles
            .iter()
            .find(|s| s.0 == id)
            .ok_or_else(|| format!("unknown voice style {id}"))
    }

    /// The duration predictor's head on the CPU: the sentence token's encoding (`enc` + `conv`, 64 each) and the
    /// style's 128 values to seconds.
    fn duration(&self, enc: &[f32], conv: &[f32], style_dp: &[f32]) -> f32 {
        let z: Vec<f32> = enc.iter().zip(conv).map(|(a, b)| a + b).collect();
        let mut x = linear(&self.dp_proj, None, &z);
        x.extend_from_slice(style_dp);
        let [w0, b0, a, w1, b1] = &self.pred;
        let h: Vec<f32> = linear(w0, Some(b0), &x)
            .into_iter()
            .map(|v| if v >= 0.0 { v } else { v * a[0] })
            .collect();
        libm::expf(linear(w1, Some(b1), &h)[0])
    }

    /// A row of each character table (a negative id counts from the end, as ONNX's Gather).
    fn embed(&self, ids: &[i32]) -> (Vec<f32>, Vec<f32>) {
        let rows = self.te_emb_s.len() as i64;
        let (mut te, mut dp) = (vec![], vec![]);
        for &id in ids {
            let r = (id as i64).rem_euclid(rows) as usize;
            te.extend(
                self.te_emb_q[r * 256..(r + 1) * 256]
                    .iter()
                    .map(|&q| q as i8 as f32 * self.te_emb_s[r]),
            );
            dp.extend(self.dp_emb[r * 64..(r + 1) * 64].iter().map(|&h| half(h)));
        }
        (te, dp)
    }
}

/// How long a line's parts took (ms), and its size.
#[derive(Clone, Debug, Default)]
pub struct Timing {
    pub front: f64,
    pub back: f64,
    pub ids: usize,
    pub frames: u32,
    pub duration: f32,
}

/// One line's model output (`sample_rate`, mono) in a style at a speed: `plain` is the text as `crates/voice`'s
/// `G2p::line` gives it (non-empty). `now` is a clock in ms.
pub async fn speak<B: Backend>(
    m: &Model,
    b: &mut B,
    plain: &str,
    style: &str,
    speed: f64,
    now: &dyn Fn() -> f64,
) -> Result<(Vec<f32>, Timing), String> {
    let (_, ttl, sdp) = m.style(style)?;
    let ids = m.ids(plain);
    let n = ids.len() as u32;
    if n as usize > plan::MAX_LEN {
        return Err(format!(
            "a line of {n} characters is past the model's {}",
            plan::MAX_LEN
        ));
    }
    let nm = Names { header: &m.header };
    let t0 = now();
    let mut p = Plan::new(m.load.size);
    let fr = plan::front(&mut p, &nm, &m.fixed, n);
    let (te, dp) = m.embed(&ids);
    b.ensure(p.top);
    b.write(fr.dp_x + 64, &dp);
    b.write(fr.te_x, &te);
    b.write(fr.style, ttl);
    b.run(&p.ops);
    // One readback: the sentence token's row of both (they lie in that order).
    let both = b.read(fr.dp_x, fr.dp_c - fr.dp_x + 64).await;
    let duration = m.duration(&both[..64], &both[(fr.dp_c - fr.dp_x) as usize..], sdp);
    let t1 = now();
    let speed = BASE_SPEED * speed;
    let seconds = duration as f64 / speed;
    let chunk = (plan::HOP * plan::CHUNK) as f64;
    let f = ((seconds * m.sample_rate as f64).floor() / chunk)
        .ceil()
        .max(1.0) as u32;
    if f as usize > plan::MAX_LEN {
        return Err(format!(
            "a line of {f} frames is past the model's {}",
            plan::MAX_LEN
        ));
    }
    let z = noise(
        hash_string(&format!("{style}|{speed:.3}|{plain}")),
        (plan::LATENT * f) as usize,
    );
    let mut lat = vec![0f32; z.len()];
    for c in 0..plan::LATENT as usize {
        for t in 0..f as usize {
            lat[t * plan::LATENT as usize + c] = z[c * f as usize + t];
        }
    }
    p.ops.clear();
    let bk = plan::back(&mut p, &nm, &m.fixed, &fr, n, f);
    b.ensure(p.top);
    b.write(bk.lat, &lat);
    b.run(&p.ops);
    let wav = b.read(bk.wav, f * plan::CHUNK * plan::HOP).await;
    Ok((
        wav,
        Timing {
            front: t1 - t0,
            back: now() - t1,
            ids: ids.len(),
            frames: f,
            duration,
        },
    ))
}

/// The CPU backend: the pack's weights as they lie, an arena of f32s.
pub struct CpuBackend<'a> {
    pub weights: &'a [u8],
    pub arena: Vec<f32>,
}

impl Backend for CpuBackend<'_> {
    fn ensure(&mut self, size: u32) {
        if self.arena.len() < size as usize {
            self.arena.resize(size as usize, 0.0);
        }
    }
    fn write(&mut self, at: u32, data: &[f32]) {
        self.arena[at as usize..at as usize + data.len()].copy_from_slice(data);
    }
    fn run(&mut self, ops: &[Op]) {
        cpu::run(ops, self.weights, &mut self.arena);
    }
    fn read(&mut self, at: u32, len: u32) -> impl Future<Output = Vec<f32>> {
        std::future::ready(self.arena[at as usize..(at + len) as usize].to_vec())
    }
}

/// A finished line: 24 kHz samples and its mouth shapes, as `synthesizeLine` returns them.
pub struct Line {
    pub samples: Vec<f32>,
    pub visemes: Vec<f32>,
    pub timing: Timing,
}

/// The voice of a line (`VoiceParams` in `web/src/voice/voices.ts`).
#[derive(Clone, Debug)]
pub struct Voice {
    pub style: String,
    pub pitch: f32,
    pub depth: f32,
    pub speed: f64,
}

/// A line of text in a voice, finished as today's (`crates/voice` `LineInputs::finish`): empty when there is nothing
/// to say.
pub async fn synthesize<B: Backend>(
    m: &Model,
    b: &mut B,
    g2p: &voice::G2p,
    text: &str,
    v: &Voice,
    now: &dyn Fn() -> f64,
) -> Result<Line, String> {
    let line = g2p.line(
        text,
        voice::VoiceParams {
            pitch: v.pitch,
            depth: v.depth,
        },
    );
    if line.text.is_empty() {
        return Ok(Line {
            samples: vec![],
            visemes: vec![0.0, 0.0],
            timing: Timing::default(),
        });
    }
    let (wav, timing) = speak(m, b, &line.text, &v.style, v.speed, now).await?;
    let (samples, visemes) = line.finish(&wav, m.sample_rate);
    Ok(Line {
        samples,
        visemes,
        timing,
    })
}
