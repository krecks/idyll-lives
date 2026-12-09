//! The ML worker (`ml_main`) and what its services share: its own GPU device, the weights streamed to the GPU (fetch
//! → `DecompressionStream` → 8 MB staging → `writeBuffer`), the page's clock and JS objects.

use super::pack;
use crate::llm::gpu::GpuLlm;
use js_sys::{Object, Promise, Reflect};
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::JsCast;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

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

// ---- the ML worker ------------------------------------------------------------------------------------------------

fn scope() -> web_sys::DedicatedWorkerGlobalScope {
    js_sys::global().unchecked_into()
}

fn post(v: &JsValue) {
    let _ = scope().post_message(v);
}

/// The ML worker's entry: the services' messages answered (`service::web::handle`).
#[cfg_attr(feature = "entries", wasm_bindgen)]
pub fn ml_main() {
    // A panic traps and leaves this module broken: its message goes to the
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
    // The services' messages (`type`: load, generate, speak, abort).
    let on = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        crate::service::web::handle(&e.data());
    });
    scope().set_onmessage(Some(on.as_ref().unchecked_ref()));
    on.forget();
    post(&obj(&[("ready", true.into())]));
}

/// The site's root from a page's or worker's address (`…/assets/ml-worker.js?x` → `…/`): the model files sit there.
pub(crate) fn site_root(href: &str) -> String {
    let page = href.split(['?', '#']).next().unwrap_or(href);
    let dir = &page[..page.rfind('/').map_or(0, |i| i + 1)];
    let parent = dir.trim_end_matches('/');
    format!("{}/", &parent[..parent.rfind('/').unwrap_or(0)])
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
}

impl Loader {
    pub(crate) fn feed(&mut self, mut bytes: &[u8]) -> Result<(), String> {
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
