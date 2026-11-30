//! The ML worker's side of the services and the page's side (the same adapters the client will use), in wasm.
//!
//! - **In the worker** (`handle`, called first by `ml_main`): `load` streams a model's files (`files`: the Cache API,
//!   fetch, gunzip, the incremental SHA-256) straight into its GPU buffers, `generate` and `speak` run one after
//!   another, `abort` is a flag the generation loop asks after each token. A lost graphics device is told to the
//!   service (`restart`), which starts a new worker.
//! - **On the page or in the client** (`WebWorker`, `Hub`): the services over real workers, one worker a model (each
//!   its own wasm instance and GPU device, as today's two workers), and `ml_service_page` (`window.__mlService`),
//!   which runs the device test through them for `tools/bench`.
//!
//! Messages are plain JS objects with a `type` (the TS client's protocol, `web/src/llm/protocol.ts`), samples and
//! visemes as transferred `Float32Array`s.

use super::*;
use crate::devices::{self, DeviceTest, Env, Store};
use crate::files::{self, Step, web::Web};
use crate::llm::generate::{Engine, Stop};
use crate::llm::gpu::GpuLlm;
use crate::llm::tokenizer::Tokenizer;
use crate::spike::pack;
use crate::spike::web::{Loader as LlmLoader, STAGE as LLM_STAGE, get, gpu, now, num, obj, set};
use crate::tts::gpu::GpuBackend;
use crate::tts::web::Loader as TtsLoader;
use crate::tts::{Backend, CpuBackend, Model, Voice, synthesize};
use client_media::llm_chat::{ChatRole, MODEL, format_chat};
use client_media::talk_prompt::TalkText;
use js_sys::{Array, Float32Array, Object, Promise, Reflect, Uint32Array};
use sha2::{Digest, Sha256};
use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::rc::{Rc, Weak};
use std::task::{Context, Poll, Waker};
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, spawn_local};

fn scope() -> web_sys::DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

fn post(v: &JsValue) {
    let _ = scope().post_message(v);
}

fn post_with(v: &JsValue, transfer: &Array) {
    let _ = scope().post_message_with_transfer(v, transfer);
}

fn wall() -> f64 {
    js_sys::Date::now()
}

fn device_of(s: &str) -> Device {
    if s == "cpu" { Device::Cpu } else { Device::Gpu }
}

// ---- messages -----------------------------------------------------------------------------------------------------

fn encode_params(p: &GenParams) -> Object {
    let o = obj(&[
        ("maxTokens", p.max_tokens.into()),
        ("temperature", p.temperature.into()),
        ("topK", p.top_k.into()),
        ("topP", p.top_p.into()),
        ("repetitionPenalty", p.repetition_penalty.into()),
        ("seed", p.seed.into()),
    ]);
    if let Some(b) = p.stop_at_newline {
        set(&o, "stopAtNewline", b);
    }
    for (k, v) in [("stopAt", &p.stop_at), ("avoidStart", &p.avoid_start)] {
        if let Some(v) = v {
            set(
                &o,
                k,
                v.iter().map(|s| JsValue::from_str(s)).collect::<Array>(),
            );
        }
    }
    if let Some(n) = p.sentences {
        set(&o, "sentences", n);
    }
    o
}

fn strings(v: &JsValue) -> Option<Vec<String>> {
    v.is_object().then(|| {
        Array::from(v)
            .iter()
            .filter_map(|s| s.as_string())
            .collect()
    })
}

fn decode_params(o: &JsValue) -> GenParams {
    let d = &MODEL.defaults;
    GenParams {
        max_tokens: num(o, "maxTokens", d.max_tokens),
        temperature: num(o, "temperature", d.temperature),
        top_k: num(o, "topK", d.top_k),
        top_p: num(o, "topP", d.top_p),
        repetition_penalty: num(o, "repetitionPenalty", d.repetition_penalty),
        seed: num(o, "seed", d.seed),
        stop_at_newline: get(o, "stopAtNewline").as_bool(),
        stop_at: strings(&get(o, "stopAt")),
        avoid_start: strings(&get(o, "avoidStart")),
        sentences: get(o, "sentences").as_f64(),
    }
}

fn role_name(r: ChatRole) -> &'static str {
    match r {
        ChatRole::System => "system",
        ChatRole::User => "user",
        ChatRole::Assistant => "assistant",
    }
}

fn encode_result(r: &GenResult) -> Object {
    obj(&[
        ("text", r.text.clone().into()),
        ("ids", Uint32Array::from(&r.ids[..]).into()),
        ("promptTokens", (r.prompt_tokens as f64).into()),
        ("cachedTokens", (r.cached_tokens as f64).into()),
        ("prefillMs", r.prefill_ms.into()),
        ("decodeMs", r.decode_ms.into()),
        ("stop", r.stop.as_str().into()),
        ("nonFinite", r.non_finite.into()),
        ("runMs", r.run_ms.into()),
        ("readMs", r.read_ms.into()),
        ("pickMs", r.pick_ms.into()),
        ("decodeTokens", (r.decode_tokens as f64).into()),
        ("submits", (r.submits as f64).into()),
        ("wasted", (r.wasted as f64).into()),
    ])
}

fn decode_result(o: &JsValue) -> GenResult {
    let n = |k| num(o, k, 0.0);
    GenResult {
        text: get(o, "text").as_string().unwrap_or_default(),
        ids: get(o, "ids")
            .dyn_into::<Uint32Array>()
            .map(|a| a.to_vec())
            .unwrap_or_default(),
        prompt_tokens: n("promptTokens") as usize,
        cached_tokens: n("cachedTokens") as usize,
        prefill_ms: n("prefillMs"),
        decode_ms: n("decodeMs"),
        stop: get(o, "stop")
            .as_string()
            .and_then(|s| Stop::parse(&s))
            .unwrap_or(Stop::Length),
        non_finite: get(o, "nonFinite").is_truthy(),
        run_ms: n("runMs"),
        read_ms: n("readMs"),
        pick_ms: n("pickMs"),
        decode_tokens: n("decodeTokens") as usize,
        submits: n("submits") as usize,
        wasted: n("wasted") as usize,
    }
}

/// A message on its way to a worker.
pub trait Wire {
    fn encode(&self) -> JsValue;
}

impl Wire for ToLlm {
    fn encode(&self) -> JsValue {
        match self {
            ToLlm::Load { device } => obj(&[
                ("type", "load".into()),
                ("model", "llm".into()),
                ("device", device.as_str().into()),
            ])
            .into(),
            ToLlm::Generate {
                id,
                messages,
                reply,
                lead,
                params,
                deadline,
            } => obj(&[
                ("type", "generate".into()),
                ("id", (*id).into()),
                (
                    "messages",
                    messages
                        .iter()
                        .map(|m| {
                            JsValue::from(obj(&[
                                ("role", role_name(m.role).into()),
                                ("content", m.content.clone().into()),
                            ]))
                        })
                        .collect::<Array>()
                        .into(),
                ),
                ("reply", reply.clone().into()),
                ("lead", lead.clone().into()),
                ("params", encode_params(params).into()),
                ("deadline", (*deadline).into()),
            ])
            .into(),
            ToLlm::Abort { id } => obj(&[("type", "abort".into()), ("id", (*id).into())]).into(),
        }
    }
}

impl Wire for ToVoice {
    fn encode(&self) -> JsValue {
        match self {
            ToVoice::Load { device } => obj(&[
                ("type", "load".into()),
                ("model", "voice".into()),
                ("device", device.as_str().into()),
            ])
            .into(),
            ToVoice::Speak { id, text, voice } => obj(&[
                ("type", "speak".into()),
                ("id", (*id).into()),
                ("text", text.clone().into()),
                (
                    "voice",
                    obj(&[
                        ("style", voice.style.clone().into()),
                        ("pitch", voice.pitch.into()),
                        ("depth", voice.depth.into()),
                        ("speed", voice.speed.into()),
                    ])
                    .into(),
                ),
            ])
            .into(),
        }
    }
}

fn decode_llm(d: &JsValue) -> Option<FromLlm> {
    let id = get(d, "id").as_f64().map(|x| x as u32);
    Some(match get(d, "type").as_string()?.as_str() {
        "progress" => FromLlm::Progress {
            loaded: num(d, "loaded", 0.0),
            total: num(d, "total", 0.0),
        },
        "ready" => FromLlm::Ready {
            ms: num(d, "ms", 0.0),
        },
        "done" => FromLlm::Done {
            id: id?,
            result: decode_result(&get(d, "result")),
        },
        "skipped" => FromLlm::Skipped { id: id? },
        "error" => FromLlm::Error {
            id,
            message: get(d, "message").as_string().unwrap_or_default(),
            restart: get(d, "restart").is_truthy(),
        },
        _ => return None,
    })
}

fn decode_voice(d: &JsValue) -> Option<FromVoice> {
    let id = get(d, "id").as_f64().map(|x| x as u32);
    Some(match get(d, "type").as_string()?.as_str() {
        "progress" => FromVoice::Progress {
            loaded: num(d, "loaded", 0.0),
            total: num(d, "total", 0.0),
        },
        "ready" => FromVoice::Ready {
            ms: num(d, "ms", 0.0),
        },
        "audio" => {
            let f = |k| {
                get(d, k)
                    .dyn_into::<Float32Array>()
                    .map(|a| a.to_vec())
                    .unwrap_or_default()
            };
            let t = get(d, "timing");
            FromVoice::Audio {
                id: id?,
                clip: Clip {
                    samples: f("samples"),
                    visemes: f("visemes"),
                },
                ms: num(d, "ms", 0.0),
                timing: LineTiming {
                    front: num(&t, "front", 0.0),
                    back: num(&t, "back", 0.0),
                },
            }
        }
        "error" => FromVoice::Error {
            id,
            message: get(d, "message").as_string().unwrap_or_default(),
            restart: get(d, "restart").is_truthy(),
        },
        _ => return None,
    })
}

// ---- in the ML worker ---------------------------------------------------------------------------------------------

enum Back {
    Gpu(GpuBackend),
    /// The whole pack in wasm memory, where its weights start, and the arena between lines.
    Cpu {
        bytes: Vec<u8>,
        data_at: usize,
        arena: Vec<f32>,
    },
}

struct VoiceEngine {
    model: Model,
    back: Back,
    g2p: voice::G2p,
}

thread_local! {
    static LLM: RefCell<Option<Rc<RefCell<Engine>>>> = const { RefCell::new(None) };
    static VOICE: RefCell<Option<Rc<RefCell<VoiceEngine>>>> = const { RefCell::new(None) };
    static ABORTED: RefCell<HashSet<u32>> = RefCell::new(HashSet::new());
    static QUEUE: RefCell<std::collections::VecDeque<JsValue>> = const { RefCell::new(std::collections::VecDeque::new()) };
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    static LOADING: Cell<bool> = const { Cell::new(false) };
}

/// Takes a service message (anything with a `type`): true if it was one.
pub fn handle(d: &JsValue) -> bool {
    let Some(t) = get(d, "type").as_string() else {
        return false;
    };
    match t.as_str() {
        "load" => {
            if !LOADING.get() {
                LOADING.set(true);
                let d = d.clone();
                spawn_local(async move {
                    let device = device_of(&get(&d, "device").as_string().unwrap_or_default());
                    let r = if get(&d, "model").as_string().as_deref() == Some("voice") {
                        load_voice(device).await
                    } else {
                        load_llm(device).await
                    };
                    match r {
                        Ok(ms) => post(&obj(&[("type", "ready".into()), ("ms", ms.into())])),
                        Err(e) => {
                            LOADING.set(false);
                            post(&obj(&[("type", "error".into()), ("message", e.into())]));
                        }
                    }
                });
            }
        }
        "generate" | "speak" => {
            QUEUE.with(|q| q.borrow_mut().push_back(d.clone()));
            if !RUNNING.replace(true) {
                spawn_local(drain());
            }
        }
        "abort" => {
            let id = num(d, "id", -1.0) as u32;
            ABORTED.with(|a| a.borrow_mut().insert(id));
        }
        _ => return false,
    }
    true
}

/// Replies and lines one after another.
async fn drain() {
    while let Some(d) = QUEUE.with(|q| q.borrow_mut().pop_front()) {
        let id = num(&d, "id", 0.0) as u32;
        let r = if get(&d, "type").as_string().as_deref() == Some("speak") {
            speak(&d, id).await
        } else {
            write(&d, id).await
        };
        if let Err(message) = r {
            post(&obj(&[
                ("type", "error".into()),
                ("id", id.into()),
                ("message", message.into()),
            ]));
        }
        ABORTED.with(|a| a.borrow_mut().remove(&id));
    }
    RUNNING.set(false);
}

fn lost(device: &wgpu::Device) {
    device.set_device_lost_callback(|_, message| {
        post(&obj(&[
            ("type", "error".into()),
            ("message", format!("graphics device lost: {message}").into()),
            ("restart", true.into()),
        ]));
    });
}

/// Progress to the service, at most every 100 ms.
fn progress() -> impl FnMut(u64, u64) {
    let mut last = f64::MIN;
    move |loaded, total| {
        let t = now();
        if t - last >= 100.0 || loaded == total {
            last = t;
            post(&obj(&[
                ("type", "progress".into()),
                ("loaded", (loaded as f64).into()),
                ("total", (total as f64).into()),
            ]));
        }
    }
}

fn fail(e: String) -> Step {
    Box::pin(async move { Err(e) })
}

/// The language model: its files streamed (Cache API, gunzip, SHA-256 checked) to the GPU, the tokenizer's table, the
/// engine. Resolves with the load time.
async fn load_llm(device: Device) -> Result<f64, String> {
    let started = now();
    if device == Device::Cpu {
        return Err("the language model has no processor path in the Rust client yet".into());
    }
    let (dev, queue, _) = gpu().await?;
    lost(&dev);
    let model: Rc<RefCell<Option<GpuLlm>>> = Rc::new(RefCell::new(None));
    let loader = Rc::new(RefCell::new(LlmLoader {
        head: vec![],
        header: None,
        model: model.clone(),
        at: 0,
        tensor: 0,
        stage: Vec::with_capacity(LLM_STAGE),
        staged_from: 0,
        sha: Sha256::new(),
        hash: false,
        total: 0,
    }));
    let dq = Rc::new(RefCell::new(Some((dev, queue))));
    let table = Rc::new(RefCell::new(Vec::new()));
    let files = llm_files(&crate::spike::web::site_root(&location_href()));
    let mut sink = |i: usize, bytes: &[u8]| -> Option<Step> {
        if i == 1 {
            table.borrow_mut().extend_from_slice(bytes);
            return None;
        }
        let mut l = loader.borrow_mut();
        if l.header.is_none() {
            l.head.extend_from_slice(bytes);
            let n = pack::header_len(&l.head)
                .ok()
                .filter(|&n| l.head.len() >= n)?;
            let h = match pack::header(&l.head[..n]) {
                Ok(h) => h,
                Err(e) => return Some(fail(e)),
            };
            let head = std::mem::take(&mut l.head);
            l.header = Some(h.clone());
            let (model, loader2, dq) = (model.clone(), loader.clone(), dq.clone());
            return Some(Box::pin(async move {
                let (d, q) = dq
                    .borrow_mut()
                    .take()
                    .ok_or("the pack's header came twice")?;
                *model.borrow_mut() = Some(GpuLlm::new(d, q, &h, CTX).await?);
                loader2.borrow_mut().feed(&head)
            }));
        }
        l.feed(bytes).err().map(fail)
    };
    files::fetch_files(
        &Web,
        LLM_CACHE_PREFIX,
        &llm_cache(),
        &files,
        false,
        &mut sink,
        &mut progress(),
    )
    .await?;
    let gpu_llm = model.borrow_mut().take().ok_or("the pack had no header")?;
    // All the writes reached the GPU: the load ends there.
    gpu_llm.flush().await;
    let tokenizer = Tokenizer::from_table(&table.borrow())?;
    let engine = Engine::new(gpu_llm, tokenizer, MODEL.stop);
    LLM.with(|l| *l.borrow_mut() = Some(Rc::new(RefCell::new(engine))));
    Ok(now() - started)
}

/// Positions the KV cache holds (a line's prompt and reply are under 800 tokens).
const CTX: usize = 1024;

fn location_href() -> String {
    get(&get(&js_sys::global(), "location"), "href")
        .as_string()
        .unwrap_or_default()
}

async fn load_voice(device: Device) -> Result<f64, String> {
    let started = now();
    let files = voice_files(&crate::spike::web::site_root(&location_href()));
    let lex = Rc::new(RefCell::new(Vec::new()));
    let engine = if device == Device::Cpu {
        let bytes = Rc::new(RefCell::new(Vec::new()));
        let mut sink = |i: usize, c: &[u8]| -> Option<Step> {
            (if i == 0 { &bytes } else { &lex })
                .borrow_mut()
                .extend_from_slice(c);
            None
        };
        files::fetch_files(
            &Web,
            VOICE_CACHE_PREFIX,
            &voice_cache(),
            &files,
            false,
            &mut sink,
            &mut progress(),
        )
        .await?;
        let bytes = std::mem::take(&mut *bytes.borrow_mut());
        let p = pack::Pack::read(bytes)?;
        let model = Model::new(p.header.clone(), &p.bytes, 0)?;
        let data_at = p.header.data_at;
        let mut arena = vec![];
        {
            let mut b = CpuBackend {
                weights: &p.bytes[data_at..],
                arena: std::mem::take(&mut arena),
            };
            model.init(&mut b);
            arena = b.arena;
        }
        (
            model,
            Back::Cpu {
                bytes: p.bytes,
                data_at,
                arena,
            },
        )
    } else {
        let (dev, queue, _) = gpu().await?;
        lost(&dev);
        let backend = Rc::new(RefCell::new(GpuBackend::new(dev, queue, 0).await));
        let loader = Rc::new(RefCell::new(TtsLoader {
            head: vec![],
            header: None,
            gpu_end: 0,
            at: 0,
            stage: Vec::with_capacity(crate::tts::web::STAGE),
            staged_at: 0,
            tail: vec![],
            backend: backend.clone(),
        }));
        let l2 = loader.clone();
        let mut sink = |i: usize, c: &[u8]| -> Option<Step> {
            if i == 1 {
                lex.borrow_mut().extend_from_slice(c);
                return None;
            }
            l2.borrow_mut().feed(c).err().map(fail)
        };
        files::fetch_files(
            &Web,
            VOICE_CACHE_PREFIX,
            &voice_cache(),
            &files,
            false,
            &mut sink,
            &mut progress(),
        )
        .await?;
        drop(l2);
        let held = "voice: the loader still held";
        let mut l = Rc::try_unwrap(loader).map_err(|_| held)?.into_inner();
        l.flush();
        let header = l.header.take().ok_or("tts pack: no header")?;
        let model = Model::new(header, &l.tail, l.gpu_end)?;
        drop(l);
        let mut b = Rc::try_unwrap(backend).map_err(|_| held)?.into_inner();
        b.clock = Some(now);
        model.init(&mut b);
        let _ = b.read(0, 1).await;
        (model, Back::Gpu(b))
    };
    let lexicon =
        String::from_utf8(std::mem::take(&mut *lex.borrow_mut())).map_err(|e| e.to_string())?;
    let g2p = voice::G2p::new(voice::Lexicon::parse(&lexicon));
    let (model, back) = engine;
    VOICE.with(|v| *v.borrow_mut() = Some(Rc::new(RefCell::new(VoiceEngine { model, back, g2p }))));
    Ok(now() - started)
}

// (`drain` runs one job at a time and a load only fills an empty slot: nothing else borrows the engine.)
#[allow(clippy::await_holding_refcell_ref)]
async fn write(d: &JsValue, id: u32) -> Result<(), String> {
    let engine = LLM
        .with(|l| l.borrow().clone())
        .ok_or("language model not loaded")?;
    let deadline = num(d, "deadline", f64::MAX);
    let messages: Vec<client_media::llm_chat::ChatMessage> = Array::from(&get(d, "messages"))
        .iter()
        .map(|m| client_media::llm_chat::ChatMessage {
            role: match get(&m, "role").as_string().as_deref() {
                Some("system") => ChatRole::System,
                Some("assistant") => ChatRole::Assistant,
                _ => ChatRole::User,
            },
            content: get(&m, "content").as_string().unwrap_or_default(),
        })
        .collect();
    let user_aborted = || ABORTED.with(|a| a.borrow().contains(&id));
    if user_aborted() || wall() > deadline {
        post(&obj(&[("type", "skipped".into()), ("id", id.into())]));
        return Ok(());
    }
    let prompt = format_chat(
        &MODEL.chat,
        &messages,
        &get(d, "reply").as_string().unwrap_or_default(),
        &get(d, "lead").as_string().unwrap_or_default(),
    );
    let params = decode_params(&get(d, "params"));
    let mut e = engine.borrow_mut();
    let mut r = e
        .generate(
            &prompt.parts,
            &params,
            &|| user_aborted() || wall() > deadline,
            true,
            &now,
        )
        .await?;
    // Out of time with something written: what is there (the caller keeps the finished sentences).
    if r.stop == Stop::Aborted {
        if user_aborted() || r.ids.is_empty() {
            post(&obj(&[("type", "skipped".into()), ("id", id.into())]));
            return Ok(());
        }
        r.stop = Stop::Deadline;
    }
    post(&obj(&[
        ("type", "done".into()),
        ("id", id.into()),
        ("result", encode_result(&r).into()),
    ]));
    Ok(())
}

#[allow(clippy::await_holding_refcell_ref)]
async fn speak(d: &JsValue, id: u32) -> Result<(), String> {
    let engine = VOICE
        .with(|v| v.borrow().clone())
        .ok_or("voice model not loaded")?;
    let v = get(d, "voice");
    let voice = Voice {
        style: get(&v, "style").as_string().unwrap_or_default(),
        pitch: num(&v, "pitch", 1.0) as f32,
        depth: num(&v, "depth", 1.0) as f32,
        speed: num(&v, "speed", 1.0),
    };
    let text = get(d, "text").as_string().unwrap_or_default();
    let started = now();
    let mut e = engine.borrow_mut();
    let VoiceEngine { model, back, g2p } = &mut *e;
    let line = match back {
        Back::Gpu(b) => synthesize(model, b, g2p, &text, &voice, &now).await?,
        Back::Cpu {
            bytes,
            data_at,
            arena,
        } => {
            let mut b = CpuBackend {
                weights: &bytes[*data_at..],
                arena: std::mem::take(arena),
            };
            let r = synthesize(model, &mut b, g2p, &text, &voice, &now).await;
            *arena = b.arena;
            r?
        }
    };
    let (samples, visemes) = (
        Float32Array::from(&line.samples[..]),
        Float32Array::from(&line.visemes[..]),
    );
    let msg = obj(&[
        ("type", "audio".into()),
        ("id", id.into()),
        ("samples", samples.clone().into()),
        ("visemes", visemes.clone().into()),
        ("ms", (now() - started).into()),
        (
            "timing",
            obj(&[
                ("front", line.timing.front.into()),
                ("back", line.timing.back.into()),
            ])
            .into(),
        ),
    ]);
    post_with(&msg, &Array::of2(&samples.buffer(), &visemes.buffer()));
    Ok(())
}

// ---- on the page or in the client -----------------------------------------------------------------------------------

/// One ML worker: its messages are held until it says it is ready (its entry drops what comes before its handler).
pub struct WebWorker<M> {
    w: web_sys::Worker,
    ready: Rc<Cell<bool>>,
    held: Rc<RefCell<Vec<JsValue>>>,
    _on: Closure<dyn FnMut(web_sys::MessageEvent)>,
    _err: Closure<dyn FnMut(web_sys::ErrorEvent)>,
    _m: std::marker::PhantomData<M>,
}

impl<M> WebWorker<M> {
    /// Starts the worker at `url` (the generated entry) with `module` (the ML module, compiled); `route` takes what it
    /// sends.
    pub fn spawn(
        url: &str,
        module: &JsValue,
        route: impl Fn(JsValue) + 'static,
        failed: impl Fn(String) + 'static,
    ) -> WebWorker<M> {
        let opts = web_sys::WorkerOptions::new();
        opts.set_type(web_sys::WorkerType::Module);
        let w = web_sys::Worker::new_with_options(url, &opts).expect("an ML worker");
        let (ready, held) = (
            Rc::new(Cell::new(false)),
            Rc::new(RefCell::new(Vec::<JsValue>::new())),
        );
        let (r2, h2, w2) = (ready.clone(), held.clone(), w.clone());
        let on =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
                let d = e.data();
                if get(&d, "ready").is_truthy() {
                    r2.set(true);
                    for m in h2.borrow_mut().drain(..) {
                        let _ = w2.post_message(&m);
                    }
                } else {
                    route(d);
                }
            });
        w.set_onmessage(Some(on.as_ref().unchecked_ref()));
        let err = Closure::<dyn FnMut(web_sys::ErrorEvent)>::new(move |e: web_sys::ErrorEvent| {
            failed(e.message())
        });
        w.set_onerror(Some(err.as_ref().unchecked_ref()));
        let _ = w.post_message(&obj(&[("module", module.clone())]));
        WebWorker {
            w,
            ready,
            held,
            _on: on,
            _err: err,
            _m: std::marker::PhantomData,
        }
    }
}

impl<M: Wire> Worker for WebWorker<M> {
    type Message = M;
    fn post(&mut self, m: M) {
        let v = m.encode();
        // (Where the files are: the worker finds them from its own address.)
        if self.ready.get() {
            let _ = self.w.post_message(&v);
        } else {
            self.held.borrow_mut().push(v);
        }
    }
    fn terminate(&mut self) {
        self.w.terminate();
    }
}

/// The schedule and both services over real workers: what the client's ML part is.
pub struct Hub {
    pub sched: Schedule,
    pub llm: LlmService<WebWorker<ToLlm>>,
    pub voice: VoiceService<WebWorker<ToVoice>>,
    wakers: Vec<Waker>,
    /// What the services finished, until `PageEnv` (or the client) takes it by id.
    pub llm_out: Vec<(u32, Outcome<GenResult>)>,
    pub voice_out: Vec<(u32, Outcome<Clip>)>,
    /// Called after each pump (the client asks for a frame: the voices' director takes what came).
    pub on_pump: Option<Rc<dyn Fn()>>,
}

pub type HubRef = Rc<RefCell<Hub>>;

impl Hub {
    /// The hub on the page that runs this module (the bench pages).
    pub fn new(worker_url: &str, settings: VoiceSettings) -> HubRef {
        Hub::with_module(worker_url, wasm_bindgen::module(), settings)
    }

    /// The hub of another module's thread (the client's): the workers start `module`, the ML module compiled.
    pub fn with_module(worker_url: &str, module: JsValue, settings: VoiceSettings) -> HubRef {
        let url = worker_url.to_string();
        let module2 = module.clone();
        Rc::new_cyclic(|me: &Weak<RefCell<Hub>>| {
            let (m1, m2, m3, m4) = (me.clone(), me.clone(), me.clone(), me.clone());
            let u2 = url.clone();
            let llm = LlmService::new(move || {
                let (a, b) = (m1.clone(), m2.clone());
                WebWorker::spawn(
                    &url,
                    &module,
                    move |d| {
                        if let (Some(m), Some(h)) = (decode_llm(&d), a.upgrade()) {
                            let mut hub = h.borrow_mut();
                            let Hub { sched, llm, .. } = &mut *hub;
                            llm.on_message(sched, now(), m);
                            hub.pump();
                        }
                    },
                    move |e| {
                        if let Some(h) = b.upgrade() {
                            let mut hub = h.borrow_mut();
                            let Hub { sched, llm, .. } = &mut *hub;
                            llm.on_message(
                                sched,
                                now(),
                                FromLlm::Error {
                                    id: None,
                                    message: e,
                                    restart: false,
                                },
                            );
                            hub.pump();
                        }
                    },
                )
            });
            let voice = VoiceService::new(settings, move || {
                let (a, b) = (m3.clone(), m4.clone());
                WebWorker::spawn(
                    &u2,
                    &module2,
                    move |d| {
                        if let (Some(m), Some(h)) = (decode_voice(&d), a.upgrade()) {
                            let mut hub = h.borrow_mut();
                            let Hub { sched, voice, .. } = &mut *hub;
                            voice.on_message(sched, now(), m);
                            hub.pump();
                        }
                    },
                    move |e| {
                        if let Some(h) = b.upgrade() {
                            let mut hub = h.borrow_mut();
                            let Hub { sched, voice, .. } = &mut *hub;
                            voice.on_message(
                                sched,
                                now(),
                                FromVoice::Error {
                                    id: None,
                                    message: e,
                                    restart: false,
                                },
                            );
                            hub.pump();
                        }
                    },
                )
            });
            RefCell::new(Hub {
                sched: Schedule::new(),
                llm,
                voice,
                wakers: vec![],
                llm_out: vec![],
                voice_out: vec![],
                on_pump: None,
            })
        })
    }

    /// Moves everything that waits (holds forgotten, starts, turns, deadlines) and wakes what waits on a change.
    pub fn pump(&mut self) {
        for reason in self.sched.tick(now()) {
            web_sys::console::warn_1(
                &format!("[ml] inference was held off ({reason}) and never let go: letting go")
                    .into(),
            );
        }
        self.llm.poll(&mut self.sched, wall());
        self.voice.poll(&mut self.sched);
        self.llm_out.extend(self.llm.take_outcomes());
        self.voice_out.extend(self.voice.take_outcomes());
        for w in self.wakers.drain(..) {
            w.wake();
        }
        if let Some(f) = &self.on_pump {
            f();
        }
    }
}

/// Resolves when `f` gives something; `f` runs on every change of the hub (and each 25 ms).
struct Until<T, F: FnMut(&mut Hub) -> Option<T>> {
    hub: HubRef,
    f: F,
}

impl<T, F: FnMut(&mut Hub) -> Option<T> + Unpin> Future for Until<T, F> {
    type Output = T;
    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<T> {
        let hub = self.hub.clone();
        let mut h = hub.borrow_mut();
        match (self.f)(&mut h) {
            Some(v) => Poll::Ready(v),
            None => {
                h.wakers.push(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}

fn until<T, F: FnMut(&mut Hub) -> Option<T> + Unpin>(hub: &HubRef, f: F) -> Until<T, F> {
    Until {
        hub: hub.clone(),
        f,
    }
}

/// Pumps the hub every 25 ms (deadlines and forgotten holds have no message to wake them) until dropped.
struct Ticker(i32, #[allow(dead_code)] Closure<dyn FnMut()>);

impl Drop for Ticker {
    fn drop(&mut self) {
        if let Some(w) = web_sys::window() {
            w.clear_interval_with_handle(self.0);
        }
    }
}

fn ticker(hub: &HubRef) -> Ticker {
    let weak = Rc::downgrade(hub);
    let c = Closure::<dyn FnMut()>::new(move || {
        if let Some(h) = weak.upgrade()
            && let Ok(mut h) = h.try_borrow_mut()
        {
            h.pump();
        }
    });
    let id = web_sys::window()
        .and_then(|w| {
            w.set_interval_with_callback_and_timeout_and_arguments_0(c.as_ref().unchecked_ref(), 25)
                .ok()
        })
        .unwrap_or(0);
    Ticker(id, c)
}

async fn sleep_ms(ms: f64) {
    let p = Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, ms as i32);
    });
    let _ = JsFuture::from(p).await;
}

struct LocalStore;

impl Store for LocalStore {
    fn get(&self, key: &str) -> Option<String> {
        web_sys::window()?
            .local_storage()
            .ok()??
            .get_item(key)
            .ok()?
    }
    fn set(&mut self, key: &str, value: String) {
        if let Some(Ok(Some(s))) = web_sys::window().map(|w| w.local_storage()) {
            let _ = s.set_item(key, &value);
        }
    }
    fn remove(&mut self, key: &str) {
        if let Some(Ok(Some(s))) = web_sys::window().map(|w| w.local_storage()) {
            let _ = s.remove_item(key);
        }
    }
}

/// The device test's world on the page: the hub, a frame watch, the clocks.
struct PageEnv {
    hub: HubRef,
    frames: Rc<RefCell<(bool, Vec<f64>)>>,
}

fn frame_loop(frames: Rc<RefCell<(bool, Vec<f64>)>>) {
    let last = Rc::new(Cell::new(None::<f64>));
    type Frame = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;
    let f: Frame = Rc::new(RefCell::new(None));
    let f2 = f.clone();
    *f.borrow_mut() = Some(Closure::new(move |t: f64| {
        if !frames.borrow().0 {
            return;
        }
        if let Some(p) = last.get() {
            frames.borrow_mut().1.push(t - p);
        }
        last.set(Some(t));
        if let Some(c) = f2.borrow().as_ref() {
            let _ = web_sys::window()
                .unwrap()
                .request_animation_frame(c.as_ref().unchecked_ref());
        }
    }));
    if let Some(c) = f.borrow().as_ref() {
        let _ = web_sys::window()
            .unwrap()
            .request_animation_frame(c.as_ref().unchecked_ref());
    }
}

/// The graphics card as the device reports are kept by (`vendor architecture device`; "none" without WebGPU).
pub async fn gpu_name() -> String {
    let gpu = get(&get(&js_sys::global(), "navigator"), "gpu");
    let Ok(f) = get(&gpu, "requestAdapter").dyn_into::<js_sys::Function>() else {
        return "none".into();
    };
    let Ok(p) = f.call0(&gpu) else {
        return "none".into();
    };
    let Ok(a) = JsFuture::from(Promise::resolve(&p)).await else {
        return "none".into();
    };
    let info = get(&a, "info");
    if info.is_undefined() {
        return "none".into();
    }
    let parts: Vec<String> = ["vendor", "architecture", "device"]
        .iter()
        .filter_map(|k| get(&info, k).as_string())
        .filter(|s| !s.is_empty())
        .collect();
    if parts.is_empty() {
        "gpu".into()
    } else {
        parts.join(" ")
    }
}

impl Env for PageEnv {
    async fn gpu_name(&mut self) -> String {
        gpu_name().await
    }
    async fn has_webgpu(&mut self) -> bool {
        let gpu = get(&get(&js_sys::global(), "navigator"), "gpu");
        !gpu.is_undefined()
    }
    async fn when_models_may_start(&mut self) {
        let t = self.hub.borrow_mut().sched.request(Want::ModelStart);
        until(&self.hub, move |h| {
            h.sched.granted(t).then(|| h.sched.free(t))
        })
        .await;
    }
    fn now(&self) -> f64 {
        now()
    }
    fn wall(&self) -> f64 {
        wall()
    }
    fn iso_date(&self) -> String {
        js_sys::Date::new_0().to_iso_string().into()
    }
    async fn sleep(&mut self, ms: f64) {
        sleep_ms(ms).await;
    }
    fn frames_begin(&mut self) {
        *self.frames.borrow_mut() = (true, vec![]);
        frame_loop(self.frames.clone());
    }
    fn frames_end(&mut self) -> Vec<f64> {
        let mut f = self.frames.borrow_mut();
        f.0 = false;
        std::mem::take(&mut f.1)
    }
    fn unload_llm(&mut self) {
        let mut h = self.hub.borrow_mut();
        let Hub { sched, llm, .. } = &mut *h;
        llm.unload(sched);
    }
    async fn ensure_llm(&mut self, device: Device) -> Result<(), String> {
        {
            let mut h = self.hub.borrow_mut();
            let Hub { sched, llm, .. } = &mut *h;
            llm.ensure(sched, wall(), Some(device));
        }
        until(&self.hub, |h| match h.llm.status.state {
            State::Ready => Some(Ok(())),
            State::Error => Some(Err(h.llm.status.error.clone())),
            _ => None,
        })
        .await
    }
    async fn generate(&mut self, ask: Ask) -> Result<Option<GenResult>, String> {
        let id = {
            let mut h = self.hub.borrow_mut();
            let Hub { sched, llm, .. } = &mut *h;
            llm.generate(sched, wall(), ask)
        };
        until(&self.hub, move |h| {
            let i = h.llm_out.iter().position(|o| o.0 == id)?;
            Some(match h.llm_out.remove(i).1 {
                Outcome::Done(r) => Ok(Some(r)),
                Outcome::Skipped => Ok(None),
                Outcome::Failed(e) => Err(e),
            })
        })
        .await
    }
    async fn synthesize(&mut self, text: &str, v: &VoiceParams) -> Result<Clip, String> {
        synthesize_on(&self.hub, text, v).await
    }
}

/// One line made fresh on `hub` (the device test, Settings' sample and speed test), the hub pumped every 25 ms
/// meanwhile: its clip, or why not.
pub async fn synthesize_on(hub: &HubRef, text: &str, v: &VoiceParams) -> Result<Clip, String> {
    let _tick = ticker(hub);
    let id = {
        let mut h = hub.borrow_mut();
        let Hub { sched, voice, .. } = &mut *h;
        voice.synthesize(sched, text, v)
    };
    until(hub, move |h| {
        let i = h.voice_out.iter().position(|o| o.0 == id)?;
        Some(match h.voice_out.remove(i).1 {
            Outcome::Done(c) => Ok(c),
            Outcome::Skipped => Err("skipped".into()),
            Outcome::Failed(e) => Err(e),
        })
    })
    .await
}

fn js_json<T: serde::Serialize>(v: &T) -> JsValue {
    js_sys::JSON::parse(&serde_json::to_string(v).unwrap_or_default()).unwrap_or(JsValue::NULL)
}

async fn fetch_text(url: &str) -> Result<String, String> {
    let r = JsFuture::from(web_sys::window().ok_or("no window")?.fetch_with_str(url))
        .await
        .map_err(|e| format!("{url}: {e:?}"))?;
    let r: web_sys::Response = r.unchecked_into();
    if !r.ok() {
        return Err(format!("{url}: HTTP {}", r.status()));
    }
    let t = JsFuture::from(r.text().map_err(|e| format!("{e:?}"))?)
        .await
        .map_err(|e| format!("{e:?}"))?;
    Ok(t.as_string().unwrap_or_default())
}

/// `window.__mlService(options)`: the two services over real workers on this page, the way the client uses them:
/// both models loaded (from the network or the cache), the device test run through them (`runDeviceTest`), and with
/// `reload` both unloaded and loaded again from the Cache API. `device`: "gpu" (default) or "cpu" for the voices'
/// engine and the test's model; `test: false` skips the test.
pub fn install(window: &web_sys::Window, worker_url: String) -> Result<(), JsValue> {
    let f = Closure::<dyn FnMut(JsValue) -> Promise>::new(move |options: JsValue| {
        let url = worker_url.clone();
        wasm_bindgen_futures::future_to_promise(async move {
            page_run(&url, &options)
                .await
                .map_err(|e| JsValue::from_str(&e))
        })
    });
    Reflect::set(window, &"__mlService".into(), f.as_ref())?;
    f.forget();
    Ok(())
}

pub(crate) async fn page_run(url: &str, options: &JsValue) -> Result<JsValue, String> {
    let device = device_of(&get(options, "device").as_string().unwrap_or_default());
    let hub = Hub::new(
        url,
        VoiceSettings {
            voices: true,
            device: if device == Device::Cpu {
                DeviceMode::Cpu
            } else {
                DeviceMode::Gpu
            },
            language: "en".into(),
        },
    );
    let _tick = ticker(&hub);
    hub.borrow_mut().sched.start_models();
    let out = Object::new();
    let mut env = PageEnv {
        hub: hub.clone(),
        frames: Rc::new(RefCell::new((false, vec![]))),
    };
    let loads = Array::new();
    for pass in 0..(if get(options, "reload").is_truthy() {
        2
    } else {
        1
    }) {
        if pass == 1 {
            let mut h = hub.borrow_mut();
            let Hub {
                sched, llm, voice, ..
            } = &mut *h;
            llm.unload(sched);
            voice.unload(sched);
        }
        let t0 = now();
        {
            let mut h = hub.borrow_mut();
            let Hub { sched, voice, .. } = &mut *h;
            voice.apply_settings(sched);
        }
        let voice_ms = async {
            let r = until(&hub, |h| match h.voice.status.state {
                State::Ready => Some(Ok(())),
                State::Error => Some(Err(h.voice.status.error.clone())),
                _ => None,
            })
            .await;
            r.map(|_| now() - t0)
        };
        let llm_ms = async {
            let t = now();
            if device == Device::Gpu {
                env_llm(&hub, device).await.map(|_| now() - t)
            } else {
                Ok(0.0)
            }
        };
        let (v, l) = futures_join(voice_ms, llm_ms).await;
        loads.push(&obj(&[
            ("pass", (pass as u32).into()),
            ("voiceMs", v.clone().unwrap_or(-1.0).into()),
            ("llmMs", l.clone().unwrap_or(-1.0).into()),
            ("voiceError", v.err().unwrap_or_default().into()),
            ("llmError", l.err().unwrap_or_default().into()),
        ]));
    }
    set(&out, "loads", loads);
    set(&out, "client", "rs");
    let cache_names: Array = {
        let c = get(&js_sys::global(), "caches");
        let r = JsFuture::from(Promise::resolve(
            &Reflect::apply(
                &get(&c, "keys").unchecked_into::<js_sys::Function>(),
                &c,
                &Array::new(),
            )
            .map_err(|e| format!("{e:?}"))?,
        ))
        .await
        .map_err(|e| format!("{e:?}"))?;
        Array::from(&r)
    };
    set(&out, "caches", cache_names);
    if get(options, "test").as_bool() != Some(false) {
        let text: TalkText = serde_json::from_str(
            &fetch_text(&format!(
                "{}content/talk/en.json",
                crate::spike::web::site_root(&location_href())
            ))
            .await?,
        )
        .map_err(|e| e.to_string())?;
        let t = RefCell::new(DeviceTest::default());
        let mut store = LocalStore;
        t.borrow_mut().reports = devices::read_reports(&mut store);
        let report = devices::run_device_test(&mut env, &t, &mut store, &text, device).await?;
        set(&out, "report", js_json(&report));
    }
    let h = hub.borrow();
    set(
        &out,
        "llmStats",
        js_json(&format!("{:?}", h.llm.stats(now()))),
    );
    set(
        &out,
        "voiceStats",
        js_json(&format!("{:?}", h.voice.stats(now()))),
    );
    Ok(out.into())
}

async fn env_llm(hub: &HubRef, device: Device) -> Result<(), String> {
    {
        let mut h = hub.borrow_mut();
        let Hub { sched, llm, .. } = &mut *h;
        llm.ensure(sched, wall(), Some(device));
    }
    until(hub, |h| match h.llm.status.state {
        State::Ready => Some(Ok(())),
        State::Error => Some(Err(h.llm.status.error.clone())),
        _ => None,
    })
    .await
}

/// Two futures to the end, side by side (no `futures` crate).
async fn futures_join<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let (mut a, mut b) = (Box::pin(a), Box::pin(b));
    let (mut ra, mut rb) = (None, None);
    std::future::poll_fn(|cx| {
        if ra.is_none()
            && let Poll::Ready(v) = a.as_mut().poll(cx)
        {
            ra = Some(v);
        }
        if rb.is_none()
            && let Poll::Ready(v) = b.as_mut().poll(cx)
        {
            rb = Some(v);
        }
        if ra.is_some() && rb.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    (ra.unwrap(), rb.unwrap())
}
