//! The spike in the browser: the bench pages' hooks (`window.__llmPerf`, `window.__voicePerf`, today's names and
//! report shapes, `web/src/llm/bench.ts`, `web/src/voice/bench.ts`) start an ML worker (`ml_main`, this module again)
//! with its own GPU device, which streams the weights to the GPU (fetch → `DecompressionStream` → 8 MB staging →
//! `writeBuffer`, SHA-256 on the way) and runs the measures. The page meanwhile counts its animation frames: the
//! frames-while-writing proxy of gate-3.md (no renderer exists yet).

use super::cpu::CpuLlm;
use super::pack::{self, Pack};
use super::voice;
use super::{game_asks, long_prompt};
use crate::llm::generate::{Engine, GenResult};
use crate::llm::gpu::GpuLlm;
use crate::llm::tokenizer::Tokenizer;
use client_media::llm_chat::{ChatMessage, ChatRole, GenParams, MODEL, format_chat};
use client_media::talk_prompt::TalkText;
use js_sys::{Array, Object, Promise, Reflect, Uint8Array};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::{JsFuture, future_to_promise, spawn_local};

/// Positions the spike's KV cache holds (a line's prompt and reply are under 800 tokens).
const CTX: usize = 1024;
/// The LLM pack's SHA-256 (`cargo ml-pack llm` prints it; the pack is deterministic), checked as it streams.
const PACK_SHA256: &str = "bfcee98ddd7bc6e95f3008c0fb08592d592cdcdf12842d6f0c9e3ac6d5f99e99";
/// Bytes staged before a `writeBuffer`.
pub(crate) const STAGE: usize = 8 << 20;

pub(crate) fn now() -> f64 {
    Reflect::get(&js_sys::global(), &"performance".into())
        .ok()
        .and_then(|p| p.dyn_into::<web_sys::Performance>().ok())
        .map_or(0.0, |p| p.now())
}

pub(crate) fn set(o: &Object, k: &str, v: impl Into<JsValue>) {
    let _ = Reflect::set(o, &k.into(), &v.into());
}

pub(crate) fn obj(pairs: &[(&str, JsValue)]) -> Object {
    let o = Object::new();
    for (k, v) in pairs {
        set(&o, k, v.clone());
    }
    o
}

pub(crate) fn get(o: &JsValue, k: &str) -> JsValue {
    Reflect::get(o, &k.into()).unwrap_or(JsValue::UNDEFINED)
}

pub(crate) fn num(o: &JsValue, k: &str, or: f64) -> f64 {
    get(o, k).as_f64().unwrap_or(or)
}

fn err(e: impl std::fmt::Debug) -> JsValue {
    JsValue::from_str(&format!("{e:?}"))
}

// ---- the page -----------------------------------------------------------------------------------------------------

/// The bench page's entry: `window.__llmPerf(options)` and `window.__voicePerf(options)`, each a run in a fresh ML
/// worker started from `worker_url` (the generated entry) with this module.
#[cfg_attr(feature = "entries", wasm_bindgen)]
pub fn ml_page_main(worker_url: String) -> Result<(), JsValue> {
    let window = web_sys::window().ok_or("ml_page_main: not a page")?;
    for (hook, kind) in [("__llmPerf", "llm"), ("__voicePerf", "voice")] {
        let url = worker_url.clone();
        let f = Closure::<dyn FnMut(JsValue) -> Promise>::new(move |options: JsValue| {
            let url = url.clone();
            future_to_promise(async move { run_in_worker(&url, kind, options).await })
        });
        Reflect::set(&window, &hook.into(), f.as_ref())?;
        f.forget();
    }
    crate::service::web::install(&window, worker_url.clone())?;
    // Opened by hand (`llm-bench.html?auto`): run with the defaults and show the report.
    let search = window.location().search().unwrap_or_default();
    if search.contains("auto") {
        let path = window.location().pathname().unwrap_or_default();
        let service = path.contains("ml-service");
        let kind = if path.contains("voice") {
            "voice"
        } else {
            "llm"
        };
        let url = worker_url.clone();
        spawn_local(async move {
            let r = if service {
                crate::service::web::page_run(&url, &Object::new().into())
                    .await
                    .map_err(JsValue::from)
            } else {
                run_in_worker(&url, kind, Object::new().into()).await
            };
            let text = match r {
                Ok(v) => {
                    js_sys::JSON::stringify_with_replacer_and_space(&v, &JsValue::NULL, &2.into())
                        .map(String::from)
                        .unwrap_or_default()
                }
                Err(e) => format!("benchmark failed: {e:?}"),
            };
            if let Some(out) = web_sys::window()
                .and_then(|w| w.document())
                .and_then(|d| d.get_element_by_id("out"))
            {
                out.set_text_content(Some(&text));
            }
        });
    }
    Ok(())
}

/// Animation frames' times on the page, split into windows the worker marks.
#[derive(Default)]
struct Frames {
    times: Vec<f64>,
    marks: Vec<(String, f64)>,
    running: bool,
    load: Option<Load>,
}

/// A stand-in for the renderer: a 1920x1080 canvas whose every frame is a full-screen pass costing about what
/// `iters` loops a pixel cost (options.frameLoad), on the page's own GPU device, as the game's renderer and the ML
/// worker would share the GPU.
struct Load {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::RenderPipeline,
}

async fn start_load(iters: u32) -> Result<Load, String> {
    let doc = web_sys::window()
        .and_then(|w| w.document())
        .ok_or("no document")?;
    let canvas: web_sys::HtmlCanvasElement = doc
        .create_element("canvas")
        .map_err(err)
        .map_err(|e| format!("{e:?}"))?
        .unchecked_into();
    canvas.set_width(1920);
    canvas.set_height(1080);
    let _ = canvas.set_attribute("style", "width: 480px; height: 270px");
    doc.body()
        .ok_or("no body")?
        .append_child(&canvas)
        .map_err(|e| format!("{e:?}"))?;
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let surface = instance
        .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
        .map_err(|e| format!("{e}"))?;
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            ..Default::default()
        })
        .await
        .map_err(|e| format!("{e}"))?;
    let (device, queue) = adapter
        .request_device(&Default::default())
        .await
        .map_err(|e| format!("{e}"))?;
    let mut config = surface
        .get_default_config(&adapter, 1920, 1080)
        .ok_or("no surface config")?;
    config.present_mode = wgpu::PresentMode::Fifo;
    let format = config.format;
    surface.configure(&device, &config);
    let src = format!(
        "const ITERS: u32 = {iters}u;
@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
  let p = array(vec2f(-1.0, -1.0), vec2f(3.0, -1.0), vec2f(-1.0, 3.0));
  return vec4f(p[i], 0.0, 1.0);
}}
@fragment fn fs(@builtin(position) q: vec4f) -> @location(0) vec4f {{
  var v = q.xy * 0.001;
  for (var i = 0u; i < ITERS; i++) {{ v = vec2f(sin(v.x * 1.3 + v.y), cos(v.y * 1.7 - v.x)); }}
  return vec4f(v * 0.5 + 0.5, 0.5, 1.0);
}}"
    );
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("load"),
        source: wgpu::ShaderSource::Wgsl(src.into()),
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("load"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    Ok(Load {
        surface,
        device,
        queue,
        pipeline,
    })
}

fn draw(l: &Load) {
    let frame = match l.surface.get_current_texture() {
        wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
        _ => return,
    };
    let view = frame.texture.create_view(&Default::default());
    let mut enc = l.device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&l.pipeline);
        pass.draw(0..3, 0..1);
    }
    l.queue.submit([enc.finish()]);
    l.queue.present(frame);
}

type FrameCallback = Rc<RefCell<Option<Closure<dyn FnMut(f64)>>>>;

fn frame_loop(frames: Rc<RefCell<Frames>>) {
    let cb: FrameCallback = Rc::new(RefCell::new(None));
    let c2 = cb.clone();
    *cb.borrow_mut() = Some(Closure::new(move |t: f64| {
        let mut f = frames.borrow_mut();
        f.times.push(t);
        if let Some(l) = &f.load {
            draw(l);
        }
        if let (true, Some(w)) = (f.running, web_sys::window()) {
            let _ =
                w.request_animation_frame(c2.borrow().as_ref().unwrap().as_ref().unchecked_ref());
        }
    }));
    if let Some(w) = web_sys::window() {
        let _ = w.request_animation_frame(cb.borrow().as_ref().unwrap().as_ref().unchecked_ref());
    }
    std::mem::forget(cb);
}

/// Frame intervals (ms) between two times: count, median, p95, max.
fn intervals(times: &[f64], from: f64, to: f64) -> Object {
    let mut d: Vec<f64> = times
        .windows(2)
        .filter(|w| w[0] >= from && w[1] <= to)
        .map(|w| w[1] - w[0])
        .collect();
    d.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let at = |q: f64| {
        d.get(((d.len() as f64 - 1.0) * q).round() as usize)
            .copied()
            .unwrap_or(0.0)
    };
    obj(&[
        ("frames", (d.len() as u32).into()),
        ("p50", at(0.5).into()),
        ("p95", at(0.95).into()),
        ("max", d.last().copied().unwrap_or(0.0).into()),
    ])
}

async fn run_in_worker(url: &str, kind: &str, options: JsValue) -> Result<JsValue, JsValue> {
    let opts = web_sys::WorkerOptions::new();
    opts.set_type(web_sys::WorkerType::Module);
    let worker = web_sys::Worker::new_with_options(url, &opts)?;
    let iters = num(&options, "frameLoad", 0.0) as u32;
    let load = if iters > 0 {
        Some(start_load(iters).await.map_err(|e| JsValue::from_str(&e))?)
    } else {
        None
    };
    let frames = Rc::new(RefCell::new(Frames {
        running: true,
        load,
        ..Default::default()
    }));
    frame_loop(frames.clone());
    // One second of frames with nothing running: the baseline.
    let idle_from = now();
    JsFuture::from(Promise::new(&mut |resolve, _| {
        let _ = web_sys::window()
            .unwrap()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, 1000);
    }))
    .await?;
    let idle_to = now();
    let base = web_sys::window().unwrap().location().href()?;
    let request = obj(&[
        ("kind", kind.into()),
        ("options", options),
        ("base", base.into()),
    ]);
    let fr = frames.clone();
    let w2 = worker.clone();
    let done = Promise::new(&mut |resolve, reject| {
        let (fr, w2, request, rej) = (fr.clone(), w2.clone(), request.clone(), reject.clone());
        let on =
            Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
                let d = e.data();
                if get(&d, "ready").is_truthy() {
                    let _ = w2.post_message(&request);
                } else if let Some(m) = get(&d, "mark").as_string() {
                    fr.borrow_mut().marks.push((m, now()));
                } else if !get(&d, "report").is_undefined() {
                    let _ = resolve.call1(&JsValue::NULL, &get(&d, "report"));
                } else if let Some(e) = get(&d, "error").as_string() {
                    let _ = rej.call1(&JsValue::NULL, &e.into());
                }
            });
        worker.set_onmessage(Some(on.as_ref().unchecked_ref()));
        on.forget();
        let rj = reject;
        let onerr = Closure::<dyn FnMut(JsValue)>::new(move |e: JsValue| {
            let _ = rj.call1(
                &JsValue::NULL,
                &format!("ML worker failed: {:?}", get(&e, "message")).into(),
            );
        });
        worker.set_onerror(Some(onerr.as_ref().unchecked_ref()));
        onerr.forget();
    });
    worker.post_message(&obj(&[("module", wasm_bindgen::module())]))?;
    let report = JsFuture::from(done).await;
    worker.terminate();
    let mut f = frames.borrow_mut();
    f.running = false;
    f.load = None;
    let report = report?;
    // The frame windows the worker marked (`<name>:start` … `<name>:end`).
    let windows = Object::new();
    set(&windows, "idle", intervals(&f.times, idle_from, idle_to));
    let marks = f.marks.clone();
    for (i, (m, t)) in marks.iter().enumerate() {
        if let Some(name) = m.strip_suffix(":start")
            && let Some((_, end)) = marks[i..].iter().find(|(x, _)| x == &format!("{name}:end"))
        {
            set(&windows, name, intervals(&f.times, *t, *end));
        }
    }
    set(report.unchecked_ref(), "pageFrames", windows);
    Ok(report)
}

// ---- the ML worker ------------------------------------------------------------------------------------------------

fn scope() -> web_sys::DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

fn post(v: &JsValue) {
    let _ = scope().post_message(v);
}

pub(crate) fn mark(name: &str) {
    post(&obj(&[("mark", name.into())]));
}

/// The ML worker's entry: answers one request (`{ kind, options, base }`) with `{ report }` or `{ error }`.
#[cfg_attr(feature = "entries", wasm_bindgen)]
pub fn ml_main() {
    // A panic traps and leaves this module broken (`__wasmPanic` of the TS's `tts.worker.ts`): its message goes to the
    // service first, as an error that asks for a new worker (`restart`), not a reply that never comes.
    std::panic::set_hook(Box::new(|info| {
        let message = format!("[ml] {info}");
        web_sys::console::error_1(&message.clone().into());
        post(&obj(&[
            ("type", "error".into()),
            ("message", message.into()),
            ("restart", true.into()),
        ]));
    }));
    let on = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        let d = e.data();
        // The services' messages (`type`: load, generate, speak, abort; ML-04) before the bench's (`kind`).
        if crate::service::web::handle(&d) {
            return;
        }
        spawn_local(async move {
            let kind = get(&d, "kind").as_string().unwrap_or_default();
            let options = get(&d, "options");
            let base = get(&d, "base").as_string().unwrap_or_default();
            let r = match kind.as_str() {
                "llm" => llm_bench(&options, &base).await,
                // The whole speech runtime (ML-02); `{ spike: true }` for ML-01's one-block estimate.
                "voice" if !get(&options, "spike").is_truthy() => {
                    crate::tts::web::bench(&options, &base).await
                }
                "voice" => voice_bench(&options, &base).await,
                k => Err(format!("ML worker: no bench {k}")),
            };
            match r {
                Ok(report) => post(&obj(&[("report", report.into())])),
                Err(e) => post(&obj(&[("error", e.into())])),
            }
        });
    });
    scope().set_onmessage(Some(on.as_ref().unchecked_ref()));
    on.forget();
    post(&obj(&[("ready", true.into())]));
}

/// The site's root from the bench page's address (`…/rs/llm-bench.html?x` → `…/`): the model files sit there.
pub(crate) fn site_root(href: &str) -> String {
    let page = href.split(['?', '#']).next().unwrap_or(href);
    let dir = &page[..page.rfind('/').map_or(0, |i| i + 1)];
    let parent = dir.trim_end_matches('/');
    format!("{}/", &parent[..parent.rfind('/').unwrap_or(0)])
}

pub(crate) type Step = std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>>>>;

fn fail(e: String) -> Step {
    Box::pin(async move { Err(e) })
}

pub(crate) fn isolated() -> bool {
    get(&js_sys::global(), "crossOriginIsolated").as_bool() == Some(true)
}

pub(crate) async fn gpu() -> Result<(wgpu::Device, wgpu::Queue, Object), String> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..wgpu::InstanceDescriptor::new_without_display_handle()
    });
    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            ..Default::default()
        })
        .await
        .map_err(|e| format!("no WebGPU adapter: {e}"))?;
    let info = adapter_info().await;
    let desc = wgpu::DeviceDescriptor {
        required_limits: super::gpu::limits(&adapter),
        ..Default::default()
    };
    let (d, q) = adapter
        .request_device(&desc)
        .await
        .map_err(|e| format!("no device: {e}"))?;
    Ok((d, q, info))
}

/// The GPU's name as the device test keeps it (`GPUAdapterInfo`: wgpu's own info is empty on the web).
async fn adapter_info() -> Object {
    let out = Object::new();
    let gpu = get(&get(&js_sys::global(), "navigator"), "gpu");
    let Ok(f) = get(&gpu, "requestAdapter").dyn_into::<js_sys::Function>() else {
        return out;
    };
    let Ok(p) = f.call0(&gpu) else { return out };
    let Ok(a) = JsFuture::from(Promise::resolve(&p)).await else {
        return out;
    };
    let info = get(&a, "info");
    for k in ["vendor", "architecture", "device", "description"] {
        if let Some(v) = get(&info, k).as_string().filter(|v| !v.is_empty()) {
            set(&out, k, v);
        }
    }
    out
}

/// The bytes of `url`, gunzipped by the browser when `gz`, handed over chunk by chunk.
pub(crate) async fn stream(
    url: &str,
    gz: bool,
    mut chunk: impl FnMut(&[u8]) -> Option<Step>,
) -> Result<(), String> {
    let g: web_sys::WorkerGlobalScope = js_sys::global().unchecked_into();
    let resp: web_sys::Response = JsFuture::from(g.fetch_with_str(url))
        .await
        .map_err(err)
        .map_err(|e| format!("{url}: {e:?}"))?
        .unchecked_into();
    if !resp.ok() {
        return Err(format!("{url}: HTTP {}", resp.status()));
    }
    let mut body = resp.body().ok_or("no body")?;
    if gz {
        // (web-sys has DecompressionStream only behind its unstable cfg: through Reflect.)
        let ctor: js_sys::Function = get(&js_sys::global(), "DecompressionStream")
            .dyn_into()
            .map_err(|_| "no DecompressionStream")?;
        let ds =
            Reflect::construct(&ctor, &Array::of1(&"gzip".into())).map_err(|e| format!("{e:?}"))?;
        body = body.pipe_through(&web_sys::ReadableWritablePair::new(
            &get(&ds, "readable").unchecked_into(),
            &get(&ds, "writable").unchecked_into(),
        ));
    }
    let reader: web_sys::ReadableStreamDefaultReader = body.get_reader().unchecked_into();
    let mut buf = vec![];
    loop {
        let r = JsFuture::from(reader.read())
            .await
            .map_err(|e| format!("{url}: {e:?}"))?;
        if get(&r, "done").is_truthy() {
            return Ok(());
        }
        let v: Uint8Array = get(&r, "value").unchecked_into();
        buf.resize(v.length() as usize, 0);
        v.copy_to(&mut buf);
        if let Some(f) = chunk(&buf) {
            f.await?;
        }
    }
}

/// The model's pack streamed to the GPU: the header first, then each tensor's bytes into its buffer, 8 MB at a time,
/// so the 229 MB never sit in wasm memory (the vocabulary's bytes are not used: the tokenizer has its own table).
pub(crate) struct Loader {
    pub(crate) head: Vec<u8>,
    pub(crate) header: Option<pack::Header>,
    pub(crate) model: Rc<RefCell<Option<GpuLlm>>>,
    pub(crate) at: usize,
    pub(crate) tensor: usize,
    pub(crate) stage: Vec<u8>,
    pub(crate) staged_from: usize,
    pub(crate) sha: Sha256,
    /// Whether `feed` hashes the bytes (the bench does; the service's file loader already does).
    pub(crate) hash: bool,
    pub(crate) total: usize,
}

impl Loader {
    pub(crate) fn feed(&mut self, mut bytes: &[u8]) -> Result<(), String> {
        if self.hash {
            self.sha.update(bytes);
        }
        while !bytes.is_empty() {
            let h = self.header.as_ref().unwrap();
            let Some(t) = h.tensors.get(self.tensor) else {
                return Ok(());
            };
            if self.at < t.offset {
                let skip = (t.offset - self.at).min(bytes.len());
                self.at += skip;
                bytes = &bytes[skip..];
                continue;
            }
            let take = (t.offset + t.bytes - self.at)
                .min(bytes.len())
                .min(STAGE - self.stage.len());
            if self.stage.is_empty() {
                self.staged_from = self.at - t.offset;
            }
            self.stage.extend_from_slice(&bytes[..take]);
            self.at += take;
            bytes = &bytes[take..];
            let ended = self.at == t.offset + t.bytes;
            if ended || self.stage.len() == STAGE {
                if let Some(m) = self.model.borrow().as_ref() {
                    m.upload(&t.name, self.staged_from as u64, &self.stage);
                }
                self.stage.clear();
            }
            if ended {
                self.tensor += 1;
            }
        }
        Ok(())
    }
}

fn fixture_ids(key: &str) -> Vec<u32> {
    super::fixture_ids(key)
        .into_iter()
        .map(|x| x as u32)
        .collect()
}

/// The shape of `web/src/llm/bench.ts`'s `PerfSample` (tokens a second as gate-3.md counts them: the tokens the GPU
/// wrote after the first chain over the time after it).
fn sample(name: &str, r: &GenResult, total_ms: f64) -> Object {
    let per = |v: f64| {
        if r.ids.is_empty() {
            0.0
        } else {
            v / r.ids.len() as f64
        }
    };
    obj(&[
        ("name", name.into()),
        ("promptTokens", (r.prompt_tokens as u32).into()),
        ("cachedTokens", (r.cached_tokens as u32).into()),
        ("prefillMs", r.prefill_ms.into()),
        ("decodeMs", r.decode_ms.into()),
        ("tokens", (r.ids.len() as u32).into()),
        (
            "tokPerS",
            (if r.decode_ms > 0.0 {
                r.decode_tokens as f64 / r.decode_ms * 1000.0
            } else {
                0.0
            })
            .into(),
        ),
        ("totalMs", total_ms.into()),
        ("stop", r.stop.as_str().into()),
        ("text", r.text.clone().into()),
        // Chained: `run` the GPU's time apart from the waits, `read` the waits, `pick` the stop rules here.
        (
            "perToken",
            obj(&[
                ("run", per(r.run_ms).into()),
                ("read", per(r.read_ms).into()),
                ("pick", per(r.pick_ms).into()),
            ])
            .into(),
        ),
        ("wasted", (r.wasted as u32).into()),
        ("submits", (r.submits as u32).into()),
        ("nonFinite", r.non_finite.into()),
    ])
}

async fn fetch_bytes(url: &str) -> Result<Vec<u8>, String> {
    let mut out = vec![];
    stream(url, false, |b| {
        out.extend_from_slice(b);
        None
    })
    .await?;
    Ok(out)
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap());
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

async fn llm_bench(options: &JsValue, base: &str) -> Result<Object, String> {
    let decode_tokens = num(options, "decodeTokens", 96.0) as usize;
    let decode_runs = (num(options, "decodeRuns", 3.0) as usize).max(1);
    let lines = get(options, "lines").as_bool() != Some(false);
    let url = format!("{}llm/lfm2.5-350m/model.llpkz", site_root(base));
    if get(options, "device").as_string().as_deref() == Some("cpu") {
        return cpu_llm_bench(&url, decode_tokens).await;
    }
    let started = now();
    let (device, queue, adapter) = gpu().await?;
    let progress = Array::new();
    let model: Rc<RefCell<Option<GpuLlm>>> = Rc::new(RefCell::new(None));
    let loader = Rc::new(RefCell::new(Loader {
        head: vec![],
        header: None,
        model: model.clone(),
        at: 0,
        tensor: 0,
        stage: Vec::with_capacity(STAGE),
        staged_from: 0,
        sha: Sha256::new(),
        hash: true,
        total: 0,
    }));
    let dq = Rc::new(RefCell::new(Some((device, queue))));
    let mut last_progress = 0.0;
    stream(&url, true, |bytes| {
        let mut l = loader.borrow_mut();
        if l.header.is_none() {
            l.head.extend_from_slice(bytes);
            let ready = pack::header_len(&l.head)
                .ok()
                .filter(|&n| l.head.len() >= n);
            let n = ready?;
            let h = match pack::header(&l.head[..n]) {
                Ok(h) => h,
                Err(e) => return Some(fail(e)),
            };
            l.total = h
                .tensors
                .iter()
                .map(|t| t.offset + t.bytes)
                .max()
                .unwrap_or(0);
            let head = std::mem::take(&mut l.head);
            l.header = Some(h.clone());
            let (model, loader2, dq) = (model.clone(), loader.clone(), dq.clone());
            let next: Step = Box::pin(async move {
                let (d, q) = dq.borrow_mut().take().unwrap();
                let m = GpuLlm::new(d, q, &h, CTX).await?;
                *model.borrow_mut() = Some(m);
                loader2.borrow_mut().feed(&head)
            });
            return Some(next);
        }
        let r = l.feed(bytes);
        let t = now();
        if t - last_progress > 250.0 {
            last_progress = t;
            progress.push(&obj(&[
                ("atMs", (t - started).into()),
                ("loaded", (l.at as f64).into()),
                ("total", (l.total as f64).into()),
            ]));
        }
        r.err().map(fail)
    })
    .await?;
    let (sha, total) = {
        let mut l = loader.borrow_mut();
        let sha = std::mem::take(&mut l.sha).finalize();
        (
            sha.iter().map(|b| format!("{b:02x}")).collect::<String>(),
            l.total,
        )
    };
    progress.push(&obj(&[
        ("atMs", (now() - started).into()),
        ("loaded", (total as f64).into()),
        ("total", (total as f64).into()),
    ]));
    let mut model = model.borrow_mut().take().ok_or("the pack had no header")?;
    if let Some(c) = get(options, "chain").as_f64() {
        model.chain = (c as usize).clamp(1, 16);
    }
    // All the writes reached the GPU (a readback queued after them came back): the load ends there.
    model.flush().await;
    let load_ms = now() - started;

    let root = site_root(base);
    let tok_at = now();
    let table = fetch_bytes(&format!("{root}llm/lfm2.5-350m/tokenizer.lltk")).await?;
    let tokenizer = Tokenizer::from_table(&table)?;
    let tokenizer_ms = now() - tok_at;
    let talk: TalkText =
        serde_json::from_slice(&fetch_bytes(&format!("{root}content/talk/en.json")).await?)
            .map_err(|e| format!("content/talk/en.json: {e}"))?;
    let rules_at = now();
    let mut engine = Engine::new(model, tokenizer, MODEL.stop);
    let rules_ms = now() - rules_at;
    let never = || false;
    let params = |f: &dyn Fn(&mut GenParams)| {
        let mut p = MODEL.defaults.clone();
        f(&mut p);
        p
    };
    let stops: Vec<String> = ["\"", "\u{201c}", "\u{201d}"].map(String::from).to_vec();
    let t = now();
    let hi = format_chat(
        &MODEL.chat,
        &[ChatMessage {
            role: ChatRole::User,
            content: "Hi".into(),
        }],
        "",
        "",
    )
    .parts;
    engine
        .generate(
            &hi,
            &params(&|p| {
                p.max_tokens = 2.0;
                p.temperature = 0.0;
            }),
            &never,
            true,
            &now,
        )
        .await?;
    let warmup_ms = now() - t;

    let asks = game_asks(&talk);
    let mut greedy = vec![];
    let mut sampled = vec![];
    if lines {
        mark("lines:start");
        for (i, (parts, n)) in asks.iter().enumerate() {
            let t = now();
            let p = params(&|p| {
                p.temperature = 0.0;
                p.max_tokens = 160.0;
                p.stop_at = Some(stops.clone());
                p.sentences = Some(*n as f64);
            });
            let r = engine.generate(parts, &p, &never, true, &now).await?;
            greedy.push(sample(
                &format!(
                    "line {} ({n} sentence{})",
                    i + 1,
                    if *n > 1 { "s" } else { "" }
                ),
                &r,
                now() - t,
            ));
        }
        for (i, (parts, n)) in asks.iter().enumerate() {
            let t = now();
            let p = params(&|p| {
                p.seed = 1000.0 + i as f64;
                p.max_tokens = 160.0;
                p.stop_at = Some(stops.clone());
                p.sentences = Some(*n as f64);
            });
            let r = engine.generate(parts, &p, &never, true, &now).await?;
            sampled.push(sample(
                &format!(
                    "sampled {} ({n} sentence{})",
                    i + 1,
                    if *n > 1 { "s" } else { "" }
                ),
                &r,
                now() - t,
            ));
        }
        mark("lines:end");
    }
    let long = long_prompt();
    let mut runs = vec![];
    let mut speeds = vec![];
    let mut prefills = vec![];
    mark("decode:start");
    for i in 0..decode_runs {
        let t = now();
        let p = params(&|p| {
            p.temperature = 0.0;
            p.max_tokens = decode_tokens as f64;
            p.stop_at_newline = Some(false);
            p.stop_at = Some(vec![]);
        });
        let r = engine.generate(&long, &p, &never, true, &now).await?;
        speeds.push(if r.decode_ms > 0.0 {
            r.decode_tokens as f64 / r.decode_ms * 1000.0
        } else {
            0.0
        });
        prefills.push(r.prefill_ms);
        runs.push(sample(&format!("decode {}", i + 1), &r, now() - t));
    }
    mark("decode:end");
    let model = &engine.gpu;
    let fallback = || {
        obj(&[
            ("promptTokens", 0.into()),
            ("cachedTokens", 0.into()),
            ("prefillMs", 0.into()),
        ])
    };
    let (dp, dd) = model.dispatches();
    let to_array = |v: Vec<Object>| v.into_iter().collect::<Array>();
    Ok(obj(&[
        ("client", "rs".into()),
        ("adapter", adapter.into()),
        ("isolated", isolated().into()),
        (
            "cores",
            num(
                &get(&js_sys::global(), "navigator"),
                "hardwareConcurrency",
                0.0,
            )
            .into(),
        ),
        (
            "userAgent",
            get(&get(&js_sys::global(), "navigator"), "userAgent"),
        ),
        ("loadMs", load_ms.into()),
        ("loadProgress", progress.into()),
        ("warmupMs", warmup_ms.into()),
        (
            "cold",
            greedy.first().cloned().unwrap_or_else(fallback).into(),
        ),
        (
            "cached",
            greedy.get(1).cloned().unwrap_or_else(fallback).into(),
        ),
        (
            "decode",
            obj(&[
                ("runs", to_array(runs).into()),
                ("tokPerS", median(speeds.clone()).into()),
                (
                    "minTokPerS",
                    speeds.iter().cloned().fold(f64::MAX, f64::min).into(),
                ),
                (
                    "maxTokPerS",
                    speeds.iter().cloned().fold(0.0, f64::max).into(),
                ),
                ("prefillMs", median(prefills).into()),
            ])
            .into(),
        ),
        ("lines", to_array(greedy).into()),
        ("sampled", to_array(sampled).into()),
        ("gpuBytes", (model.gpu_bytes as f64).into()),
        (
            "dispatches",
            obj(&[
                ("prompt", (dp as u32).into()),
                ("decode", (dd as u32).into()),
                ("chain", (model.chain as u32).into()),
            ])
            .into(),
        ),
        ("ctx", (CTX as u32).into()),
        ("tokenizerMs", tokenizer_ms.into()),
        ("tokenizerBytes", (table.len() as u32).into()),
        ("rulesMs", rules_ms.into()),
        ("cacheBytes", (model.cache_bytes() as f64).into()),
        ("cacheHits", (engine.hits as u32).into()),
        ("cacheMisses", (engine.misses as u32).into()),
        ("sha256Ok", (sha == PACK_SHA256).into()),
        ("sha256", sha.into()),
        ("wasmMemory", (wasm_memory() as f64).into()),
    ]))
}

pub(crate) fn wasm_memory() -> usize {
    wasm_bindgen::memory()
        .unchecked_into::<js_sys::WebAssembly::Memory>()
        .buffer()
        .unchecked_into::<js_sys::ArrayBuffer>()
        .byte_length() as usize
}

/// The whole model on one CPU thread in the worker (OD-19's number): the pack in wasm memory, the bench's decode
/// prompt read and `tokens` written greedily. No lines (seconds each).
async fn cpu_llm_bench(url: &str, tokens: usize) -> Result<Object, String> {
    let started = now();
    let bytes = Rc::new(RefCell::new(Vec::new()));
    let b2 = bytes.clone();
    stream(url, true, move |c| {
        b2.borrow_mut().extend_from_slice(c);
        None
    })
    .await?;
    let p = Pack::read(std::mem::take(&mut *bytes.borrow_mut()))?;
    let load_ms = now() - started;
    let mut m = CpuLlm::new(&p, CTX)?;
    let long = fixture_ids("long");
    let mut logits = vec![0f32; m.shape.vocab];
    let t = now();
    for (i, &id) in long.iter().enumerate() {
        m.step(
            id as usize,
            (i + 1 == long.len()).then_some(&mut logits[..]),
        );
    }
    let prefill_ms = now() - t;
    let mut ids = vec![];
    let t = now();
    for _ in 0..tokens {
        let id = super::cpu::argmax(&logits);
        ids.push(id as u32);
        m.step(id, Some(&mut logits));
    }
    let decode_ms = now() - t;
    let text = super::text(&p, &ids);
    let speed = tokens as f64 / decode_ms * 1000.0;
    let r = obj(&[
        ("name", "decode 1 (one CPU thread)".into()),
        ("promptTokens", (long.len() as u32).into()),
        ("cachedTokens", 0.into()),
        ("prefillMs", prefill_ms.into()),
        ("decodeMs", decode_ms.into()),
        ("tokens", (tokens as u32).into()),
        ("tokPerS", speed.into()),
        ("totalMs", (prefill_ms + decode_ms).into()),
        ("stop", "length".into()),
        ("text", text.into()),
        (
            "perToken",
            obj(&[
                ("run", (decode_ms / tokens as f64).into()),
                ("read", 0.into()),
                ("pick", 0.into()),
            ])
            .into(),
        ),
    ]);
    Ok(obj(&[
        ("client", "rs".into()),
        ("device", "cpu".into()),
        (
            "adapter",
            obj(&[("adapter", "none (one CPU thread, wasm simd128)".into())]).into(),
        ),
        ("isolated", isolated().into()),
        (
            "cores",
            num(
                &get(&js_sys::global(), "navigator"),
                "hardwareConcurrency",
                0.0,
            )
            .into(),
        ),
        (
            "userAgent",
            get(&get(&js_sys::global(), "navigator"), "userAgent"),
        ),
        ("loadMs", load_ms.into()),
        ("loadProgress", Array::new().into()),
        ("warmupMs", 0.into()),
        ("cold", r.clone().into()),
        ("cached", r.clone().into()),
        (
            "decode",
            obj(&[
                ("runs", Array::of1(&r).into()),
                ("tokPerS", speed.into()),
                ("minTokPerS", speed.into()),
                ("maxTokPerS", speed.into()),
                ("prefillMs", prefill_ms.into()),
            ])
            .into(),
        ),
        ("lines", Array::new().into()),
        ("sampled", Array::new().into()),
        ("wasmMemory", (wasm_memory() as f64).into()),
    ]))
}

/// The voice spike: one block on the GPU and on one CPU thread at the frame counts of a line's graphs, and the
/// estimate of whole lines from them (gate-3.md). Today's report fields where they have a meaning.
async fn voice_bench(_options: &JsValue, base: &str) -> Result<Object, String> {
    let url = format!("{}voice/supertonic-3/block.llpk", site_root(base));
    let started = now();
    let bytes = Rc::new(RefCell::new(Vec::new()));
    let b2 = bytes.clone();
    stream(&url, false, move |c| {
        b2.borrow_mut().extend_from_slice(c);
        None
    })
    .await?;
    let p = Pack::read(std::mem::take(&mut *bytes.borrow_mut()))?;
    let w = voice::Weights::of(&p)?;
    let (device, queue, adapter) = gpu().await?;
    let load_ms = now() - started;
    let blocks = Array::new();
    let mut gpu_rate = vec![];
    let mut cpu_rate = vec![];
    let mut warmup_ms = 0.0;
    let mut floor = 0.0;
    mark("voice:start");
    for t in [15usize, 43, 129, 258] {
        let x = voice::input(t);
        let c0 = now();
        let reps = if t > 100 { 1 } else { 3 };
        for _ in 0..reps {
            std::hint::black_box(voice::cpu_block(&w, &x, t));
        }
        let cpu_ms = (now() - c0) / reps as f64;
        let w0 = now();
        let b = voice::GpuBlock::new(device.clone(), queue.clone(), &p.header, &p.bytes, t).await?;
        b.queue.write_buffer(&b.x, 0, unsafe {
            std::slice::from_raw_parts(x.as_ptr() as *const u8, x.len() * 4)
        });
        let first = b.run(1).await;
        if warmup_ms == 0.0 {
            warmup_ms = now() - w0;
        }
        let want = voice::cpu_block(&w, &x, t);
        // (NaN counts as the worst: a broken kernel must not read as exact.)
        let worst = if first.len() != want.len() {
            f32::INFINITY
        } else {
            first
                .iter()
                .zip(&want)
                .map(|(a, b)| {
                    let d = (a - b).abs() / (1.0 + b.abs());
                    if d.is_nan() { f32::INFINITY } else { d }
                })
                .fold(0f32, f32::max)
        };
        let gpu_ms = b.time(40, 5, &now).await;
        if floor == 0.0 {
            floor = b.dispatch_floor(400, &now).await / 1000.0;
        }
        gpu_rate.push((t, voice::block_macs(t) / gpu_ms * 1000.0));
        cpu_rate.push((t, voice::block_macs(t) / cpu_ms * 1000.0));
        blocks.push(&obj(&[
            ("frames", (t as u32).into()),
            ("gpuMs", gpu_ms.into()),
            ("cpuMs", cpu_ms.into()),
            ("gpuGmacs", (voice::block_macs(t) / gpu_ms / 1e6).into()),
            ("cpuGmacs", (voice::block_macs(t) / cpu_ms / 1e6).into()),
            ("worstDiff", (worst as f64).into()),
        ]));
    }
    mark("voice:end");
    let pick =
        |m: &[(usize, f64)], t: usize| m.iter().min_by_key(|(k, _)| k.abs_diff(t)).unwrap().1;
    let est = |m: &[(usize, f64)], s: f64, f: f64| {
        let e = voice::line_estimate(&p.header.meta, s, &|t| pick(m, t), f);
        (e, e.iter().sum::<f64>())
    };
    let (ge, gt) = est(&gpu_rate, 3.0, floor);
    let (ce, ct) = est(&cpu_rate, 3.0, 0.0);
    let estimate = |e: [f64; 3], total: f64| {
        obj(&[
            ("lineSeconds", 3.0.into()),
            ("textMs", (e[0] * 1e3).into()),
            ("vectorFieldMs", (e[1] * 1e3).into()),
            ("vocoderMs", (e[2] * 1e3).into()),
            ("totalMs", (total * 1e3).into()),
            ("speed", (3.0 / total).into()),
        ])
    };
    let weights = voice::graph_bytes(&p.header.meta);
    Ok(obj(&[
        ("client", "rs".into()),
        ("device", "gpu".into()),
        ("adapter", adapter.into()),
        ("isolated", isolated().into()),
        (
            "userAgent",
            get(&get(&js_sys::global(), "navigator"), "userAgent"),
        ),
        ("loadMs", load_ms.into()),
        ("warmupMs", warmup_ms.into()),
        // The whole voice's weights as shipped (8-bit) plus the block's activations at 258 frames: an estimate.
        (
            "gpuLoaded",
            (weights + ((voice::C * 3 + voice::F) * 258 * 4) as f64).into(),
        ),
        ("gpuPeak", 0.into()),
        ("gpuAfter", 0.into()),
        ("workerLoaded", (wasm_memory() as f64).into()),
        ("workerAfter", (wasm_memory() as f64).into()),
        ("lines", Array::new().into()),
        ("speed", (3.0 / gt).into()),
        ("perSecond", obj(&[]).into()),
        ("estimated", true.into()),
        ("dispatchFloorUs", (floor * 1e6).into()),
        ("blocks", blocks.into()),
        ("gpuEstimate", estimate(ge, gt).into()),
        ("cpuEstimate", estimate(ce, ct).into()),
    ]))
}
