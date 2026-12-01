//! `__llmBench()` (`web/src/talk/index.ts`): the model's device test (`client_ml::devices::run_device_test`) run in
//! the game's client over the game's own services (the voices' `Hub`, made if there is none), the way Settings would
//! run it: the device the Language model setting picks, the frames this thread draws meanwhile, the report kept in
//! `localStorage` (`littlelives.deviceTests.5`). Answers the `DeviceReport`, or null when it was stopped.
//! (`client_ml::service::web`'s own `PageEnv` is the bench page's: it needs a window, this runs in the client worker.)

use client_base::settings::Settings;
use client_media::talk_prompt::TalkText;
use client_ml::devices::{self, DeviceTest, Env, Store};
use client_ml::schedule::{Device, Want};
use client_ml::service::web::{Hub, HubRef};
use client_ml::service::{Ask, Clip, GenResult, Outcome, State, VoiceParams};
use client_web::worker;
use js_sys::Function;
use serde_json::Value;
use std::cell::RefCell;
use std::rc::Rc;
use wasm_bindgen::prelude::*;

/// The game's services, a frame watch on this thread.
struct GameEnv {
    hub: HubRef,
    /// Collecting, and the gaps between this thread's frames (ms).
    frames: Rc<RefCell<(bool, Vec<f64>)>>,
}

async fn sleep(ms: f64) {
    let global = js_sys::global();
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        if let Ok(set) = worker::get(&global, "setTimeout").dyn_into::<Function>() {
            let _ = set.call2(&global, &resolve, &ms.into());
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// The page's clock, as the services keep theirs (`performance.now()`).
fn now() -> f64 {
    worker::now() - worker::time_origin()
}

/// Polls `f` over the hub every 25 ms until it answers (the hub takes its workers' messages meanwhile).
async fn until<T>(hub: &HubRef, mut f: impl FnMut(&mut Hub) -> Option<T>) -> T {
    loop {
        if let Some(v) = f(&mut hub.borrow_mut()) {
            return v;
        }
        sleep(25.0).await;
    }
}

/// The frames this thread draws, each gap kept while collecting (`requestAnimationFrame`, a worker's too).
fn watch_frames(frames: Rc<RefCell<(bool, Vec<f64>)>>) {
    let last = Rc::new(std::cell::Cell::new(None::<f64>));
    let me: Rc<RefCell<Option<Function>>> = Rc::default();
    let again = me.clone();
    let f = Closure::<dyn FnMut(f64)>::new(move |t: f64| {
        if !frames.borrow().0 {
            again.borrow_mut().take();
            return;
        }
        if let Some(p) = last.replace(Some(t)) {
            frames.borrow_mut().1.push(t - p);
        }
        if let Some(f) = again.borrow().as_ref() {
            let _ = worker::request_frame(f);
        }
    });
    let f: Function = f.into_js_value().unchecked_into();
    let _ = worker::request_frame(&f);
    *me.borrow_mut() = Some(f);
}

impl Env for GameEnv {
    async fn gpu_name(&mut self) -> String {
        client_ml::service::web::gpu_name().await
    }
    async fn has_webgpu(&mut self) -> bool {
        !worker::get(&worker::get(&js_sys::global(), "navigator"), "gpu").is_undefined()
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
        js_sys::Date::now()
    }
    fn iso_date(&self) -> String {
        js_sys::Date::new_0().to_iso_string().into()
    }
    async fn sleep(&mut self, ms: f64) {
        sleep(ms).await;
    }
    fn frames_begin(&mut self) {
        *self.frames.borrow_mut() = (true, vec![]);
        watch_frames(self.frames.clone());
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
            llm.ensure(sched, js_sys::Date::now(), Some(device));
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
            llm.generate(sched, js_sys::Date::now(), ask)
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
        client_ml::service::web::synthesize_on(&self.hub, text, v).await
    }
}

/// The reports as stored: read from the client's copy of `localStorage`, written through the shell.
pub struct Reports(pub client_web::storage::Local);

impl Store for Reports {
    fn get(&self, key: &str) -> Option<String> {
        self.0.get(key).map(String::from)
    }
    fn set(&mut self, key: &str, value: String) {
        self.0.set(key, value);
    }
    fn remove(&mut self, key: &str) {
        self.0.remove(key);
    }
}

/// Runs the test on `hub` with the talk text at `talk_url`; the report as JSON (null: stopped).
pub async fn run(
    hub: HubRef,
    settings: Settings,
    talk_url: String,
    mut store: Reports,
) -> Result<Value, String> {
    let text: TalkText = serde_json::from_str(
        &client_web::fetch::fetch_text(&talk_url)
            .await
            .map_err(|e| format!("{talk_url}: {e:?}"))?,
    )
    .map_err(|e| e.to_string())?;
    let t = RefCell::new(DeviceTest {
        reports: devices::read_reports(&mut store),
        ..DeviceTest::default()
    });
    let setting = match settings.llm_device {
        client_base::settings::Device::Gpu => Some(Device::Gpu),
        client_base::settings::Device::Cpu => Some(Device::Cpu),
        client_base::settings::Device::Auto => None,
    };
    let device = t.borrow().llm_device(setting);
    hub.borrow_mut().sched.start_models();
    let mut env = GameEnv {
        hub,
        frames: Rc::default(),
    };
    let report = devices::run_device_test(&mut env, &t, &mut store, &text, device).await?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}
