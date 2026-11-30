//! The two services that own the ML worker (`web/src/llm/service.svelte.ts`, `web/src/voice/service.svelte.ts`): a
//! status for the settings screens, the worker started once models may start (`schedule`), jobs one after another
//! each in its turn on the device, a lost graphics device restarted a few times a session, the clip cache.
//!
//! Plain state machines, no futures: a call changes the state and `poll` (once a frame, or when a message arrives)
//! moves what waits on the schedule. What a job gave comes out of `take_outcomes`. The worker is a `Worker`: the
//! wasm one posts messages to the real ML worker (`web`); the tests use a fake.
//!
//! Different from today: a reply's `params` are complete (`MODEL.defaults` with what differs), as `GenParams` has no
//! unset fields.

use crate::files::ModelFile;
use crate::schedule::{Device, Schedule, Ticket, Want};
use client_media::llm_chat::{ChatMessage, GenParams};
use std::collections::{HashMap, VecDeque};

#[cfg(target_arch = "wasm32")]
pub mod web;

/// A worker's end: messages in, a stop.
pub trait Worker {
    type Message;
    fn post(&mut self, m: Self::Message);
    fn terminate(&mut self);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Off,
    Loading,
    Ready,
    Error,
}

/// The language model's files under `root` (the site's base URL): the pack (gzipped, SHA-256 of the unpacked file) and
/// the tokenizer's rank table, and the cache they are kept in. The cache's prefix is the Rust client's own, so it
/// never prunes the TS client's `littlelives-llm-*` beside it.
pub const LLM_CACHE_PREFIX: &str = "littlelives-rs-llm-";
pub const LLM_PACK_SHA256: &str =
    "bfcee98ddd7bc6e95f3008c0fb08592d592cdcdf12842d6f0c9e3ac6d5f99e99";
pub fn llm_cache() -> String {
    format!("{LLM_CACHE_PREFIX}{}", &LLM_PACK_SHA256[..8])
}
pub fn llm_files(root: &str) -> Vec<ModelFile> {
    let dir = format!("{root}llm/lfm2.5-350m/");
    vec![
        ModelFile::new(
            &format!("{dir}model.llpkz"),
            196_186_712,
            Some(LLM_PACK_SHA256),
        ),
        ModelFile::new(
            &format!("{dir}tokenizer.lltk"),
            414_391,
            Some("4f6a5147b9351cb4c07020b0b1d90497116712073da19643e9ffbed4df69897b"),
        ),
    ]
}

/// The voice engine's files: the pack (weights, styles, tables) and the dictionary.
pub const VOICE_CACHE_PREFIX: &str = "littlelives-rs-voice-";
pub const VOICE_PACK_SHA256: &str =
    "43acb8006ede504028c5c8918a8d242d85982b79c804c7397bc97024d2ece5eb";
pub fn voice_cache() -> String {
    format!("{VOICE_CACHE_PREFIX}{}", &VOICE_PACK_SHA256[..8])
}
pub fn voice_files(root: &str) -> Vec<ModelFile> {
    vec![
        ModelFile::new(
            &format!("{root}voice/supertonic-3/tts.llpkz"),
            101_606_148,
            Some(VOICE_PACK_SHA256),
        ),
        ModelFile::new(
            &format!("{root}voice/en-us.lexz"),
            1_310_821,
            Some("7d33f53aed4e1d6946ab726cda27cef897bbeb17911cbf70e01b63d5b581206b"),
        ),
    ]
}

/// Times a model lost its graphics device (or the voice engine broke) and was started again in a session.
pub const MAX_RESTARTS: u32 = 3;
/// The window `busy` looks over, ms.
pub const BUSY_WINDOW_MS: f64 = 5000.0;

// ---- the language model ---------------------------------------------------------------------------------------------

/// What the model's worker is sent (`web/src/llm/protocol.ts`).
#[derive(Clone, Debug)]
pub enum ToLlm {
    Load {
        device: Device,
    },
    Generate {
        id: u32,
        messages: Vec<ChatMessage>,
        reply: String,
        lead: String,
        params: GenParams,
        deadline: f64,
    },
    Abort {
        id: u32,
    },
}

/// What a reply gave (`GenResult` of `generate.rs`, the fields the services and the device test read).
pub type GenResult = crate::llm::generate::GenResult;

#[derive(Clone, Debug)]
pub enum FromLlm {
    Progress {
        loaded: f64,
        total: f64,
    },
    Ready {
        ms: f64,
    },
    Done {
        id: u32,
        result: GenResult,
    },
    /// A reply not written: its deadline passed before it started, or it was aborted.
    Skipped {
        id: u32,
    },
    /// A reply that failed (`id`), or the model could not load. `restart`: the graphics device was lost.
    Error {
        id: Option<u32>,
        message: String,
        restart: bool,
    },
}

#[derive(Clone, Debug)]
pub struct LlmStatus {
    pub state: State,
    /// Download progress 0..1 while loading.
    pub progress: f64,
    pub error: String,
    /// Where it runs (or is loading, or last ran).
    pub device: Device,
}

/// How the model's worker is doing (the debug overlay's `LlmStats`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LlmStats {
    pub load_ms: f64,
    pub replies: u32,
    pub skipped: u32,
    pub queued: usize,
    pub last_prefill_ms: f64,
    pub last_cached_share: f64,
    pub last_tok_per_s: f64,
    pub avg_tok_per_s: f64,
    pub busy: f64,
}

#[derive(Debug)]
pub enum Outcome<T> {
    Done(T),
    /// Late, or aborted before it started.
    Skipped,
    Failed(String),
}

#[derive(Default)]
struct LlmCounters {
    load_ms: f64,
    replies: u32,
    skipped: u32,
    last_prefill_ms: f64,
    last_cached_share: f64,
    last_tok_per_s: f64,
    tokens: usize,
    decode_ms: f64,
    recent: VecDeque<(f64, f64)>,
}

/// A reply asked for.
pub struct Ask {
    pub messages: Vec<ChatMessage>,
    pub params: GenParams,
    /// Its first words, written for the model (not part of the text returned).
    pub reply: String,
    /// The start of the last message, whose state is kept too.
    pub lead: String,
    /// Wall-clock ms after which it is no longer wanted (`f64::MAX`: none).
    pub deadline: f64,
}

struct Job {
    ask: Ask,
    id: u32,
    ticket: Option<Ticket>,
    aborted: bool,
}

pub struct LlmService<W: Worker<Message = ToLlm>> {
    spawn: Box<dyn FnMut() -> W>,
    worker: Option<W>,
    pub status: LlmStatus,
    counters: LlmCounters,
    next: u32,
    /// Replies waiting for the model or their turn, in the order asked.
    queue: Vec<Job>,
    /// Replies on the device, each with its turn to give back.
    pending: HashMap<u32, Ticket>,
    outcomes: Vec<(u32, Outcome<GenResult>)>,
    /// Times the model was unloaded: a start still waiting for its turn is then void.
    stops: u32,
    start: Option<(Ticket, u32)>,
    restarts: u32,
}

impl<W: Worker<Message = ToLlm>> LlmService<W> {
    pub fn new(spawn: impl FnMut() -> W + 'static) -> Self {
        LlmService {
            spawn: Box::new(spawn),
            worker: None,
            status: LlmStatus {
                state: State::Off,
                progress: 0.0,
                error: String::new(),
                device: Device::Gpu,
            },
            counters: LlmCounters::default(),
            next: 1,
            queue: vec![],
            pending: HashMap::new(),
            outcomes: vec![],
            stops: 0,
            start: None,
            restarts: 0,
        }
    }

    /// Starts the worker and the model's download if needed, on `device` (the last one asked for if None); `ready`
    /// follows. A model on another device is stopped first. A start waits until models may start.
    pub fn ensure(&mut self, sched: &mut Schedule, now: f64, device: Option<Device>) {
        let device = device.unwrap_or(self.status.device);
        if self.worker.is_some() && self.status.device != device {
            self.unload(sched);
        }
        self.status.device = device;
        if self.status.state == State::Ready && self.worker.is_some() {
            return;
        }
        if self.worker.is_none() && self.start.is_none() {
            self.start = Some((sched.request(Want::ModelStart), self.stops));
        }
        self.poll(sched, now);
    }

    pub fn ready(&self) -> bool {
        self.status.state == State::Ready && self.worker.is_some()
    }

    /// Asks for a reply to `ask` (its `params` complete: `MODEL.defaults` with what differs); the job's id. Its outcome comes out of `take_outcomes`.
    pub fn generate(&mut self, sched: &mut Schedule, now: f64, ask: Ask) -> u32 {
        let id = self.next;
        self.next += 1;
        self.queue.push(Job {
            ask,
            id,
            ticket: None,
            aborted: false,
        });
        self.ensure(sched, now, None);
        id
    }

    /// Withdraws a reply: skipped if it still waits, cut short on the worker if it runs.
    pub fn abort(&mut self, id: u32) {
        if let Some(j) = self.queue.iter_mut().find(|j| j.id == id) {
            j.aborted = true;
        } else if self.pending.contains_key(&id) {
            self.post(ToLlm::Abort { id });
        }
    }

    fn post(&mut self, m: ToLlm) {
        if let Some(w) = &mut self.worker {
            w.post(m);
        }
    }

    /// Moves what waits: the model's start, then each reply's turn on the device.
    pub fn poll(&mut self, sched: &mut Schedule, now: f64) {
        if let Some((t, stopped)) = self.start
            && sched.granted(t)
        {
            sched.free(t);
            self.start = None;
            // (Another call may have started it meanwhile, or it was unloaded.)
            if stopped == self.stops && self.worker.is_none() {
                self.worker = Some((self.spawn)());
                self.begin_load();
            }
        }
        let mut i = 0;
        while i < self.queue.len() {
            let wall = |j: &Job| j.ask.deadline;
            let gone = {
                let j = &self.queue[i];
                j.aborted || now >= wall(j)
            };
            if gone {
                let j = self.queue.remove(i);
                if let Some(t) = j.ticket {
                    sched.cancel(t);
                    sched.free(t);
                }
                self.counters.skipped += 1;
                self.outcomes.push((j.id, Outcome::Skipped));
                continue;
            }
            if self.status.state == State::Error && self.worker.is_none() {
                let j = self.queue.remove(i);
                self.outcomes
                    .push((j.id, Outcome::Failed(self.status.error.clone())));
                continue;
            }
            if self.ready() {
                let dev = self.status.device;
                let j = &mut self.queue[i];
                let t = *j
                    .ticket
                    .get_or_insert_with(|| sched.request(Want::Slot(dev)));
                if sched.granted(t) {
                    let j = self.queue.remove(i);
                    self.pending.insert(j.id, t);
                    self.post(ToLlm::Generate {
                        id: j.id,
                        messages: j.ask.messages,
                        reply: j.ask.reply,
                        lead: j.ask.lead,
                        params: j.ask.params,
                        deadline: j.ask.deadline,
                    });
                    continue;
                }
            }
            i += 1;
        }
    }

    fn begin_load(&mut self) {
        if self.status.state != State::Loading {
            self.status.progress = 0.0;
            self.status.error.clear();
            self.status.state = State::Loading;
            let device = self.status.device;
            self.post(ToLlm::Load { device });
        }
    }

    pub fn on_message(&mut self, sched: &mut Schedule, now: f64, msg: FromLlm) {
        match msg {
            FromLlm::Progress { loaded, total } => {
                self.status.progress = if total > 0.0 { loaded / total } else { 0.0 };
            }
            FromLlm::Ready { ms } => {
                self.counters.load_ms = ms;
                self.status.progress = 1.0;
                self.status.state = State::Ready;
            }
            FromLlm::Done { id, result: r } => {
                let c = &mut self.counters;
                c.replies += 1;
                c.last_prefill_ms = r.prefill_ms;
                c.last_cached_share = if r.prompt_tokens > 0 {
                    r.cached_tokens as f64 / r.prompt_tokens as f64
                } else {
                    0.0
                };
                c.last_tok_per_s = if r.decode_ms > 0.0 {
                    r.ids.len() as f64 / (r.decode_ms / 1000.0)
                } else {
                    0.0
                };
                c.tokens += r.ids.len();
                c.decode_ms += r.decode_ms;
                c.recent.push_back((now, r.prefill_ms + r.decode_ms));
                while c.recent.front().is_some_and(|x| x.0 < now - BUSY_WINDOW_MS) {
                    c.recent.pop_front();
                }
                self.settle(sched, id, Outcome::Done(r));
            }
            FromLlm::Skipped { id } => {
                self.counters.skipped += 1;
                self.settle(sched, id, Outcome::Skipped);
            }
            FromLlm::Error {
                id: Some(id),
                message,
                ..
            } => self.settle(sched, id, Outcome::Failed(message)),
            FromLlm::Error {
                id: None,
                message,
                restart,
            } => {
                self.status.error = message.clone();
                self.stop(sched);
                self.status.state = State::Error;
                // The graphics device was lost: a new worker takes over, a few times a session at most.
                if restart && self.restarts < MAX_RESTARTS {
                    self.restarts += 1;
                    self.status.state = State::Off;
                    self.ensure(sched, now, None);
                }
            }
        }
    }

    fn settle(&mut self, sched: &mut Schedule, id: u32, o: Outcome<GenResult>) {
        if let Some(t) = self.pending.remove(&id) {
            sched.free(t);
            self.outcomes.push((id, o));
        }
    }

    pub fn take_outcomes(&mut self) -> Vec<(u32, Outcome<GenResult>)> {
        std::mem::take(&mut self.outcomes)
    }

    pub fn stats(&self, now: f64) -> LlmStats {
        let c = &self.counters;
        LlmStats {
            load_ms: c.load_ms,
            replies: c.replies,
            skipped: c.skipped,
            queued: self.pending.len() + self.queue.len(),
            last_prefill_ms: c.last_prefill_ms,
            last_cached_share: c.last_cached_share,
            last_tok_per_s: c.last_tok_per_s,
            avg_tok_per_s: if c.decode_ms > 0.0 {
                c.tokens as f64 / (c.decode_ms / 1000.0)
            } else {
                0.0
            },
            busy: (c
                .recent
                .iter()
                .filter(|r| r.0 >= now - BUSY_WINDOW_MS)
                .map(|r| r.1)
                .fold(0.0, |a, b| a + b)
                / BUSY_WINDOW_MS)
                .min(1.0),
        }
    }

    /// Stops the worker and frees the model's memory (files stay in the browser cache).
    pub fn unload(&mut self, sched: &mut Schedule) {
        self.stops += 1;
        self.stop(sched);
        self.status.state = State::Off;
        self.status.progress = 0.0;
    }

    fn stop(&mut self, sched: &mut Schedule) {
        if let Some(mut w) = self.worker.take() {
            w.terminate();
        }
        self.counters = LlmCounters::default();
        for (id, t) in std::mem::take(&mut self.pending) {
            sched.free(t);
            self.outcomes
                .push((id, Outcome::Failed("language model unloaded".into())));
        }
        for j in std::mem::take(&mut self.queue) {
            if let Some(t) = j.ticket {
                sched.cancel(t);
                sched.free(t);
            }
            self.outcomes
                .push((j.id, Outcome::Failed("language model unloaded".into())));
        }
        if let Some((t, _)) = self.start.take() {
            sched.cancel(t);
            sched.free(t);
        }
    }
}

// ---- the voices -------------------------------------------------------------------------------------------------------

/// The voice model, its voices and the runtime: a new id discards old speed-test results and cached clips.
pub const VOICE_MODEL_ID: &str = "supertonic-3@3cadd1e+nb8w+6steps/ml-rs";

/// A voice (`VoiceParams`): a style and how it is bent.
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceParams {
    pub style: String,
    pub pitch: f32,
    pub depth: f32,
    pub speed: f64,
}

/// One line of speech: 24 kHz mono and its mouth shapes (flat, `client_media::visemes` parses them).
#[derive(Clone, Debug, PartialEq)]
pub struct Clip {
    pub samples: Vec<f32>,
    pub visemes: Vec<f32>,
}

impl Clip {
    fn bytes(&self) -> usize {
        (self.samples.len() + self.visemes.len()) * 4
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceMode {
    Auto,
    Gpu,
    Cpu,
}

/// The settings the voice service reads (`settings.voices`, `voiceDevice`, `voiceLanguage`).
#[derive(Clone, Debug, PartialEq)]
pub struct VoiceSettings {
    pub voices: bool,
    pub device: DeviceMode,
    pub language: String,
}

#[derive(Clone, Debug)]
pub enum ToVoice {
    Load {
        device: Device,
    },
    Speak {
        id: u32,
        text: String,
        voice: VoiceParams,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct LineTiming {
    pub front: f64,
    pub back: f64,
}

#[derive(Clone, Debug)]
pub enum FromVoice {
    Progress {
        loaded: f64,
        total: f64,
    },
    Ready {
        ms: f64,
    },
    Audio {
        id: u32,
        clip: Clip,
        ms: f64,
        timing: LineTiming,
    },
    Error {
        id: Option<u32>,
        message: String,
        restart: bool,
    },
}

#[derive(Clone, Debug)]
pub struct VoiceStatus {
    pub state: State,
    /// Where the engine runs; None while unloaded.
    pub device: Option<Device>,
    pub progress: f64,
    pub error: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoiceStats {
    pub load_ms: f64,
    pub lines: u32,
    pub queued: usize,
    pub last_ms: f64,
    pub avg_ms: f64,
    /// Generation time over audio length over all lines (lower is faster).
    pub rtf: f64,
    pub busy: f64,
    pub cached_clips: usize,
    pub cache_bytes: usize,
    pub cache_hits: u32,
}

const CACHE_BYTES: usize = 24 << 20;
pub const SAMPLE_RATE: f64 = 24_000.0;

#[derive(Default)]
struct VoiceCounters {
    load_ms: f64,
    lines: u32,
    total_ms: f64,
    last_ms: f64,
    audio_seconds: f64,
    recent: VecDeque<(f64, f64)>,
}

struct Line {
    id: u32,
    text: String,
    voice: VoiceParams,
    ticket: Option<Ticket>,
}

pub struct VoiceService<W: Worker<Message = ToVoice>> {
    spawn: Box<dyn FnMut() -> W>,
    worker: Option<W>,
    pub status: VoiceStatus,
    pub settings: VoiceSettings,
    /// Whether the browser offers WebGPU with an adapter (the caller asked `hasWebGpu`).
    pub has_webgpu: bool,
    counters: VoiceCounters,
    next: u32,
    queue: Vec<Line>,
    pending: HashMap<u32, Ticket>,
    outcomes: Vec<(u32, Outcome<Clip>)>,
    /// The device to use next; None: Auto picks one when voices start.
    wanted: Option<Device>,
    restarts: u32,
    stops: u32,
    /// The game paused the voices for its session: they do not start by themselves until it ends.
    pub held: bool,
    /// An Auto start waiting for models to start: (ticket, stops then, which ask it was, device).
    auto: Option<(Ticket, u32, Option<Device>)>,
    manual: bool,
    clips: HashMap<String, (u64, Clip)>,
    clip_tick: u64,
    cache_bytes: usize,
    cache_hits: u32,
}

impl<W: Worker<Message = ToVoice>> VoiceService<W> {
    pub fn new(settings: VoiceSettings, spawn: impl FnMut() -> W + 'static) -> Self {
        VoiceService {
            spawn: Box::new(spawn),
            worker: None,
            status: VoiceStatus {
                state: State::Off,
                device: None,
                progress: 0.0,
                error: String::new(),
            },
            settings,
            has_webgpu: true,
            counters: VoiceCounters::default(),
            next: 1,
            queue: vec![],
            pending: HashMap::new(),
            outcomes: vec![],
            wanted: None,
            restarts: 0,
            stops: 0,
            held: false,
            auto: None,
            manual: false,
            clips: HashMap::new(),
            clip_tick: 0,
            cache_bytes: 0,
            cache_hits: 0,
        }
    }

    fn chosen(&self) -> Option<Device> {
        self.wanted.or(match self.settings.device {
            DeviceMode::Auto => None,
            DeviceMode::Gpu => Some(Device::Gpu),
            DeviceMode::Cpu => Some(Device::Cpu),
        })
    }

    /// Starts the worker and the model's download if needed. `device` overrides the chosen one (Auto's fallback);
    /// otherwise Auto picks the graphics card when WebGPU is there and the processor when it is not.
    pub fn ensure(&mut self, sched: &mut Schedule, device: Option<Device>) {
        let target = device.or(self.chosen()).unwrap_or(if self.has_webgpu {
            Device::Gpu
        } else {
            Device::Cpu
        });
        if self.worker.is_some()
            && self.status.device == Some(target)
            && matches!(self.status.state, State::Ready | State::Loading)
        {
            return;
        }
        if self.worker.is_some() {
            self.unload_engine(sched);
        }
        self.wanted = Some(target);
        self.worker = Some((self.spawn)());
        self.status.progress = 0.0;
        self.status.error.clear();
        self.status.state = State::Loading;
        self.status.device = Some(target);
        if let Some(w) = &mut self.worker {
            w.post(ToVoice::Load { device: target });
        }
    }

    pub fn ready(&self) -> bool {
        self.status.state == State::Ready && self.worker.is_some()
    }

    fn key(&self, text: &str, v: &VoiceParams) -> String {
        format!(
            "{}|{VOICE_MODEL_ID}|{}|{:.3}|{:.3}|{:.3}|{text}",
            self.settings.language, v.style, v.pitch, v.depth, v.speed
        )
    }

    /// Whether the clip for this line and voice was made before (without counting a hit).
    pub fn has_clip(&self, text: &str, v: &VoiceParams) -> bool {
        self.clips.contains_key(&self.key(text, v))
    }

    /// The clip for this line and voice if it was made before (and keeps it fresh).
    pub fn cached_clip(&mut self, text: &str, v: &VoiceParams) -> Option<Clip> {
        let k = self.key(text, v);
        self.clip_tick += 1;
        let t = self.clip_tick;
        let e = self.clips.get_mut(&k)?;
        e.0 = t;
        self.cache_hits += 1;
        Some(e.1.clone())
    }

    /// Audio for one line, always made fresh (the speed test); a job id whose outcome comes from `take_outcomes`.
    /// Lines are made one after another, each in its turn on the device.
    pub fn synthesize(&mut self, sched: &mut Schedule, text: &str, voice: &VoiceParams) -> u32 {
        let id = self.next;
        self.next += 1;
        self.queue.push(Line {
            id,
            text: text.into(),
            voice: voice.clone(),
            ticket: None,
        });
        if self.worker.is_none() {
            self.ensure(sched, None);
        }
        self.poll(sched);
        id
    }

    pub fn poll(&mut self, sched: &mut Schedule) {
        if let Some((t, stopped, device)) = self.auto
            && sched.granted(t)
        {
            sched.free(t);
            self.auto = None;
            if stopped == self.stops && self.settings.voices && !self.held {
                self.ensure(sched, device);
            }
        }
        let mut i = 0;
        while i < self.queue.len() {
            if self.status.state == State::Error && self.worker.is_none() {
                let l = self.queue.remove(i);
                self.outcomes
                    .push((l.id, Outcome::Failed(self.status.error.clone())));
                continue;
            }
            if self.ready() {
                let dev = self.status.device.unwrap_or(Device::Gpu);
                let l = &mut self.queue[i];
                let t = *l
                    .ticket
                    .get_or_insert_with(|| sched.request(Want::Slot(dev)));
                if sched.granted(t) {
                    let l = self.queue.remove(i);
                    self.pending.insert(l.id, t);
                    if let Some(w) = &mut self.worker {
                        w.post(ToVoice::Speak {
                            id: l.id,
                            text: l.text,
                            voice: l.voice,
                        });
                    }
                    continue;
                }
            }
            i += 1;
        }
    }

    pub fn on_message(&mut self, sched: &mut Schedule, now: f64, msg: FromVoice) {
        match msg {
            FromVoice::Progress { loaded, total } => {
                self.status.progress = if total > 0.0 { loaded / total } else { 0.0 }
            }
            FromVoice::Ready { ms } => {
                self.counters.load_ms = ms;
                self.status.progress = 1.0;
                self.status.state = State::Ready;
            }
            FromVoice::Audio { id, clip, ms, .. } => {
                let c = &mut self.counters;
                c.lines += 1;
                c.total_ms += ms;
                c.last_ms = ms;
                c.audio_seconds += clip.samples.len() as f64 / SAMPLE_RATE;
                c.recent.push_back((now, ms));
                while c.recent.front().is_some_and(|x| x.0 < now - BUSY_WINDOW_MS) {
                    c.recent.pop_front();
                }
                if let Some(t) = self.pending.remove(&id) {
                    sched.free(t);
                    self.outcomes.push((id, Outcome::Done(clip)));
                }
            }
            FromVoice::Error {
                id: Some(id),
                message,
                ..
            } => {
                if let Some(t) = self.pending.remove(&id) {
                    sched.free(t);
                    self.outcomes.push((id, Outcome::Failed(message)));
                }
            }
            FromVoice::Error {
                id: None,
                message,
                restart,
            } => {
                let failed_on = self.status.device;
                self.status.error = message;
                self.unload_engine(sched);
                self.status.state = State::Error;
                if !self.settings.voices || self.held {
                    return;
                }
                if restart && self.restarts < MAX_RESTARTS {
                    // The engine broke making a line: a new worker takes over, a few times a session at most.
                    self.restarts += 1;
                    self.status.state = State::Off;
                    self.ensure(sched, None);
                } else if failed_on == Some(Device::Gpu) && self.settings.device == DeviceMode::Auto
                {
                    // Auto: the graphics card could not start the voices, so use the processor instead.
                    self.ensure(sched, Some(Device::Cpu));
                }
            }
        }
    }

    /// Keeps a made clip for reuse (least recently used first out; an eighth of the cache at most each).
    pub fn keep(&mut self, text: &str, v: &VoiceParams, clip: &Clip) {
        let k = self.key(text, v);
        let bytes = clip.bytes();
        if self.clips.contains_key(&k) || bytes > CACHE_BYTES / 8 {
            return;
        }
        self.clip_tick += 1;
        self.clips.insert(k, (self.clip_tick, clip.clone()));
        self.cache_bytes += bytes;
        while self.cache_bytes > CACHE_BYTES {
            let Some(old) = self.clips.iter().min_by_key(|e| e.1.0).map(|e| e.0.clone()) else {
                break;
            };
            if let Some((_, c)) = self.clips.remove(&old) {
                self.cache_bytes -= c.bytes();
            }
        }
    }

    pub fn take_outcomes(&mut self) -> Vec<(u32, Outcome<Clip>)> {
        std::mem::take(&mut self.outcomes)
    }

    pub fn stats(&self, now: f64) -> VoiceStats {
        let c = &self.counters;
        VoiceStats {
            load_ms: c.load_ms,
            lines: c.lines,
            queued: self.pending.len() + self.queue.len(),
            last_ms: c.last_ms,
            avg_ms: if c.lines > 0 {
                c.total_ms / c.lines as f64
            } else {
                0.0
            },
            rtf: if c.audio_seconds > 0.0 {
                c.total_ms / 1000.0 / c.audio_seconds
            } else {
                0.0
            },
            busy: (c
                .recent
                .iter()
                .filter(|r| r.0 >= now - BUSY_WINDOW_MS)
                .map(|r| r.1)
                .fold(0.0, |a, b| a + b)
                / BUSY_WINDOW_MS)
                .min(1.0),
            cached_clips: self.clips.len(),
            cache_bytes: self.cache_bytes,
            cache_hits: self.cache_hits,
        }
    }

    /// Stops the worker and frees the model's memory; Auto chooses again at the next start.
    pub fn unload(&mut self, sched: &mut Schedule) {
        self.unload_engine(sched);
        self.wanted = None;
        self.stops += 1;
    }

    /// The game paused the voices for its session: stops the engine and keeps it from starting by itself.
    pub fn pause(&mut self, sched: &mut Schedule) {
        self.held = true;
        self.unload(sched);
    }

    /// That session ended: the engine starts again if voices are on (`apply_settings`).
    pub fn resume(&mut self) {
        self.held = false;
    }

    fn unload_engine(&mut self, sched: &mut Schedule) {
        if let Some(mut w) = self.worker.take() {
            w.terminate();
        }
        self.status.state = State::Off;
        self.status.progress = 0.0;
        self.status.device = None;
        self.counters = VoiceCounters::default();
        for (id, t) in std::mem::take(&mut self.pending) {
            sched.free(t);
            self.outcomes
                .push((id, Outcome::Failed("voice unloaded".into())));
        }
        for l in std::mem::take(&mut self.queue) {
            if let Some(t) = l.ticket {
                sched.cancel(t);
                sched.free(t);
            }
            self.outcomes
                .push((l.id, Outcome::Failed("voice unloaded".into())));
        }
    }

    /// Starts the engine (`ensure(device)`) once models may start, unless the voices were switched off, paused or
    /// started otherwise meanwhile (only the latest ask goes ahead).
    fn auto_start(&mut self, sched: &mut Schedule, device: Option<Device>) {
        if let Some((t, _, _)) = self.auto.take() {
            sched.cancel(t);
            sched.free(t);
        }
        self.auto = Some((sched.request(Want::ModelStart), self.stops, device));
        self.poll(sched);
    }

    /// The effect of the settings: loaded once the game has booted while voices are on (or when they are switched
    /// on); unloaded when they are switched off. A manual device choice restarts the engine on that device; Auto
    /// picks one when it starts and otherwise keeps a working engine. Call it whenever a setting or `held` changed.
    pub fn apply_settings(&mut self, sched: &mut Schedule) {
        if !self.settings.voices {
            // (Also voids an Auto start still waiting.)
            self.unload(sched);
            return;
        }
        if self.held {
            return;
        }
        if self.settings.device != DeviceMode::Auto {
            self.manual = true;
            let d = if self.settings.device == DeviceMode::Gpu {
                Device::Gpu
            } else {
                Device::Cpu
            };
            self.auto_start(sched, Some(d));
            return;
        }
        let was_manual = std::mem::replace(&mut self.manual, false);
        if was_manual || matches!(self.status.state, State::Off | State::Error) {
            self.wanted = None;
            self.auto_start(sched, None);
        }
    }

    /// Auto's slow-machine step: stop the graphics-card engine and start the processor one. False if the processor
    /// cannot start either (then the caller pauses the voices).
    pub fn step_down(&mut self, sched: &mut Schedule) -> bool {
        self.ensure(sched, Some(Device::Cpu));
        self.status.state != State::Error
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_media::llm_chat::MODEL;
    use std::cell::RefCell;
    use std::rc::Rc;

    #[derive(Default)]
    struct Log<M> {
        made: usize,
        sent: Vec<Vec<M>>,
        terminated: Vec<bool>,
    }
    struct Fake<M>(usize, Rc<RefCell<Log<M>>>);
    impl<M> Worker for Fake<M> {
        type Message = M;
        fn post(&mut self, m: M) {
            self.1.borrow_mut().sent[self.0].push(m);
        }
        fn terminate(&mut self) {
            self.1.borrow_mut().terminated[self.0] = true;
        }
    }
    fn factory<M: 'static>() -> (Rc<RefCell<Log<M>>>, impl FnMut() -> Fake<M>) {
        let log = Rc::new(RefCell::new(Log {
            made: 0,
            sent: vec![],
            terminated: vec![],
        }));
        let l = log.clone();
        (log, move || {
            let mut b = l.borrow_mut();
            b.made += 1;
            b.sent.push(vec![]);
            b.terminated.push(false);
            Fake(b.made - 1, l.clone())
        })
    }

    /// `llmRestart.test.ts`: a lost graphics device starts the model again on the same device.
    #[test]
    fn a_lost_graphics_device_starts_the_model_again_on_the_same_device() {
        let (log, spawn) = factory::<ToLlm>();
        let mut s = Schedule::new();
        let mut llm = LlmService::new(spawn);
        s.start_models();
        llm.ensure(&mut s, 0.0, Some(Device::Gpu));
        assert_eq!(log.borrow().made, 1);
        assert!(matches!(
            log.borrow().sent[0][..],
            [ToLlm::Load {
                device: Device::Gpu
            }]
        ));
        llm.on_message(
            &mut s,
            1.0,
            FromLlm::Error {
                id: None,
                message: "graphics device lost".into(),
                restart: true,
            },
        );
        assert!(log.borrow().terminated[0]);
        assert_eq!(log.borrow().made, 2);
        assert!(matches!(
            log.borrow().sent[1][..],
            [ToLlm::Load {
                device: Device::Gpu
            }]
        ));
        assert_eq!(llm.status.state, State::Loading);
        llm.unload(&mut s);
    }

    #[test]
    fn the_files_name_their_caches_apart_from_the_ts_clients() {
        assert!(
            llm_cache().starts_with("littlelives-rs-llm-")
                && !llm_cache().starts_with("littlelives-llm-")
        );
        assert!(
            voice_cache().starts_with("littlelives-rs-voice-")
                && !voice_cache().starts_with("littlelives-voice-")
        );
        let f = llm_files("https://x.test/");
        assert_eq!(f[0].url, "https://x.test/llm/lfm2.5-350m/model.llpkz");
        assert!(crate::files::packed(&f[0].url) && !crate::files::packed(&f[1].url));
        assert!(
            voice_files("/")
                .iter()
                .all(|f| f.sha256.as_deref().is_some_and(|s| s.len() == 64))
        );
    }

    #[test]
    fn it_restarts_only_a_few_times_and_never_without_the_flag() {
        let (log, spawn) = factory::<ToLlm>();
        let mut s = Schedule::new();
        let mut llm = LlmService::new(spawn);
        s.start_models();
        llm.ensure(&mut s, 0.0, Some(Device::Gpu));
        for _ in 0..MAX_RESTARTS {
            llm.on_message(
                &mut s,
                0.0,
                FromLlm::Error {
                    id: None,
                    message: "lost".into(),
                    restart: true,
                },
            );
        }
        assert_eq!(log.borrow().made, 1 + MAX_RESTARTS as usize);
        llm.on_message(
            &mut s,
            0.0,
            FromLlm::Error {
                id: None,
                message: "lost".into(),
                restart: true,
            },
        );
        assert_eq!(llm.status.state, State::Error);
        assert_eq!(log.borrow().made, 1 + MAX_RESTARTS as usize);
    }

    #[test]
    fn a_start_waits_for_models_to_start_and_a_reply_for_its_turn_and_its_deadline() {
        let (log, spawn) = factory::<ToLlm>();
        let mut s = Schedule::new();
        let mut llm = LlmService::new(spawn);
        let ask = |deadline| Ask {
            messages: vec![],
            params: MODEL.defaults.clone(),
            reply: String::new(),
            lead: String::new(),
            deadline,
        };
        let late = llm.generate(&mut s, 0.0, ask(100.0));
        let a = llm.generate(&mut s, 0.0, ask(f64::MAX));
        assert_eq!(log.borrow().made, 0, "models may not start yet");
        s.start_models();
        llm.poll(&mut s, 10.0);
        assert_eq!(log.borrow().made, 1);
        llm.on_message(&mut s, 11.0, FromLlm::Ready { ms: 5.0 });
        // A job holds the card: the reply waits for its turn, and the late one is skipped at its deadline.
        let card = s.request(Want::Slot(Device::Gpu));
        llm.poll(&mut s, 50.0);
        assert!(
            !log.borrow().sent[0]
                .iter()
                .any(|m| matches!(m, ToLlm::Generate { .. }))
        );
        llm.poll(&mut s, 150.0);
        assert!(matches!(llm.take_outcomes()[..], [(id, Outcome::Skipped)] if id == late));
        s.free(card);
        llm.poll(&mut s, 160.0);
        assert!(
            log.borrow().sent[0]
                .iter()
                .any(|m| matches!(m, ToLlm::Generate { id, .. } if *id == a))
        );
        // The card is the reply's until it is done.
        let other = s.request(Want::Slot(Device::Gpu));
        assert!(!s.granted(other));
        llm.on_message(&mut s, 170.0, FromLlm::Skipped { id: a });
        assert!(s.granted(other));
        assert_eq!(llm.stats(170.0).skipped, 2);
    }

    fn vs(device: DeviceMode) -> VoiceSettings {
        VoiceSettings {
            voices: true,
            device,
            language: "en".into(),
        }
    }
    fn voice() -> VoiceParams {
        VoiceParams {
            style: "M1".into(),
            pitch: 1.0,
            depth: 1.0,
            speed: 1.0,
        }
    }
    fn clip(n: usize) -> Clip {
        Clip {
            samples: vec![0.5; n],
            visemes: vec![0.0, 0.0],
        }
    }

    #[test]
    fn auto_voices_start_on_the_card_and_step_down_to_the_processor_when_it_fails() {
        let (log, spawn) = factory::<ToVoice>();
        let mut s = Schedule::new();
        let mut v = VoiceService::new(vs(DeviceMode::Auto), spawn);
        v.apply_settings(&mut s);
        assert_eq!(log.borrow().made, 0);
        s.start_models();
        v.poll(&mut s);
        assert!(matches!(
            log.borrow().sent[0][..],
            [ToVoice::Load {
                device: Device::Gpu
            }]
        ));
        v.on_message(
            &mut s,
            0.0,
            FromVoice::Error {
                id: None,
                message: "no device".into(),
                restart: false,
            },
        );
        assert!(log.borrow().terminated[0]);
        assert!(matches!(
            log.borrow().sent[1][..],
            [ToVoice::Load {
                device: Device::Cpu
            }]
        ));
        assert_eq!(v.status.device, Some(Device::Cpu));
        // A manual card is never overridden.
        let (log, spawn) = factory::<ToVoice>();
        let mut v = VoiceService::new(vs(DeviceMode::Gpu), spawn);
        v.apply_settings(&mut s);
        v.on_message(
            &mut s,
            0.0,
            FromVoice::Error {
                id: None,
                message: "no device".into(),
                restart: false,
            },
        );
        assert_eq!(log.borrow().made, 1);
        assert_eq!(v.status.state, State::Error);
    }

    #[test]
    fn lines_are_made_one_at_a_time_and_a_paused_session_does_not_start_the_engine() {
        let (log, spawn) = factory::<ToVoice>();
        let mut s = Schedule::new();
        s.start_models();
        let mut v = VoiceService::new(vs(DeviceMode::Auto), spawn);
        v.pause(&mut s);
        v.apply_settings(&mut s);
        assert_eq!(log.borrow().made, 0);
        v.resume();
        let a = v.synthesize(&mut s, "Hello.", &voice());
        let b = v.synthesize(&mut s, "Again.", &voice());
        v.on_message(&mut s, 0.0, FromVoice::Ready { ms: 1.0 });
        v.poll(&mut s);
        let speaks = |log: &Rc<RefCell<Log<ToVoice>>>| {
            log.borrow().sent[0]
                .iter()
                .filter(|m| matches!(m, ToVoice::Speak { .. }))
                .count()
        };
        assert_eq!(speaks(&log), 1);
        v.on_message(
            &mut s,
            5.0,
            FromVoice::Audio {
                id: a,
                clip: clip(24_000),
                ms: 100.0,
                timing: LineTiming::default(),
            },
        );
        v.poll(&mut s);
        assert_eq!(speaks(&log), 2);
        v.on_message(
            &mut s,
            6.0,
            FromVoice::Audio {
                id: b,
                clip: clip(48_000),
                ms: 200.0,
                timing: LineTiming::default(),
            },
        );
        assert_eq!(v.take_outcomes().len(), 2);
        let st = v.stats(6.0);
        assert_eq!((st.lines, st.avg_ms), (2, 150.0));
        assert!((st.rtf - 0.1).abs() < 1e-9);
    }

    #[test]
    fn the_clip_cache_keeps_the_newest_and_counts_hits() {
        let (_, spawn) = factory::<ToVoice>();
        let mut v = VoiceService::new(vs(DeviceMode::Auto), spawn);
        let big = clip(CACHE_BYTES / 8 / 4 - 8);
        for i in 0..10 {
            v.keep(&format!("line {i}"), &voice(), &big);
        }
        assert!(v.stats(0.0).cache_bytes <= CACHE_BYTES);
        assert!(!v.has_clip("line 0", &voice()) && v.has_clip("line 9", &voice()));
        assert_eq!(v.cached_clip("line 9", &voice()), Some(big));
        assert_eq!(v.stats(0.0).cache_hits, 1);
        v.keep("too big", &voice(), &clip(CACHE_BYTES));
        assert!(!v.has_clip("too big", &voice()));
    }
}
