//! The device test (`web/src/talk/devices.svelte.ts`): whether the language model and the voices run fast enough and
//! right on this computer. See the TS file's header for what it measures and why.
//!
//! The pure parts (reports and their storage, which device the model runs on, the verdict, what a report means for
//! the settings, the five prompts, the pieces a line is spoken in) are plain functions. The run is generic over an
//! `Env` (the services, the clock and the frame watch in the game; a fake in the tests), so the same steps run in
//! both. Results are kept per model version, voice model, GPU and device, under the same `localStorage` keys as the
//! TS client (`littlelives.deviceTests.5`), so both clients read each other's.

use crate::llm::generate::Stop;
use crate::schedule::Device;
use crate::service::{Ask, Clip, GenResult, SAMPLE_RATE, VOICE_MODEL_ID, VoiceParams};
use client_media::llm_chat::{GenParams, MODEL};
use client_media::talk_clean::{CleanOptions, clean_line};
use client_media::talk_prompt::{
    BuiltMessages, LineEvent, Partner, Persona, Situation, SocialPhase, TalkText, build_messages,
};
use serde::{Deserialize, Serialize};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::future::Future;

/// Time the model has to write a line, ms (speech is made after); cut short, it keeps the sentences finished.
pub const WRITE_MS: f64 = 3500.0;
/// Tokens a line may take: five short sentences.
pub const LINE_TOKENS: f64 = 160.0;
/// Where a line ends: its closing quote, which is not said.
pub const LINE_STOPS: [&str; 3] = ["\"", "\u{201c}", "\u{201d}"];
/// A line must be written and spoken within this.
const LINE_MS: f64 = WRITE_MS;
/// Speech alone must be made within this (the voice speed test's "ok").
const SPEECH_MS: f64 = 3000.0;
/// A line's speech must be made faster than it plays, so its next piece is ready in time.
const MAX_RTF: f64 = 1.0;
const MIN_PIECE: usize = 20;

/// Version 5: results are kept per language model, voice model, GPU and device; version 4's were all on the GPU, older
/// ones are dropped.
pub const KEY: &str = "littlelives.deviceTests.5";
const GPU_ONLY_KEY: &str = "littlelives.deviceTests.4";
const OLD_KEYS: [&str; 3] = [
    "littlelives.deviceTests",
    "littlelives.deviceTests.2",
    "littlelives.deviceTests.3",
];

fn voice() -> VoiceParams {
    VoiceParams {
        style: "M1".into(),
        pitch: 1.0,
        depth: 1.0,
        speed: 1.0,
    }
}

/// Said in place of a line that did not pass, one for each length asked (1 to 5 sentences), so speech is still
/// timed on a line of the length asked.
const STAND_INS: [&str; 5] = [
    "I'm so hungry, I could eat a whole pizza by myself.",
    "What a lovely garden. I should water the roses before it gets dark.",
    "Dinner smells great tonight. I think I'll add a little more garlic. Tom will love it.",
    "Long day at work. I just want to sit down for a minute. Maybe read a book. Then bed, I think.",
    "Morning already? I barely slept. The coffee had better be strong. I have a meeting at nine. Wish me luck.",
];

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TestResult {
    /// It loaded and ran (`error` otherwise).
    pub ran: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub load_ms: f64,
    /// Reading the first prompt (nothing cached) and the others (persona cached), ms (median).
    pub prefill_ms: f64,
    pub prefill_cached_ms: f64,
    /// Writing speed, tokens per second (median).
    pub tok_per_s: f64,
    /// Writing a line, making its first piece's speech, and from asking for a line to having that, ms (median).
    pub write_ms: f64,
    pub speech_ms: f64,
    pub line_ms: f64,
    /// Time to make a whole line's speech over its length (median; above 1 the next piece comes late).
    pub speech_rtf: f64,
    /// Sentences a line had (mean), and lines cut short by `WRITE_MS`.
    pub sentences: f64,
    pub cut: u32,
    /// Frame times while working, ms: median and 95th percentile.
    pub frame_p50: f64,
    pub frame_p95: f64,
    /// Logits that were not numbers (a broken model or runtime).
    pub non_finite: bool,
    /// Lines that passed `cleanLine`, of those written.
    pub clean: u32,
    pub written: u32,
    /// No samples that are not numbers.
    pub voice_ok: bool,
    /// Right: ran, numbers fine, most lines clean, voices fine.
    pub ok: bool,
    pub lines: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceReport {
    pub model: String,
    pub gpu: String,
    /// Where the model ran.
    pub device: String,
    pub date: String,
    /// Frame times with nothing running, ms.
    pub idle_p50: f64,
    pub idle_p95: f64,
    pub result: TestResult,
    /// Right, frames smooth and lines in time: the model writes residents' lines.
    pub usable: bool,
    /// Speech alone is fast enough (else voices are off).
    pub voices_ok: bool,
}

/// `localStorage`, as far as the test needs it (the game's `client_web::storage::Local`).
pub trait Store {
    fn get(&self, key: &str) -> Option<String>;
    fn set(&mut self, key: &str, value: String);
    fn remove(&mut self, key: &str);
}

/// The reports on file: the old keys dropped, version 4's (all on the GPU) moved to version 5 under `|gpu`.
pub fn read_reports(store: &mut dyn Store) -> BTreeMap<String, DeviceReport> {
    for k in OLD_KEYS {
        store.remove(k);
    }
    if let Some(old) = store.get(GPU_ONLY_KEY) {
        store.remove(GPU_ONLY_KEY);
        if store.get(KEY).is_none()
            && let Ok(old) = serde_json::from_str::<BTreeMap<String, serde_json::Value>>(&old)
        {
            let moved: BTreeMap<String, serde_json::Value> = old
                .into_iter()
                .map(|(k, mut r)| {
                    if let Some(o) = r.as_object_mut() {
                        o.insert("device".into(), "gpu".into());
                    }
                    (format!("{k}|gpu"), r)
                })
                .collect();
            store.set(KEY, serde_json::to_string(&moved).unwrap_or_default());
        }
    }
    store
        .get(KEY)
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// What the device test shows and keeps (`deviceTest`).
#[derive(Default)]
pub struct DeviceTest {
    pub running: bool,
    /// What it is doing now, and how far it is, 0..1.
    pub step: String,
    pub progress: f64,
    /// Asked to stop (`stop_device_test`).
    pub stopping: bool,
    /// The GPU's name ("none" without one; "" until known: results are kept per GPU).
    pub gpu: String,
    /// Results by model version, voice model, GPU and device (`report_key`).
    pub reports: BTreeMap<String, DeviceReport>,
    /// Stopped this session: not started again on its own.
    pub stopped: bool,
}

/// Where the result for this computer on `device` is kept: per model version, voice model, GPU and device.
pub fn report_key(gpu: &str, device: Device) -> String {
    format!(
        "{}|{VOICE_MODEL_ID}|{gpu}|{}",
        MODEL.version,
        device.as_str()
    )
}

impl DeviceTest {
    /// The result on this computer with the model on `device`, if it was tested.
    pub fn report_for(&self, device: Device) -> Option<&DeviceReport> {
        self.reports.get(&report_key(&self.gpu, device))
    }

    /// Where the model runs under the setting (`None`: Auto): the player's choice, or Auto's: the graphics card unless
    /// there is none with WebGPU or the test found it wanting, then the processor.
    pub fn llm_device(&self, setting: Option<Device>) -> Device {
        if let Some(d) = setting {
            return d;
        }
        let gpu = self.report_for(Device::Gpu);
        if self.gpu == "none" || gpu.is_some_and(|g| !g.usable) {
            Device::Cpu
        } else {
            Device::Gpu
        }
    }

    /// The result where the model runs, if it was tested.
    pub fn report(&self, setting: Option<Device>) -> Option<&DeviceReport> {
        self.report_for(self.llm_device(setting))
    }

    /// Whether the test found the model usable here.
    pub fn usable_here(&self, setting: Option<Device>) -> bool {
        self.report(setting).is_some_and(|r| r.usable)
    }

    /// Keeps a report for this computer.
    fn save(&mut self, store: &mut dyn Store, r: DeviceReport) -> DeviceReport {
        let device = if r.device == "cpu" {
            Device::Cpu
        } else {
            Device::Gpu
        };
        self.reports
            .insert(report_key(&self.gpu, device), r.clone());
        store.set(
            KEY,
            serde_json::to_string(&self.reports).unwrap_or_default(),
        );
        r
    }
}

/// Firefox's WebGPU is much slower for these models on macOS (2026-10-18: 9.7 tokens a second, 3.5-4.5 s a line,
/// against 160-170 and 0.38-0.42 s in Chromium), so a test there that wrote the right text and was still too slow is
/// the browser, not the computer. Says so (appended to the reason, or "").
pub fn browser_hint(r: &DeviceReport, user_agent: &str) -> &'static str {
    let firefox_on_mac = user_agent.contains("Firefox/") && user_agent.contains("Macintosh");
    if r.device == "gpu" && r.result.ran && r.result.ok && firefox_on_mac {
        " Firefox's WebGPU is the slow part: Chrome, Edge or Safari run it in under a second a line."
    } else {
        ""
    }
}

/// What Settings says of the test where the model runs (`deviceText`, not while it runs): the last report, or why
/// there is none.
pub fn device_text(t: &DeviceTest, setting: Option<Device>, user_agent: &str) -> String {
    let Some(r) = t.report(setting) else {
        return if t.stopped {
            "Test stopped. Until it has run, residents say hand-written lines."
        } else {
            "Not tested here yet: it tests itself when chosen."
        }
        .into();
    };
    let x = &r.result;
    let on = if r.device == "cpu" {
        "On the processor"
    } else {
        "On the graphics card"
    };
    if r.usable {
        return format!(
            "{on}: {:.2} s from asking for a line to hearing it.",
            x.line_ms / 1000.0
        );
    }
    // (Lines cut short at the writer's time limit don't pass as lines: too slow, not wrong.)
    let fault = if x.ok {
        ""
    } else if x.cut * 2 >= x.written {
        ", most cut short"
    } else {
        " (wrong text)"
    };
    let why = if x.ran {
        format!("{:.1} s a line{fault}.", x.line_ms / 1000.0)
    } else if x.error.as_deref() == Some("no WebGPU here") {
        "No WebGPU here.".into()
    } else {
        "It couldn't load.".into()
    };
    format!(
        "{on} it doesn't run well enough here, so residents say hand-written lines. {why}{}",
        browser_hint(r, user_agent)
    )
}

/// What a report means for the settings.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TalkSettings {
    pub voices: bool,
    /// "llm" or "lines".
    pub voice_writer: String,
}

/// Not usable switches the model's lines off (back to hand-written ones); speech too slow switches voices off.
/// Returns the toast to show once and for how long (ms), if any.
pub fn apply_report(
    r: &DeviceReport,
    s: &mut TalkSettings,
    user_agent: &str,
) -> Option<(String, u32)> {
    if !r.voices_ok && r.result.ran {
        s.voices = false;
        s.voice_writer = "lines".into();
        return Some((
            "Resident voices are off: this computer makes speech too slowly for them.".into(),
            7000,
        ));
    }
    if !r.usable && s.voice_writer == "llm" {
        s.voice_writer = "lines".into();
        let hint = browser_hint(r, user_agent);
        let place = if r.device == "gpu" {
            "on the graphics card"
        } else {
            "on the processor"
        };
        let text = if r.result.ran || r.device == "cpu" {
            format!(
                "{} doesn't run well enough {place} here: residents say hand-written lines.{hint}",
                MODEL.label
            )
        } else {
            format!(
                "{} on the graphics card needs WebGPU: residents say hand-written lines.",
                MODEL.label
            )
        };
        return Some((text, if hint.is_empty() { 7000 } else { 9000 }));
    }
    None
}

/// Five moments to write lines for, asking for 1 to 5 sentences (one persona, so its state is cached after the first;
/// also the settings' sample).
pub fn test_prompts(text: &TalkText) -> Vec<Option<BuiltMessages>> {
    let person = text
        .people
        .get("youngAdult")
        .and_then(|p| p.get("female"))
        .cloned()
        .unwrap_or_else(|| "a young woman".into());
    let persona = Persona {
        first: "Mia".into(),
        person,
        job: Some("Line cook (Culinary)".into()),
        school: None,
        personality: ["cheerful", "foodie"]
            .iter()
            .filter_map(|k| text.traits.get(*k))
            .filter(|s| !s.is_empty())
            .cloned()
            .collect(),
    };
    let base = Situation {
        when: "Tuesday evening".into(),
        place: "at home, in the kitchen".into(),
        feeling: vec!["happy".into()],
        nearby: vec!["fridge".into(), "dining table".into()],
        ..Situation::default()
    };
    let tom = |relation: &str| {
        Some(Partner {
            name: "Tom".into(),
            relation: relation.into(),
        })
    };
    let social = |s: &str, phase| LineEvent::Social {
        social: s.into(),
        phase,
        other: "Tom".into(),
    };
    let moments: [(Situation, LineEvent); 5] = [
        (
            base.clone(),
            LineEvent::Use {
                action: "cook a meal (stove)".into(),
            },
        ),
        (
            Situation {
                place: "in the garden".into(),
                partner: tom("good friend"),
                ..base.clone()
            },
            social("chat", SocialPhase::Start),
        ),
        (
            Situation {
                partner: tom("friend"),
                ..base.clone()
            },
            social("joke", SocialPhase::Good),
        ),
        (
            Situation {
                feeling: vec!["tired".into()],
                ..base.clone()
            },
            LineEvent::Thought {
                thought: "skipped".into(),
                subject: "work out".into(),
            },
        ),
        (
            Situation {
                place: "at home, in the living room".into(),
                ..base
            },
            LineEvent::Emotion {
                emotion: "inspired".into(),
            },
        ),
    ];
    moments
        .iter()
        .enumerate()
        .map(|(i, (s, e))| build_messages(text, &persona, s, e, &[], Some((i + 1) as f64)))
        .collect()
}

/// A line in the pieces it is spoken in: its sentences, short ones joined to the next (or the last)
/// (`speechPieces`, `web/src/voice/lines.ts`).
pub fn speech_pieces(text: &str) -> Vec<String> {
    let c: Vec<char> = text.chars().collect();
    let end = |x: char| matches!(x, '.' | '!' | '?' | '…');
    let (mut i, mut sentences) = (0, vec![]);
    while i < c.len() {
        if end(c[i]) {
            i += 1;
            continue;
        }
        let from = i;
        while i < c.len() && !end(c[i]) {
            i += 1;
        }
        let ends_from = i;
        while i < c.len() && end(c[i]) {
            i += 1;
        }
        // (Closing quotes and brackets belong to the sentence they close.)
        while i > ends_from && i < c.len() && matches!(c[i], '"' | '\'' | '”' | '’' | ')') {
            i += 1;
        }
        sentences.push(c[from..i].iter().collect::<String>());
    }
    if sentences.is_empty() {
        sentences.push(text.to_string());
    }
    let (mut pieces, mut piece): (Vec<String>, String) = (vec![], String::new());
    for s in sentences {
        let s = s.trim();
        if s.is_empty() {
            continue;
        }
        piece = if piece.is_empty() {
            s.to_string()
        } else {
            format!("{piece} {s}")
        };
        if piece.chars().count() >= MIN_PIECE {
            pieces.push(std::mem::take(&mut piece));
        }
    }
    if !piece.is_empty() {
        match pieces.last_mut() {
            Some(l) => *l = format!("{l} {piece}"),
            None => pieces.push(piece),
        }
    }
    pieces
}

/// The reply stopped mid-way (out of tokens or time), not at its end (`cutShort`).
pub fn cut_short(r: &GenResult) -> bool {
    matches!(r.stop, Stop::Length | Stop::Deadline)
}

fn sorted(xs: &[f64]) -> Vec<f64> {
    let mut v = xs.to_vec();
    v.sort_by(f64::total_cmp);
    v
}
pub fn median(xs: &[f64]) -> f64 {
    sorted(xs).get(xs.len() / 2).copied().unwrap_or(0.0)
}
pub fn percentile(xs: &[f64], p: f64) -> f64 {
    sorted(xs)
        .get(((xs.len() as f64 * p) as usize).min(xs.len().saturating_sub(1)))
        .copied()
        .unwrap_or(0.0)
}

/// What the run needs from the game: the services, the clock and the frame watch.
pub trait Env {
    /// The GPU's name ("none" without one).
    fn gpu_name(&mut self) -> impl Future<Output = String>;
    fn has_webgpu(&mut self) -> impl Future<Output = bool>;
    /// Resolves once models may start (not beside the game booting or loading).
    fn when_models_may_start(&mut self) -> impl Future<Output = ()>;
    /// The performance clock and the wall clock, ms; the date as ISO text.
    fn now(&self) -> f64;
    fn wall(&self) -> f64;
    fn iso_date(&self) -> String;
    fn sleep(&mut self, ms: f64) -> impl Future<Output = ()>;
    /// Starts and ends collecting frame times (ms).
    fn frames_begin(&mut self);
    fn frames_end(&mut self) -> Vec<f64>;
    fn unload_llm(&mut self);
    fn ensure_llm(&mut self, device: Device) -> impl Future<Output = Result<(), String>>;
    /// A reply, or None if it was skipped.
    fn generate(&mut self, ask: Ask) -> impl Future<Output = Result<Option<GenResult>, String>>;
    fn synthesize(
        &mut self,
        text: &str,
        v: &VoiceParams,
    ) -> impl Future<Output = Result<Clip, String>>;
}

fn step(t: &RefCell<DeviceTest>, s: &str) {
    t.borrow_mut().step = s.into();
}

/// Runs the test with the model on `device`; None if it was stopped (`stop_device_test`).
pub async fn run_device_test<E: Env>(
    env: &mut E,
    t: &RefCell<DeviceTest>,
    store: &mut dyn Store,
    text: &TalkText,
    device: Device,
) -> Result<Option<DeviceReport>, String> {
    if t.borrow().running {
        return Err("the device test is already running".into());
    }
    {
        let mut x = t.borrow_mut();
        x.running = true;
        x.stopping = false;
        x.progress = 0.0;
    }
    let r = run(env, t, store, text, device).await;
    {
        let mut x = t.borrow_mut();
        x.running = false;
        x.stopping = false;
        x.step.clear();
        x.progress = 0.0;
    }
    // The model loads again if its lines are used.
    env.unload_llm();
    r
}

/// Asked to stop: what it was doing fails, nothing is kept. The caller unloads the model (`LlmService::unload`).
pub fn stop_device_test(t: &RefCell<DeviceTest>) -> bool {
    let mut x = t.borrow_mut();
    if !x.running {
        return false;
    }
    x.stopping = true;
    x.step = "Stopping…".into();
    true
}

struct Stopped;

fn check(t: &RefCell<DeviceTest>) -> Result<(), Stopped> {
    if t.borrow().stopping {
        Err(Stopped)
    } else {
        Ok(())
    }
}

async fn run<E: Env>(
    env: &mut E,
    t: &RefCell<DeviceTest>,
    store: &mut dyn Store,
    text: &TalkText,
    device: Device,
) -> Result<Option<DeviceReport>, String> {
    let gpu = env.gpu_name().await;
    t.borrow_mut().gpu = gpu.clone();
    // Not beside the game booting or loading (its frames and the model's loading time would be theirs).
    env.when_models_may_start().await;
    step(t, "Measuring frames");
    env.frames_begin();
    env.sleep(1000.0).await;
    let idle = env.frames_end();
    // Smooth enough: the slow frames no worse than two and a half typical idle ones (or 40 ms).
    let smooth_limit = (median(&idle) * 2.5).max(40.0);
    let asks: Vec<BuiltMessages> = test_prompts(text).into_iter().flatten().collect();
    // Progress: loading counts as two lines' worth.
    let steps = (asks.len() + 2) as f64;
    let done = std::cell::Cell::new(0.0);
    let advance = |n: f64| {
        done.set(done.get() + n);
        t.borrow_mut().progress = (done.get() / steps).min(1.0);
    };
    let mut r = TestResult::default();
    let finish = |t: &RefCell<DeviceTest>,
                  store: &mut dyn Store,
                  env: &E,
                  r: TestResult,
                  usable: bool,
                  voices_ok: bool| {
        let rep = DeviceReport {
            model: MODEL.version.into(),
            gpu: t.borrow().gpu.clone(),
            device: device.as_str().into(),
            date: env.iso_date(),
            idle_p50: median(&idle),
            idle_p95: percentile(&idle, 0.95),
            result: r,
            usable,
            voices_ok,
        };
        t.borrow_mut().save(store, rep)
    };
    if device == Device::Gpu && !env.has_webgpu().await {
        r.error = Some("no WebGPU here".into());
        return Ok(Some(finish(t, store, env, r, false, false)));
    }
    let inner: Result<DeviceReport, Result<Stopped, String>> = async {
        let stopped = |_: Stopped| Ok(Stopped);
        check(t).map_err(stopped)?;
        step(t, "Starting the model");
        env.unload_llm();
        let t0 = env.now();
        env.ensure_llm(device).await.map_err(Err)?;
        r.load_ms = env.now() - t0;
        // Warm-up: the first run of a session sets up its kernels.
        let mut warm = MODEL.defaults.clone();
        warm.max_tokens = 2.0;
        warm.temperature = 0.0;
        let hi = vec![client_media::llm_chat::ChatMessage {
            role: client_media::llm_chat::ChatRole::User,
            content: "Hi".into(),
        }];
        env.generate(Ask {
            messages: hi,
            params: warm,
            reply: String::new(),
            lead: String::new(),
            deadline: f64::MAX,
        })
        .await
        .map_err(Err)?;
        env.synthesize("Ready.", &voice()).await.map_err(Err)?;
        check(t).map_err(stopped)?;
        advance(2.0);
        step(
            t,
            if device == Device::Gpu {
                "Testing on the graphics card"
            } else {
                "Testing on the processor"
            },
        );
        let (mut prefill, mut speed, mut write, mut speech, mut rtf, mut line_ms) =
            (vec![], vec![], vec![], vec![], vec![], vec![]);
        let (mut sentences, mut nan_audio) = (0usize, false);
        env.frames_begin();
        let lines = async {
            for (i, ask) in asks.iter().enumerate() {
                // Stopped after the last line was spoken: before `generate` loads the model again.
                check(t).map_err(stopped)?;
                let start = env.now();
                // As in a game: the writer's limits, and its time (cut short, the finished sentences are said).
                let mut p: GenParams = MODEL.defaults.clone();
                p.temperature = 0.0;
                p.max_tokens = LINE_TOKENS;
                p.stop_at = Some(LINE_STOPS.map(String::from).to_vec());
                p.sentences = Some((i + 1) as f64);
                let ask = Ask {
                    messages: ask.messages.clone(),
                    params: p,
                    reply: ask.reply.clone(),
                    lead: ask.lead.clone(),
                    deadline: env.wall() + WRITE_MS,
                };
                let g = env.generate(ask).await.map_err(Err)?;
                check(t).map_err(stopped)?;
                advance(1.0);
                let Some(g) = g else { continue };
                write.push(env.now() - start);
                r.written += 1;
                if g.stop == Stop::Deadline {
                    r.cut += 1;
                }
                r.non_finite |= g.non_finite;
                prefill.push(g.prefill_ms);
                if g.decode_ms > 0.0 {
                    speed.push(g.ids.len() as f64 / (g.decode_ms / 1000.0));
                }
                let line = clean_line(
                    &g.text,
                    &CleanOptions {
                        me: "Mia".into(),
                        names: vec!["Tom".into()],
                        blocklist: text.blocklist.clone(),
                        cut: cut_short(&g),
                        ..Default::default()
                    },
                );
                if line.is_some() {
                    r.clean += 1;
                }
                r.lines
                    .push(line.clone().unwrap_or_else(|| format!("✗ {}", g.text)));
                sentences += line.as_deref().map_or(0, count_ends);
                // Spoken a piece at a time, as the voice director does: the first piece is heard once it is made.
                let s0 = env.now();
                let mut samples = 0usize;
                let said = line.unwrap_or_else(|| STAND_INS[i.min(STAND_INS.len() - 1)].into());
                for (k, piece) in speech_pieces(&said).iter().enumerate() {
                    let clip = env.synthesize(piece, &voice()).await.map_err(Err)?;
                    if k == 0 {
                        speech.push(env.now() - s0);
                        line_ms.push(env.now() - start);
                    }
                    samples += clip.samples.len();
                    nan_audio |= clip.samples.iter().any(|v| !v.is_finite());
                }
                rtf.push((env.now() - s0) / 1000.0 / (samples as f64 / SAMPLE_RATE).max(0.1));
                // Hopelessly slow: two lines tell; do not wait for five.
                if i == 1 && median(&line_ms) > LINE_MS * 3.0 {
                    break;
                }
            }
            Ok::<(), Result<Stopped, String>>(())
        }
        .await;
        let frames = env.frames_end();
        lines?;
        r.ran = true;
        r.prefill_ms = prefill.first().copied().unwrap_or(0.0);
        r.prefill_cached_ms = median(prefill.get(1..).unwrap_or(&[]));
        r.tok_per_s = median(&speed);
        r.write_ms = median(&write);
        r.speech_ms = median(&speech);
        r.line_ms = median(&line_ms);
        r.speech_rtf = median(&rtf);
        r.sentences = sentences as f64 / r.written.max(1) as f64;
        r.frame_p50 = median(&frames);
        r.frame_p95 = percentile(&frames, 0.95);
        r.voice_ok = !nan_audio;
        r.ok = !r.non_finite && r.written > 0 && r.clean >= r.written.div_ceil(2) && r.voice_ok;
        advance(steps - done.get());
        let usable =
            r.ok && r.frame_p95 <= smooth_limit && r.line_ms <= LINE_MS && r.speech_rtf <= MAX_RTF;
        let voices_ok = r.voice_ok && r.speech_ms <= SPEECH_MS && r.speech_rtf <= MAX_RTF;
        Ok(finish(t, store, env, r.clone(), usable, voices_ok))
    }
    .await;
    match inner {
        Ok(rep) => Ok(Some(rep)),
        Err(Ok(Stopped)) => {
            t.borrow_mut().stopped = true;
            Ok(None)
        }
        Err(Err(e)) => {
            if t.borrow().stopping {
                t.borrow_mut().stopped = true;
                return Ok(None);
            }
            let r = TestResult {
                error: Some(e),
                ..Default::default()
            };
            Ok(Some(finish(t, store, env, r, false, false)))
        }
    }
}

/// `line.match(/[.!?…]+/g).length`: runs of sentence ends.
fn count_ends(l: &str) -> usize {
    let mut n = 0;
    let mut in_run = false;
    for c in l.chars() {
        let e = matches!(c, '.' | '!' | '?' | '…');
        if e && !in_run {
            n += 1;
        }
        in_run = e;
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::generate::GenResult;
    use sha2::{Digest, Sha256};

    fn talk() -> TalkText {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../../web/public/content/talk/en.json");
        serde_json::from_slice(&std::fs::read(root).expect("web/public/content/talk/en.json"))
            .unwrap()
    }

    // Goldens from `cd web && bun /tmp/golden.ts` on the TS (`speechPieces`, `buildMessages` as `testPrompts` calls it).
    #[test]
    fn speech_pieces_as_todays() {
        let want: Vec<(&str, Vec<&str>)> = vec![
            ("Hello there!", vec!["Hello there!"]),
            (
                "I'm so hungry, I could eat a whole pizza by myself.",
                vec!["I'm so hungry, I could eat a whole pizza by myself."],
            ),
            (
                "What a lovely garden. I should water the roses before it gets dark.",
                vec![
                    "What a lovely garden.",
                    "I should water the roses before it gets dark.",
                ],
            ),
            (
                "Hi. Ok. Yes. No way! Really?",
                vec!["Hi. Ok. Yes. No way! Really?"],
            ),
            (
                "Wow... (really) \"yes.\" Done",
                vec!["Wow... (really) \"yes.\" Done"],
            ),
            ("", vec![]),
            ("...", vec!["..."]),
            ("One. Two", vec!["One. Two"]),
            ("No end here", vec!["No end here"]),
            (
                "Dinner smells great tonight. I think I'll add a little more garlic. Tom will love it.",
                vec![
                    "Dinner smells great tonight.",
                    "I think I'll add a little more garlic. Tom will love it.",
                ],
            ),
        ];
        for (text, pieces) in want {
            assert_eq!(speech_pieces(text), pieces, "{text:?}");
        }
    }

    fn h(s: &str) -> String {
        Sha256::digest(s.as_bytes())
            .iter()
            .take(8)
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    #[test]
    fn the_five_prompts_are_todays() {
        use client_media::llm_chat::ChatRole;
        let want = [
            ("766eb7b6f32393d0", 8),
            ("38d2252582c5ea65", 8),
            ("713d2d44f6bcde7a", 8),
            ("3f20825ccf52cf69", 8),
            ("0c8164c068c758c0", 8),
        ];
        let prompts = test_prompts(&talk());
        assert_eq!(prompts.len(), 5);
        for (p, (hash, n)) in prompts.iter().zip(want) {
            let p = p.as_ref().unwrap();
            let json = |s: &str| serde_json::to_string(s).unwrap();
            let role = |r| match r {
                ChatRole::System => "system",
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            };
            let msgs: Vec<String> = p
                .messages
                .iter()
                .map(|m| {
                    format!(
                        "{{\"role\":{},\"content\":{}}}",
                        json(role(m.role)),
                        json(&m.content)
                    )
                })
                .collect();
            assert_eq!(p.messages.len(), n);
            assert_eq!(h(&format!("[{}]", msgs.join(","))), hash);
            assert_eq!(h(&p.lead), "aea8d8bff1035b5c");
            assert_eq!(p.reply, "Mia: \"");
        }
    }

    #[derive(Default)]
    struct MemStore(BTreeMap<String, String>);
    impl Store for MemStore {
        fn get(&self, k: &str) -> Option<String> {
            self.0.get(k).cloned()
        }
        fn set(&mut self, k: &str, v: String) {
            self.0.insert(k.into(), v);
        }
        fn remove(&mut self, k: &str) {
            self.0.remove(k);
        }
    }

    fn report(device: &str, usable: bool, voices_ok: bool, ran: bool) -> DeviceReport {
        DeviceReport {
            model: MODEL.version.into(),
            gpu: "g".into(),
            device: device.into(),
            date: "d".into(),
            idle_p50: 8.0,
            idle_p95: 9.0,
            result: TestResult {
                ran,
                ok: ran,
                ..Default::default()
            },
            usable,
            voices_ok,
        }
    }

    #[test]
    fn old_reports_are_dropped_and_version_4_moves_to_the_gpu_key() {
        let mut s = MemStore::default();
        s.set("littlelives.deviceTests", "{}".into());
        s.set("littlelives.deviceTests.3", "{}".into());
        let r = serde_json::to_value(report("gpu", true, true, true)).unwrap();
        s.set(GPU_ONLY_KEY, serde_json::json!({ "a|b|c": r }).to_string());
        let got = read_reports(&mut s);
        assert_eq!(got.keys().collect::<Vec<_>>(), ["a|b|c|gpu"]);
        assert_eq!(got["a|b|c|gpu"].device, "gpu");
        assert!(
            s.get("littlelives.deviceTests").is_none()
                && s.get(GPU_ONLY_KEY).is_none()
                && s.get(KEY).is_some()
        );
        // (A second read keeps version 5.)
        assert_eq!(read_reports(&mut s).len(), 1);
        s.set(KEY, "not json".into());
        assert!(read_reports(&mut s).is_empty());
    }

    #[test]
    fn the_device_follows_the_setting_the_test_and_the_gpu() {
        let mut t = DeviceTest {
            gpu: "Apple M3".into(),
            ..Default::default()
        };
        assert_eq!(t.llm_device(None), Device::Gpu);
        assert_eq!(t.llm_device(Some(Device::Cpu)), Device::Cpu);
        t.reports.insert(
            report_key("Apple M3", Device::Gpu),
            report("gpu", false, true, true),
        );
        assert_eq!(t.llm_device(None), Device::Cpu);
        assert!(!t.usable_here(None));
        t.gpu = "none".into();
        assert_eq!(t.llm_device(None), Device::Cpu);
    }

    #[test]
    fn what_a_report_means_for_the_settings() {
        let on = || TalkSettings {
            voices: true,
            voice_writer: "llm".into(),
        };
        let mut s = on();
        assert!(apply_report(&report("gpu", true, true, true), &mut s, "").is_none() && s == on());
        let (msg, ms) = apply_report(&report("gpu", true, false, true), &mut s, "").unwrap();
        assert!(
            msg.starts_with("Resident voices are off")
                && ms == 7000
                && !s.voices
                && s.voice_writer == "lines"
        );
        let mut s = on();
        let (msg, _) = apply_report(&report("gpu", false, true, false), &mut s, "").unwrap();
        assert!(msg.contains("needs WebGPU") && s.voice_writer == "lines");
        let mut s = on();
        let ua = "Mozilla/5.0 (Macintosh) Firefox/158.0";
        let mut r = report("gpu", false, true, true);
        r.result.ok = true;
        let (msg, ms) = apply_report(&r, &mut s, ua).unwrap();
        assert!(msg.contains("Firefox's WebGPU is the slow part") && ms == 9000);
    }

    #[test]
    fn what_settings_says_of_the_test() {
        let mut t = DeviceTest {
            gpu: "g".into(),
            ..Default::default()
        };
        assert_eq!(
            device_text(&t, None, ""),
            "Not tested here yet: it tests itself when chosen."
        );
        t.stopped = true;
        assert!(device_text(&t, None, "").starts_with("Test stopped."));
        let mut r = report("gpu", true, true, true);
        r.result.line_ms = 812.0;
        t.reports.insert(report_key("g", Device::Gpu), r.clone());
        assert_eq!(
            device_text(&t, None, ""),
            "On the graphics card: 0.81 s from asking for a line to hearing it."
        );
        (r.usable, r.result.ok, r.result.cut, r.result.written) = (false, false, 3, 5);
        r.result.line_ms = 4210.0;
        t.reports.insert(report_key("g", Device::Gpu), r.clone());
        t.stopped = false;
        // (The GPU found wanting, Auto moves to the processor: its report is the one said.)
        assert!(device_text(&t, None, "").starts_with("Not tested"));
        assert_eq!(
            device_text(&t, Some(Device::Gpu), ""),
            "On the graphics card it doesn't run well enough here, so residents say hand-written lines. 4.2 s a line, most cut short."
        );
        r.result = TestResult {
            error: Some("no WebGPU here".into()),
            ..Default::default()
        };
        t.reports.insert(report_key("g", Device::Cpu), r);
        assert!(device_text(&t, None, "").ends_with("No WebGPU here."));
    }

    // ---- the run ----

    struct Lab {
        now: f64,
        webgpu: bool,
        /// ms the first line's speech takes, and a line's write time.
        speech_ms: f64,
        write_ms: f64,
        generated: u32,
        stop_after: Option<u32>,
        stopping: Option<std::rc::Rc<RefCell<DeviceTest>>>,
        frames: Vec<f64>,
        unloads: u32,
    }
    impl Lab {
        fn new() -> Lab {
            Lab {
                now: 0.0,
                webgpu: true,
                speech_ms: 100.0,
                write_ms: 300.0,
                generated: 0,
                stop_after: None,
                stopping: None,
                frames: vec![8.3, 8.4, 8.3, 9.0],
                unloads: 0,
            }
        }
    }
    impl Env for Lab {
        async fn gpu_name(&mut self) -> String {
            "Lab GPU".into()
        }
        async fn has_webgpu(&mut self) -> bool {
            self.webgpu
        }
        async fn when_models_may_start(&mut self) {}
        fn now(&self) -> f64 {
            self.now
        }
        fn wall(&self) -> f64 {
            self.now
        }
        fn iso_date(&self) -> String {
            "2026-11-30T00:00:00Z".into()
        }
        async fn sleep(&mut self, ms: f64) {
            self.now += ms;
        }
        fn frames_begin(&mut self) {}
        fn frames_end(&mut self) -> Vec<f64> {
            self.frames.clone()
        }
        fn unload_llm(&mut self) {
            self.unloads += 1;
        }
        async fn ensure_llm(&mut self, _: Device) -> Result<(), String> {
            self.now += 1200.0;
            Ok(())
        }
        async fn generate(&mut self, ask: Ask) -> Result<Option<GenResult>, String> {
            self.generated += 1;
            if self.stop_after == Some(self.generated)
                && let Some(t) = &self.stopping
            {
                assert!(stop_device_test(t));
            }
            if ask.params.max_tokens == 2.0 {
                return Ok(None);
            }
            self.now += self.write_ms;
            let n = ask.params.sentences.unwrap() as usize;
            let text = vec!["I made some soup."; n].join(" ");
            Ok(Some(GenResult {
                text,
                ids: vec![1; 40],
                prompt_tokens: 400,
                cached_tokens: if self.generated > 2 { 380 } else { 0 },
                prefill_ms: if self.generated > 2 { 30.0 } else { 170.0 },
                decode_ms: 100.0,
                stop: Stop::Text,
                non_finite: false,
                run_ms: 0.0,
                read_ms: 0.0,
                pick_ms: 0.0,
                decode_tokens: 40,
                submits: 5,
                wasted: 0,
            }))
        }
        async fn synthesize(&mut self, _: &str, _: &VoiceParams) -> Result<Clip, String> {
            self.now += self.speech_ms;
            Ok(Clip {
                samples: vec![0.1; 48_000],
                visemes: vec![0.0, 0.0],
            })
        }
    }

    fn run_lab(
        lab: &mut Lab,
        device: Device,
    ) -> (
        Result<Option<DeviceReport>, String>,
        RefCell<DeviceTest>,
        MemStore,
    ) {
        let t = RefCell::new(DeviceTest::default());
        let mut store = MemStore::default();
        let r = pollster::block_on(run_device_test(lab, &t, &mut store, &talk(), device));
        (r, t, store)
    }

    #[test]
    fn a_good_computer_is_usable_and_the_report_is_kept_under_its_key() {
        let mut lab = Lab::new();
        let (r, t, store) = run_lab(&mut lab, Device::Gpu);
        let r = r.unwrap().unwrap();
        assert!(
            r.result.ran && r.result.ok && r.usable && r.voices_ok,
            "{r:?}"
        );
        assert_eq!((r.result.written, r.result.clean, r.result.cut), (5, 5, 0));
        assert_eq!(r.result.sentences, 3.0);
        assert_eq!(r.result.load_ms, 1200.0);
        assert_eq!(r.result.prefill_ms, 170.0);
        assert_eq!(r.result.prefill_cached_ms, 30.0);
        assert_eq!(r.result.tok_per_s, 400.0);
        assert!(
            (r.result.speech_rtf - 0.05).abs() < 1e-9,
            "{}",
            r.result.speech_rtf
        );
        let key = report_key("Lab GPU", Device::Gpu);
        assert_eq!(t.borrow().reports[&key], r);
        assert!(
            serde_json::from_str::<BTreeMap<String, DeviceReport>>(&store.get(KEY).unwrap())
                .unwrap()
                .contains_key(&key)
        );
        assert!(!t.borrow().running && t.borrow().progress == 0.0);
        assert_eq!(lab.unloads, 2, "before the model starts and when it ends");
    }

    #[test]
    fn a_slow_line_makes_it_unusable_and_two_hopeless_lines_end_the_test() {
        let mut lab = Lab::new();
        lab.write_ms = 11_000.0;
        let (r, ..) = run_lab(&mut lab, Device::Gpu);
        let r = r.unwrap().unwrap();
        assert!(r.result.ok && !r.usable);
        assert_eq!(r.result.written, 2, "two lines tell");
    }

    #[test]
    fn no_webgpu_is_a_report_with_an_error_and_a_stop_keeps_nothing() {
        let mut lab = Lab::new();
        lab.webgpu = false;
        let (r, ..) = run_lab(&mut lab, Device::Gpu);
        let r = r.unwrap().unwrap();
        assert_eq!(r.result.error.as_deref(), Some("no WebGPU here"));
        assert!(!r.usable && !r.voices_ok && !r.result.ran);
        // On the processor the same machine runs.
        let mut lab = Lab::new();
        lab.webgpu = false;
        assert!(
            run_lab(&mut lab, Device::Cpu)
                .0
                .unwrap()
                .unwrap()
                .result
                .ran
        );

        let t = std::rc::Rc::new(RefCell::new(DeviceTest::default()));
        let mut lab = Lab::new();
        lab.stopping = Some(t.clone());
        lab.stop_after = Some(3);
        let mut store = MemStore::default();
        let r = pollster::block_on(run_device_test(
            &mut lab,
            &t,
            &mut store,
            &talk(),
            Device::Gpu,
        ))
        .unwrap();
        assert!(
            r.is_none()
                && t.borrow().stopped
                && t.borrow().reports.is_empty()
                && store.get(KEY).is_none()
        );
        assert!(!t.borrow().running && !t.borrow().stopping);
    }

    #[test]
    fn a_run_in_a_run_is_refused() {
        let t = RefCell::new(DeviceTest {
            running: true,
            ..Default::default()
        });
        let mut lab = Lab::new();
        let r = pollster::block_on(run_device_test(
            &mut lab,
            &t,
            &mut MemStore::default(),
            &talk(),
            Device::Gpu,
        ));
        assert!(r.is_err());
    }
}
