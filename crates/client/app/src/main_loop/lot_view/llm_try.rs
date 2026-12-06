//! The language model's device test and sample (`web/src/talk/talk.svelte.ts`, `talk/index.ts`; Settings > Voices'
//! "On this computer" and "Try the model", and `__llmBench()`): the test (`client_ml::devices::run_device_test`) runs
//! in the game's client over the game's own services (the voices' `Hub`, made if there is none), with the frames this
//! thread draws meanwhile; its reports are the voices' (`voices::tests`), kept in `localStorage`
//! (`littlelives.deviceTests.5`) through the shell. It runs on its own when the model's lines are chosen and it was not
//! run here, and what it finds is applied to the settings (`applyReport`).
//! (`client_ml::service::web`'s own `PageEnv` is the bench page's: it needs a window, this runs in the client worker.)

use super::voices::{self, device_of, hub, hub_for, tests};
use crate::main_loop::sound;
use client_audio::commands::Place;
use client_base::settings::{Settings, VoiceWriter};
use client_media::llm_chat::MODEL;
use client_media::talk_clean::{CleanOptions, clean_line};
use client_media::talk_prompt::TalkText;
use client_ml::devices::{self, DeviceReport, Env, LINE_STOPS, LINE_TOKENS, Store, TalkSettings};
use client_ml::schedule::{Device, Want};
use client_ml::service::web::{Hub, HubRef};
use client_ml::service::{self as ml, Ask, Clip, GenResult, Outcome, State, VoiceParams};
use client_ui::screens::shell::{LlmTry, VoiceState};
use client_web::worker::{self, Link};
use js_sys::Function;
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

/// Polls `f` over the hub every 25 ms until it answers (the hub takes its workers' messages meanwhile). The hub is
/// pumped each time: off a game (the menu's Settings) no frame of the voices' does it.
async fn until<T>(hub: &HubRef, mut f: impl FnMut(&mut Hub) -> Option<T>) -> T {
    loop {
        let answer = {
            let mut h = hub.borrow_mut();
            h.pump();
            f(&mut h)
        };
        if let Some(v) = answer {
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
            // (A stopped test unloads the model: it would never come.)
            _ if tests().borrow().stopping => Some(Err("stopped".into())),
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

/// The reports' writes, through the shell (the reports themselves are read once, `voices::tests`).
struct Reports(client_web::storage::Local);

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

/// Settings' test and sample, between frames.
#[derive(Default)]
struct Try {
    /// `test_devices` under way (from before the test itself starts); it failed before testing (then it is not run
    /// on its own again); a report to apply to the settings.
    testing: bool,
    failed: bool,
    found: Option<DeviceReport>,
    /// A sample line being written, the last one (or why there is none), how many were asked.
    writing: bool,
    written: String,
    samples: usize,
}

thread_local! {
    static TRY: RefCell<Try> = RefCell::default();
}

/// The talk text's address from the page's (`content/talk/en.json`).
pub fn talk_url(page: &str) -> String {
    client_base::url::Url::parse(page, None)
        .and_then(|b| client_base::url::Url::parse("../content/talk/en.json", Some(&b)))
        .map(|u| u.href())
        .unwrap_or_default()
}

async fn talk(url: &str) -> Result<TalkText, String> {
    let text = client_web::fetch::fetch_text(url)
        .await
        .map_err(|e| format!("{url}: {e:?}"))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn user_agent() -> String {
    worker::get(&worker::get(&js_sys::global(), "navigator"), "userAgent")
        .as_string()
        .unwrap_or_default()
}

/// The test with the model on `device` (None: stopped), its report kept.
async fn run(
    hub: HubRef,
    text: &TalkText,
    device: Device,
    link: Link,
) -> Result<Option<DeviceReport>, String> {
    hub.borrow_mut().sched.start_models();
    let mut env = GameEnv {
        hub,
        frames: Rc::default(),
    };
    let mut store = Reports(client_web::storage::Local::new(vec![], Some(link)));
    devices::run_device_test(&mut env, &tests(), &mut store, text, device).await
}

/// "Test" (`testDevices`): the test where the model runs, and what it found applied to the settings (by `follow`). On
/// Auto it tests the graphics card, and the processor if the card is missing or wanting; `again`: those already tested
/// too (else only what has no result yet).
pub fn test_devices(s: &Settings, again: bool, page: &str, link: Link, wake: Rc<dyn Fn()>) {
    if tests().borrow().running
        || TRY.with(|t| std::mem::replace(&mut t.borrow_mut().testing, true))
    {
        return;
    }
    let (s, url) = (s.clone(), talk_url(page));
    wasm_bindgen_futures::spawn_local(async move {
        let found = async {
            let text = talk(&url).await?;
            let hub = hub_for(&s, wake.clone())
                .await
                .ok_or("the ML services could not be made")?;
            let (t, setting) = (tests(), device_of(s.llm_device));
            let mut r = None;
            if setting.is_none()
                && t.borrow().gpu != "none"
                && (again || t.borrow().report_for(Device::Gpu).is_none())
            {
                r = run(hub.clone(), &text, Device::Gpu, link.clone()).await?;
                if r.is_none() {
                    return Ok(None);
                }
            }
            let device = t.borrow().llm_device(setting);
            if r.as_ref().map(|r| r.device.as_str()) != Some(device.as_str())
                && (again || t.borrow().report_for(device).is_none())
            {
                r = run(hub, &text, device, link).await?;
            }
            Ok::<_, String>(r)
        }
        .await;
        TRY.with(|t| {
            let mut t = t.borrow_mut();
            t.testing = false;
            match found {
                Ok(r) => t.found = r,
                Err(e) => {
                    t.failed = true;
                    web_sys::console::warn_1(&format!("[voices] the device test: {e}").into());
                }
            }
        });
        wake();
    });
}

/// "Stop" (`stopDeviceTest`): the model unloads, what it was doing fails, nothing is kept.
pub fn stop_device_test() {
    if devices::stop_device_test(&tests())
        && let Some(hub) = hub()
    {
        let mut h = hub.borrow_mut();
        let Hub { sched, llm, .. } = &mut *h;
        llm.unload(sched);
    }
}

/// Each frame (`talk.svelte.ts`): the test run on its own while the model's lines are chosen and it was not run here
/// (once the GPU's name is known: results are kept per GPU; not again if the player stopped it), and what a test found
/// applied to `s` (`applyReport`). The toast to show and for how long (ms) when that changed them.
pub fn follow(
    s: &mut Settings,
    page: &str,
    link: &Link,
    wake: &Rc<dyn Fn()>,
) -> Option<(String, u32)> {
    if s.voices && s.voice_writer == VoiceWriter::Llm {
        voices::learn_gpu(wake.clone());
        let t = tests();
        let due = {
            let t = t.borrow();
            let idle = !t.running && TRY.with(|x| !x.borrow().testing && !x.borrow().failed);
            idle && !t.gpu.is_empty() && !t.stopped && t.report(device_of(s.llm_device)).is_none()
        };
        if due {
            test_devices(s, false, page, link.clone(), wake.clone());
        }
    }
    let r = TRY.with(|t| t.borrow_mut().found.take())?;
    let mut talk = TalkSettings {
        voices: s.voices,
        voice_writer: if s.voice_writer == VoiceWriter::Llm {
            "llm"
        } else {
            "lines"
        }
        .into(),
    };
    let toast = devices::apply_report(&r, &mut talk, &user_agent())?;
    s.voices = talk.voices;
    if talk.voice_writer == "lines" {
        s.voice_writer = VoiceWriter::Lines;
    }
    Some(toast)
}

/// "Write a sample line" (`sampleLine`, then `speak` and `playClip`): a line for each of the test's moments in turn,
/// said in a woman's voice.
pub fn write_sample(s: &Settings, page: &str, wake: Rc<dyn Fn()>) {
    let at = TRY.with(|t| {
        let mut t = t.borrow_mut();
        (!std::mem::replace(&mut t.writing, true)).then(|| {
            t.samples += 1;
            t.samples - 1
        })
    });
    let Some(at) = at else { return };
    let (s, url) = (s.clone(), talk_url(page));
    wasm_bindgen_futures::spawn_local(async move {
        let line = async {
            let text = talk(&url).await?;
            let hub = hub_for(&s, wake.clone())
                .await
                .ok_or("the ML services could not be made")?;
            hub.borrow_mut().sched.start_models();
            let mut env = GameEnv {
                hub,
                frames: Rc::default(),
            };
            let device = tests().borrow().llm_device(device_of(s.llm_device));
            env.ensure_llm(device).await?;
            let asks = devices::test_prompts(&text);
            let at = at % asks.len().max(1);
            let Some(Some(ask)) = asks.get(at) else {
                return Ok(None);
            };
            // (The test's moment `at` asks for `at + 1` sentences.)
            let mut params = MODEL.defaults.clone();
            params.seed = f64::from(js_sys::Date::now() as u64 as u32);
            params.max_tokens = LINE_TOKENS;
            params.stop_at = Some(LINE_STOPS.map(String::from).to_vec());
            params.sentences = Some((at + 1) as f64);
            let g = env
                .generate(Ask {
                    messages: ask.messages.clone(),
                    params,
                    reply: ask.reply.clone(),
                    lead: ask.lead.clone(),
                    deadline: f64::MAX,
                })
                .await?;
            Ok::<_, String>(g.and_then(|g| {
                let options = CleanOptions {
                    me: "Mia".into(),
                    names: vec!["Tom".into()],
                    blocklist: text.blocklist.clone(),
                    cut: devices::cut_short(&g),
                    ..Default::default()
                };
                clean_line(&g.text, &options)
            }))
        }
        .await;
        let written = match &line {
            Ok(Some(line)) => line.clone(),
            Ok(None) => "(nothing usable this time: try again)".into(),
            Err(e) => format!("Failed: {e}"),
        };
        TRY.with(|t| t.borrow_mut().written = written);
        wake();
        if let (Ok(Some(line)), Some(hub)) = (line, hub()) {
            let voice = client_base::voices::voice_for(7.0, Some("female"), None, None);
            match client_ml::service::web::synthesize_on(&hub, &line, &voices::ml_voice(&voice))
                .await
            {
                Ok(clip) => {
                    sound::with(|h| h.clip_play(clip.samples, Place::default()));
                }
                Err(e) => {
                    web_sys::console::warn_1(&format!("[voices] the sample line: {e}").into())
                }
            }
        }
        TRY.with(|t| t.borrow_mut().writing = false);
        wake();
    });
}

/// What Settings > Voices shows of the model (`llmStatus`, `deviceTest`, `deviceText`, the sample).
pub fn tryout(s: &Settings) -> LlmTry {
    let setting = device_of(s.llm_device);
    let t = tests();
    let t = t.borrow();
    let mut l = LlmTry {
        on_cpu: t.llm_device(setting) == Device::Cpu,
        download_mb: ml::llm_files("").iter().map(|f| f.size as f64).sum::<f64>() / 1e6,
        label: MODEL.label,
        about: MODEL.about,
        licence: MODEL.licence,
        testing: t.running,
        step: t.step.clone(),
        test_progress: t.progress as f32,
        stopping: t.stopping,
        tested: t.report(setting).is_some(),
        report: devices::device_text(&t, setting, &user_agent()),
        ..LlmTry::default()
    };
    // (Where it is loaded, else where the setting and the test put it.)
    if let Some(st) = hub()
        .map(|h| h.borrow().llm.status.clone())
        .filter(|st| st.state != State::Off)
    {
        l.state = match st.state {
            State::Loading => VoiceState::Loading,
            State::Ready => VoiceState::Ready,
            _ => VoiceState::Error,
        };
        l.progress = st.progress as f32;
        l.error = st.error;
        l.on_cpu = st.device == Device::Cpu;
    }
    TRY.with(|x| {
        let x = x.borrow();
        l.testing |= x.testing;
        l.writing = x.writing;
        l.written = x.written.clone();
    });
    l
}

/// `__llmBench()`: the test on the device the Language model setting picks, as Settings would run it; the report as
/// JSON (null: stopped).
#[cfg(feature = "bench")]
pub async fn bench(
    settings: Settings,
    page: String,
    link: Link,
    wake: Rc<dyn Fn()>,
) -> Result<serde_json::Value, String> {
    let text = talk(&talk_url(&page)).await?;
    let hub = hub_for(&settings, wake)
        .await
        .ok_or("__llmBench: the ML services could not be made")?;
    let device = tests().borrow().llm_device(device_of(settings.llm_device));
    let report = run(hub, &text, device, link).await?;
    serde_json::to_value(report).map_err(|e| e.to_string())
}
