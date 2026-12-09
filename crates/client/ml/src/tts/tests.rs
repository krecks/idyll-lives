//! Checks against ONNX Runtime (`fixtures/`, written by `oracle.mjs` with ONNX Runtime on the CPU) and the
//! check:voice cases (`check_voice`). Without the pack (`cargo ml-pack tts`, after `cargo fetch-voice`) they say so and
//! pass. Run them in release (`cargo test -p client-ml --release tts`): the CPU path is a reference, not quick.

use super::plan::{self, Names, Op, Plan};
use super::*;
use crate::spike::pack::Pack;

const FIX: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/src/tts/fixtures/");

pub(super) fn pack() -> Option<Pack> {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/voice/supertonic-3/tts.llpk"
    );
    match std::fs::read(path) {
        Ok(b) => Some(Pack::read(b).expect("the pack reads")),
        Err(_) => {
            eprintln!("tts: no {path} (cargo ml-pack tts): skipped");
            None
        }
    }
}

fn bin(name: &str) -> Vec<f32> {
    let b = std::fs::read(format!("{FIX}{name}")).unwrap();
    b.as_chunks::<4>()
        .0
        .iter()
        .map(|c| f32::from_le_bytes(*c))
        .collect()
}

/// (largest difference, rms of the difference over the reference's rms).
pub(super) fn diff(got: &[f32], want: &[f32]) -> (f32, f32) {
    assert_eq!(got.len(), want.len());
    let (mut max, mut e, mut r) = (0f32, 0f64, 0f64);
    for (a, b) in got.iter().zip(want) {
        max = max.max((a - b).abs());
        e += ((a - b) as f64).powi(2);
        r += (*b as f64).powi(2);
    }
    (max, (e / r.max(1e-30)).sqrt() as f32)
}

fn cases() -> Vec<serde_json::Value> {
    let text = std::fs::read_to_string(format!("{FIX}index.json")).unwrap();
    serde_json::from_str::<serde_json::Value>(&text)
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

/// `[c][t]` (ONNX's layout) to `[t][c]`.
fn rows(x: &[f32], c: usize) -> Vec<f32> {
    let t = x.len() / c;
    let mut out = vec![0f32; x.len()];
    for ci in 0..c {
        for ti in 0..t {
            out[ti * c + ci] = x[ci * t + ti];
        }
    }
    out
}

fn weights(p: &Pack) -> &[u8] {
    &p.bytes[p.header.data_at..]
}

#[test]
fn text_ids_match_the_reference() {
    let Some(p) = pack() else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    for c in cases() {
        let want: Vec<i32> = c["ids"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_i64().unwrap() as i32)
            .collect();
        let prepared = text::prepare(c["text"].as_str().unwrap(), &m.nfkd);
        assert_eq!(prepared, c["prepared"].as_str().unwrap());
        assert_eq!(m.ids(c["text"].as_str().unwrap()), want);
    }
}

/// Each graph alone on the CPU against ONNX Runtime's output for the same input.
#[test]
fn cpu_graphs_match_the_reference_runtime() {
    let Some(p) = pack() else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let nm = Names { header: &m.header };
    for (ci, c) in cases().iter().enumerate() {
        let mut b = CpuBackend {
            weights: weights(&p),
            arena: vec![],
        };
        m.init(&mut b);
        let text = c["text"].as_str().unwrap();
        let style = c["style"].as_str().unwrap();
        let ids = m.ids(text);
        let n = ids.len() as u32;
        let mut pl = Plan::new(m.load.size);
        let fr = plan::front(&mut pl, &nm, &m.fixed, n);
        let (te, dp) = m.embed(&ids);
        let (_, ttl, sdp) = m.style(style).unwrap();
        b.ensure(pl.top);
        b.write(fr.dp_x + 64, &dp);
        b.write(fr.te_x, &te);
        b.write(fr.style, ttl);
        b.run(&pl.ops);
        let enc = b.arena[fr.dp_x as usize..fr.dp_x as usize + 64].to_vec();
        let conv = b.arena[fr.dp_c as usize..fr.dp_c as usize + 64].to_vec();
        let d = m.duration(&enc, &conv, sdp);
        let want_d = c["duration"].as_f64().unwrap() as f32;
        eprintln!("case {ci}: duration {d} vs {want_d}");
        assert!(
            (d - want_d).abs() < 1e-4 * want_d.max(1.0),
            "duration {d} vs {want_d}"
        );
        let emb = &b.arena[fr.text_emb as usize..(fr.text_emb + n * 256) as usize];
        let want = rows(&bin(c["textEmb"].as_str().unwrap()), 256);
        let (max, rel) = diff(emb, &want);
        eprintln!("case {ci}: text_emb max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-4, "text_emb rel {rel}");
        // The vector field from the reference's text encoding, one step, then all six.
        b.write(fr.text_emb, &want);
        let f = c["frames"].as_u64().unwrap() as u32;
        pl.ops.clear();
        let bk = plan::back(&mut pl, &nm, &m.fixed, &fr, n, f);
        b.ensure(pl.top);
        let noise = rows(&bin(c["noise"].as_str().unwrap()), 144);
        b.write(bk.lat, &noise);
        let flows: Vec<usize> = pl
            .ops
            .iter()
            .enumerate()
            .filter(|(_, o)| matches!(o, Op::Flow { .. }))
            .map(|(i, _)| i)
            .collect();
        b.run(&pl.ops[..=flows[0]]);
        let lat = |b: &CpuBackend| b.arena[bk.lat as usize..(bk.lat + f * 144) as usize].to_vec();
        let (max, rel) = diff(&lat(&b), &rows(&bin(c["step0"].as_str().unwrap()), 144));
        eprintln!("case {ci}: step 0 max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-4, "step 0 rel {rel}");
        b.run(&pl.ops[flows[0] + 1..=flows[plan::STEPS - 1]]);
        let (max, rel) = diff(&lat(&b), &rows(&bin(c["latent"].as_str().unwrap()), 144));
        eprintln!("case {ci}: six steps max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-3, "latent rel {rel}");
        // The vocoder from the reference's latent.
        b.write(bk.lat, &rows(&bin(c["latent"].as_str().unwrap()), 144));
        b.run(&pl.ops[flows[plan::STEPS - 1] + 1..]);
        let wav = &b.arena[bk.wav as usize..(bk.wav + f * 6 * 512) as usize];
        let (max, rel) = diff(wav, &bin(c["wav"].as_str().unwrap()));
        eprintln!("case {ci}: wav max {max:.2e} rel {rel:.2e}");
        assert!(rel < 1e-3, "wav rel {rel}");
    }
}

/// A native device (Metal here), or none (a machine without a GPU: the GPU checks say so and pass).
pub(super) fn gpu(p: &Pack) -> Option<gpu::GpuBackend> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        ..Default::default()
    }))
    .ok();
    let Some(adapter) = adapter else {
        eprintln!("tts: no GPU: skipped");
        return None;
    };
    let (d, q) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    let gpu_bytes = meta_num(&p.header.meta, "gpu_bytes").unwrap() as u64;
    let b = pollster::block_on(gpu::GpuBackend::new(d, q, gpu_bytes));
    b.upload(0, &weights(p)[..gpu_bytes as usize]);
    Some(b)
}

/// The GPU's line against the CPU's: each program's outputs within float rounding of each other.
#[test]
fn gpu_matches_cpu() {
    let Some(p) = pack() else { return };
    let Some(mut g) = gpu(&p) else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let mut c = CpuBackend {
        weights: weights(&p),
        arena: vec![],
    };
    m.init(&mut c);
    m.init(&mut g);
    let fx = &cases()[0];
    let text = fx["text"].as_str().unwrap();
    let style = fx["style"].as_str().unwrap();
    let now = || 0.0;
    let (wc, tc) = pollster::block_on(speak(&m, &mut c, text, style, 1.0, &now)).unwrap();
    let (wg, tg) = pollster::block_on(speak(&m, &mut g, text, style, 1.0, &now)).unwrap();
    eprintln!(
        "duration cpu {} gpu {}; frames {} {}",
        tc.duration, tg.duration, tc.frames, tg.frames
    );
    assert_eq!(tc.frames, tg.frames);
    let (max, rel) = diff(&wg, &wc);
    eprintln!(
        "gpu vs cpu wav: max {max:.2e} rel {rel:.2e}; {} dispatches",
        g.dispatches
    );
    assert!(rel < 1e-3, "gpu vs cpu rel {rel}");
    let (max, rel) = diff(&wg, &bin(fx["wav"].as_str().unwrap()));
    eprintln!("gpu vs reference wav: max {max:.2e} rel {rel:.2e}");
    assert!(rel < 1e-3, "gpu vs reference rel {rel}");
    // The same line again on the same device: the same samples.
    let (again, _) = pollster::block_on(speak(&m, &mut g, text, style, 1.0, &now)).unwrap();
    assert!(
        again == wg,
        "the GPU gave different samples for the same line"
    );
}

// ---- check:voice (tools/voice/check.mjs) as a cargo test ----

const LINES: [&str; 3] = [
    "Hello there!",
    "I'm so hungry, I could eat a whole pizza by myself.",
    "What a lovely garden. I should water the roses before it gets dark.",
];
/// Our runtime's samples for `LINES` as Arlo, then line 2 as a child, on the CPU path (SHA-256 of the f32 bytes,
/// first 12 hex digits; the CPU's maths is `libm`'s, so they hold on every machine). Re-blessed once (the first
/// were ONNX Runtime's: `f9ec54c85ba9`, `4eff218932c5`, `454ef4ab922f`, `573822a4f37d`); update only on purpose (a new
/// model, noise, steps, shaping or phonemizer rule).
const GOLDEN: [&str; 4] = [
    "2d5579d75253",
    "566dcd779336",
    "21bec4192057",
    "4a4c0f726c70",
];

fn voice_of(style: &str, pitch: f32, depth: f32, speed: f64) -> Voice {
    Voice {
        style: style.into(),
        pitch,
        depth,
        speed,
    }
}

fn g2p() -> Option<voice::G2p> {
    use std::io::Read;
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../web/public/voice/en-us.lexz"
    );
    let Ok(f) = std::fs::File::open(path) else {
        eprintln!("tts: no {path} (cargo fetch-voice): skipped");
        return None;
    };
    let mut tsv = String::new();
    flate2::read::GzDecoder::new(f)
        .read_to_string(&mut tsv)
        .unwrap();
    Some(voice::G2p::new(voice::Lexicon::parse(&tsv)))
}

fn hash(x: &[f32]) -> String {
    use sha2::Digest;
    let bytes: Vec<u8> = x.iter().flat_map(|v| v.to_le_bytes()).collect();
    sha2::Sha256::digest(&bytes)
        .iter()
        .take(6)
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

/// Mean spectral centroid (Hz) of the loud frames, by a direct DFT (as check.mjs).
fn centroid(x: &[f32]) -> f64 {
    let n = 512;
    let (mut sum, mut count) = (0.0, 0);
    let mut at = 0;
    while at + n <= x.len() {
        let frame = &x[at..at + n];
        at += n * 2;
        if rms(frame) < 0.02 {
            continue;
        }
        let (mut num, mut den) = (0.0, 0.0);
        for k in 1..n / 2 {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, &f) in frame.iter().enumerate() {
                let v = f as f64
                    * (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / n as f64).cos());
                let a = 2.0 * std::f64::consts::PI * (k * i) as f64 / n as f64;
                re += v * a.cos();
                im += v * a.sin();
            }
            let mag = re.hypot(im);
            num += mag * k as f64 * voice::SAMPLE_RATE as f64 / n as f64;
            den += mag;
        }
        sum += num / den;
        count += 1;
    }
    sum / count as f64
}

/// What check.mjs checks, on our runtime: the same samples every time and in a fresh session, the golden samples
/// (CPU), every style speaking, the voice controls, the dictionary, silence trimmed. The GPU (when there is one)
/// makes the lines and is held to the CPU's within float rounding.
#[test]
fn check_voice() {
    let (Some(p), Some(g2p)) = (pack(), g2p()) else {
        return;
    };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let clock = std::time::Instant::now();
    let now = || clock.elapsed().as_secs_f64() * 1000.0;
    let mut cpu = CpuBackend {
        weights: weights(&p),
        arena: vec![],
    };
    m.init(&mut cpu);
    let mut gpus = [gpu(&p), gpu(&p)];
    for g in gpus.iter_mut().flatten() {
        m.init(g);
    }
    let mut say_cpu = |text: &str, v: &Voice| {
        pollster::block_on(synthesize(&m, &mut cpu, &g2p, text, v, &now)).unwrap()
    };
    let arlo = voice_of("M1", 1.0, 1.0, 1.0);
    let child = voice_of("F1", 1.3, 1.08, 1.04);
    let cases: Vec<(&str, Voice)> = LINES
        .iter()
        .map(|l| (*l, arlo.clone()))
        .chain([(LINES[1], child.clone())])
        .collect();
    let golden: Vec<Vec<f32>> = cases.iter().map(|(l, v)| say_cpu(l, v).samples).collect();
    let hashes: Vec<String> = golden.iter().map(|x| hash(x)).collect();
    if GOLDEN[0] == "PENDING" {
        eprintln!("voice: golden samples not pinned yet: {hashes:?}");
    } else {
        assert_eq!(
            hashes, GOLDEN,
            "the CPU's samples changed (update GOLDEN only on purpose)"
        );
        eprintln!("voice: matches the golden samples (CPU)");
    }
    // Lines from here on: the GPU if there is one (two sessions), else the CPU.
    let [first, second] = &mut gpus;
    let mut say = |text: &str, v: &Voice, fresh: bool| -> Line {
        match (first.as_mut(), second.as_mut()) {
            (Some(a), Some(b)) => pollster::block_on(synthesize(
                &m,
                if fresh { b } else { a },
                &g2p,
                text,
                v,
                &now,
            ))
            .unwrap(),
            _ => pollster::block_on(synthesize(
                &m,
                &mut CpuBackend {
                    weights: weights(&p),
                    arena: cpu_arena(&m, &p),
                },
                &g2p,
                text,
                v,
                &now,
            ))
            .unwrap(),
        }
    };
    for ((l, v), want) in cases.iter().zip(&golden) {
        let a = say(l, v, false);
        let t = now();
        let b = say(l, v, false);
        let ms = now() - t;
        let c = say(l, v, true);
        assert!(a.samples == b.samples, "\"{l}\" differs between two runs");
        assert!(
            a.samples == c.samples,
            "\"{l}\" differs between two sessions"
        );
        assert!(rms(&a.samples) > 0.01, "\"{l}\" is silent");
        assert_eq!(a.samples.len(), want.len(), "\"{l}\": GPU and CPU lengths");
        let (_, rel) = diff(&a.samples, want);
        assert!(rel < 1e-3, "\"{l}\": GPU vs CPU rel {rel}");
        let secs = a.samples.len() as f64 / voice::SAMPLE_RATE as f64;
        eprintln!(
            "voice: {}: {secs:.2} s of audio in {ms:.0} ms ({:.1}x real time), identical every time, GPU vs CPU {rel:.1e} [{}]  {l}",
            v.style,
            secs / (ms / 1000.0),
            hash(&a.samples)
        );
    }
    let plain = |style: &str| voice_of(style, 1.0, 1.0, 1.0);
    let mut pitches = vec![];
    for id in STYLE_IDS {
        let x = say(LINES[2], &plain(id), false).samples;
        assert!(rms(&x) > 0.01, "voice {id} is silent");
        pitches.push(format!("{id} {:.0} Hz", voice::dsp::median_pitch(&x)));
    }
    eprintln!("voice: median pitch: {}", pitches.join(", "));
    let base = say(LINES[1], &arlo, false).samples;
    let lows: Vec<Vec<f32>> = LINES
        .iter()
        .map(|l| say(l, &voice_of("M1", 0.85, 1.0, 1.0), false).samples)
        .collect();
    let mut ratios: Vec<f32> = lows
        .iter()
        .zip(&golden)
        .map(|(x, g)| voice::dsp::median_pitch(x) / voice::dsp::median_pitch(g))
        .collect();
    ratios.sort_by(f32::total_cmp);
    let ratio = ratios[ratios.len() / 2];
    assert!(
        lows[1] != base && ratio < 0.93,
        "pitch 0.85 should lower the pitch (median ratio {ratio:.2}: {ratios:?})"
    );
    assert!(
        (lows[1].len() as f32 - base.len() as f32).abs() <= 0.05 * base.len() as f32,
        "pitch should not change the timing"
    );
    let fast = say(LINES[1], &voice_of("M1", 1.0, 1.0, 1.25), false).samples;
    assert!(
        (fast.len() as f32) < base.len() as f32 * 0.85,
        "a faster voice should be shorter"
    );
    let ada = say(LINES[1], &plain("F1"), false).samples;
    let large = say(LINES[1], &voice_of("F1", 1.0, 0.88, 1.0), false).samples;
    let (ca, cl) = (centroid(&ada), centroid(&large));
    assert!(
        cl < ca * 0.95,
        "a larger voice should sound darker ({ca:.0} Hz to {cl:.0} Hz)"
    );
    assert!(
        (large.len() as f32 - ada.len() as f32).abs() <= 0.05 * ada.len() as f32,
        "depth should not change the timing"
    );
    let unknown: Vec<String> = LINES.iter().flat_map(|l| g2p.unknown_words(l)).collect();
    assert!(
        unknown.is_empty(),
        "the dictionary does not know {unknown:?} (a broken en-us.lexz?)"
    );
    assert!(
        g2p.line("…", voice::VoiceParams::default()).text.is_empty(),
        "text without words should give nothing to say"
    );
    assert!(
        say("", &arlo, false).samples.is_empty(),
        "empty text should give no samples"
    );
    let peak = base.iter().fold(0f32, |m, x| m.max(x.abs()));
    let onset = base.iter().position(|v| v.abs() > 0.05 * peak).unwrap_or(0);
    assert!(
        onset as f32 <= 0.1 * voice::SAMPLE_RATE as f32,
        "speech starts after {:.2} s: silence not trimmed",
        onset as f32 / voice::SAMPLE_RATE as f32
    );
    eprintln!(
        "voice: line pitch x{ratio:.2} at x0.85 (median of {ratios:?}), speed and depth work; speech starts at {:.2} s",
        onset as f32 / voice::SAMPLE_RATE as f32
    );
}

/// A CPU arena with the persistent tensors made (the CPU-only fallback of `check_voice`).
fn cpu_arena(m: &Model, p: &Pack) -> Vec<f32> {
    let mut b = CpuBackend {
        weights: weights(p),
        arena: vec![],
    };
    m.init(&mut b);
    b.arena
}

/// Where a line's GPU time goes, natively (`-- --ignored --nocapture profile`): each op of a 3 s line's front, one
/// flow step and the vocoder, alone, summed by kind (the flow step's times six).
#[test]
#[ignore]
fn profile_native() {
    let Some(p) = pack() else { return };
    let Some(mut g) = gpu(&p) else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    m.init(&mut g);
    let nm = Names { header: &m.header };
    let (n, f) = (70, 43);
    let mut pl = Plan::new(m.load.size);
    let fr = plan::front(&mut pl, &nm, &m.fixed, n);
    let front = pl.ops.clone();
    pl.ops.clear();
    plan::back(&mut pl, &nm, &m.fixed, &fr, n, f);
    g.ensure(pl.top);
    let flows: Vec<usize> = pl
        .ops
        .iter()
        .enumerate()
        .filter(|(_, o)| matches!(o, Op::Flow { .. }))
        .map(|(i, _)| i)
        .collect();
    let pre = &pl.ops[..flows[0] + 1];
    let step_at = pl.ops[..flows[0]]
        .iter()
        .rposition(|o| matches!(o, Op::Gemm(g) if g.k == plan::LATENT))
        .unwrap();
    let parts = [
        ("front", &front[..], 1.0),
        ("ve setup", &pre[..step_at], 1.0),
        ("ve step", &pl.ops[step_at..=flows[0]], plan::STEPS as f64),
        ("vocoder", &pl.ops[flows[plan::STEPS - 1] + 1..], 1.0),
    ];
    let clock = std::time::Instant::now();
    let now = || clock.elapsed().as_secs_f64() * 1000.0;
    let mut total = 0.0;
    for (name, ops, times) in parts {
        let t = g.profile(ops, 20, &now);
        let mut kinds: Vec<(String, f64, usize)> = vec![];
        for (op, ms) in ops.iter().zip(&t) {
            let k = match op {
                Op::Gemm(g) => format!("gemm {}x{}", g.k, g.n),
                o => format!("{o:?}")
                    .split([' ', '{'])
                    .next()
                    .unwrap()
                    .to_string(),
            };
            match kinds.iter_mut().find(|e| e.0 == k) {
                Some(e) => {
                    e.1 += ms;
                    e.2 += 1
                }
                None => kinds.push((k, *ms, 1)),
            }
        }
        kinds.sort_by(|a, b| b.1.total_cmp(&a.1));
        let sum: f64 = t.iter().sum::<f64>() * times;
        total += sum;
        eprintln!("{name}: {sum:.2} ms ({} ops x{times})", ops.len());
        for (k, ms, c) in kinds {
            eprintln!(
                "  {k}: {:.3} ms x{c} ({:.1} us each)",
                ms * times,
                ms * 1000.0 / c as f64
            );
        }
    }
    eprintln!(
        "total {total:.1} ms for {:.2} s of audio",
        f as f64 * 3072.0 / 44100.0
    );
}

/// A long line (the bench's longest): the GPU's samples against the CPU's.
#[test]
#[ignore]
fn long_line_gpu_vs_cpu() {
    let (Some(p), Some(g2p)) = (pack(), g2p()) else {
        return;
    };
    let Some(mut g) = gpu(&p) else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let mut c = CpuBackend {
        weights: weights(&p),
        arena: vec![],
    };
    m.init(&mut c);
    m.init(&mut g);
    let text = "I met the new neighbours this morning. They have two dogs and a little boy who loves trains. We talked about the weather, the bakery on the corner and the school. I think we'll get along just fine. Maybe I'll bring them a cake on Sunday.";
    let v = voice_of("F5", 1.0, 1.0, 1.05);
    let now = || 0.0;
    let a = pollster::block_on(synthesize(&m, &mut c, &g2p, text, &v, &now)).unwrap();
    let b = pollster::block_on(synthesize(&m, &mut g, &g2p, text, &v, &now)).unwrap();
    eprintln!(
        "cpu {} samples, duration {} frames {}; gpu {} samples duration {} frames {}",
        a.samples.len(),
        a.timing.duration,
        a.timing.frames,
        b.samples.len(),
        b.timing.duration,
        b.timing.frames
    );
    let (_, rel) = diff(&b.samples, &a.samples);
    assert!(rel < 1e-3, "long line: gpu vs cpu rel {rel}");
}

/// Every op of a long text's and a long latent's plans stays inside the arena they ask for (the CPU path is bounds
/// checked; the GPU would read and write past it silently).
#[test]
fn plans_fit_their_arena() {
    let Some(p) = pack() else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let nm = Names { header: &m.header };
    for (n, f) in [(400, 2), (3, 40)] {
        let mut b = CpuBackend {
            weights: weights(&p),
            arena: vec![],
        };
        m.init(&mut b);
        let mut pl = Plan::new(m.load.size);
        let fr = plan::front(&mut pl, &nm, &m.fixed, n);
        plan::back(&mut pl, &nm, &m.fixed, &fr, n, f);
        b.arena.resize(pl.top as usize, 0.0);
        b.run(&pl.ops);
        assert!(
            b.arena.iter().all(|v| v.is_finite()),
            "n {n} f {f}: a value not finite"
        );
    }
}

#[test]
#[ignore]
fn arena_sizes() {
    let Some(p) = pack() else { return };
    let m = Model::new(p.header.clone(), &p.bytes, 0).unwrap();
    let nm = Names { header: &m.header };
    for (n, f) in [(21, 20), (70, 43), (237, 195)] {
        let mut pl = Plan::new(m.load.size);
        let fr = plan::front(&mut pl, &nm, &m.fixed, n);
        let front = pl.top;
        plan::back(&mut pl, &nm, &m.fixed, &fr, n, f);
        let most = pl
            .ops
            .iter()
            .filter_map(|o| {
                if let Op::Gemm(g) = o {
                    Some(gpu::splits(g.rows, g.k, g.n) * g.rows * g.n)
                } else {
                    None
                }
            })
            .filter(|&x| x > 0)
            .max()
            .unwrap();
        eprintln!(
            "n {n} f {f}: load {:.1} MB, front {:.1} MB, line {:.1} MB, partials {:.1} MB",
            m.load.top as f64 * 4e-6,
            front as f64 * 4e-6,
            pl.top as f64 * 4e-6,
            most as f64 * 4e-6
        );
    }
}

/// The GEMM kernels on the vector field's and the vocoder's shapes (`-- --ignored --nocapture gemm_kernels`).
#[test]
#[ignore]
fn gemm_kernels() {
    use plan::{Act, Gemm};
    let Some(p) = pack() else { return };
    let Some(mut g) = gpu(&p) else { return };
    let nm = Names { header: &p.header };
    let clock = std::time::Instant::now();
    let now = || clock.elapsed().as_secs_f64() * 1000.0;
    let w1 = nm.wt("ve:vector_field.main_blocks.0.convnext.0.pwconv1");
    let w2 = nm.wt("ve:vector_field.main_blocks.0.convnext.0.pwconv2");
    let w3 = nm.wt("ve:vector_field.main_blocks.3.attn.out_fc.linear");
    g.ensure(4 << 20);
    for rows in [86u32, 200, 258] {
        for (k, n, w) in [(512u32, 2048u32, w1), (2048, 512, w2), (512, 512, w3)] {
            let op = Op::Gemm(Gemm {
                x: 0,
                xs: k,
                conv: None,
                rows,
                k,
                n,
                w,
                bias: None,
                act: Act::None,
                out: 2 << 20,
                os: n,
                residual: false,
                gamma: None,
                add: None,
            });
            let mut line = format!("rows {rows} {k}x{n}:");
            let ms = g.profile(&[op], 50, &now)[0];
            let macs = (rows * k * n) as f64;
            line += &format!(
                "  {:.0} us ({:.0} GMAC/s, {} splits)",
                ms * 1000.0,
                macs / ms / 1e6,
                gpu::splits(rows, k, n)
            );
            eprintln!("{line}");
        }
    }
}
