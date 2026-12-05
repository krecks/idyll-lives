//! The residents' voices in the game (ML-05): the director (`client_audio::voices::director`) over the ML worker's
//! services (`client_ml::service`, ML-04) and the client's sound, mouths and toasts.
//!
//! - **The services** live on this thread (`Hub`, its schedule and both services); their workers run the ML module
//!   (`client-ml.wasm`, compiled here once, its own GPU device each). They start with the first game that has voices
//!   on, and models start once the game is revealed (`start_models`); while the lot view builds a scene inference is
//!   held off (`hold`).
//! - **The director** takes a frame each time the game does: what the services gave, the lines moved on, new lines
//!   every 100 ms. Clips play through the sound's hub (`sound::Hub::clip_play`), the mouths are the residents'
//!   (`Life::set_speech`), toasts the session's. Subtitles are kept (`said`) for the speech bubbles, which are G-12's
//!   overlays: nothing draws them yet.
//! - **The model's lines** need its device test to have found it usable here (`littlelives.deviceTests.5`, as the TS
//!   client keeps it; read once as the client starts, `tests`). The test is run by `llm_try` (on its own, from
//!   Settings, or `__llmBench`).

use super::residents::Life;
use crate::main_loop::sound;
use client_audio::commands::Place;
use client_audio::feed::Frame;
use client_audio::voices::context::{Moment, TalkWorld, gather_moment};
use client_audio::voices::director::{Director, Game, Moments};
use client_audio::voices::{Ask, Clip, Out, Reply, Speech};
use client_base::content_index::Content;
use client_base::protocol_build::{ObjectPlacement, SimInfo};
use client_base::protocol_town::HouseholdInfo;
use client_base::protocol_ui::{GoalView, RelationshipView, RoomView, SimView};
use client_base::protocol_worker::SimThreadStats;
use client_base::settings::{Device as Setting, Settings, VoiceWriter};
use client_base::url::Url;
use client_base::voices::VoiceParams;
use client_game::bridge::World;
use client_game::session::Session;
use client_game::state::GameMode;
use client_media::talk_prompt::TalkText;
use client_media::visemes::{VisemeTrack, parse_visemes};
use client_media::voice_lines::{LineRequest, Lines};
use client_ml::devices::{self, DeviceTest, Store};
use client_ml::schedule::{Device, Hold};
use client_ml::service::web::{Hub, HubRef};
use client_ml::service::{self as ml, DeviceMode, Outcome, State, VoiceSettings};
use client_scene::camera::PlayCamera;
use client_web::worker;
use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::rc::Rc;
use wasm_bindgen::JsCast;

/// The ML worker's script and module, and the device reports as stored, by plain name from the shell's files.
#[derive(Clone, Default)]
pub struct Site {
    pub worker: String,
    pub module: String,
    pub reports: Option<String>,
}

thread_local! {
    static SITE: RefCell<Site> = RefCell::default();
    /// The services, once made (one for the thread: a second game in the page keeps them).
    static HUB: RefCell<Option<HubRef>> = const { RefCell::new(None) };
    static MAKING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The device test (`deviceTest`): its reports, read once, and its run (`llm_try`); while it runs the director
    /// writes and speaks nothing.
    static TESTS: Rc<RefCell<DeviceTest>> = Rc::new(RefCell::new(DeviceTest {
        reports: devices::read_reports(&mut Reports(SITE.with(|s| s.borrow().reports.clone()))),
        ..DeviceTest::default()
    }));
    static GPU_ASKED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// The device test, the game's and Settings' (`TESTS`).
pub(super) fn tests() -> Rc<RefCell<DeviceTest>> {
    TESTS.with(Rc::clone)
}

/// The services, if they were made.
pub(super) fn hub() -> Option<HubRef> {
    HUB.with(|h| h.borrow().clone())
}

/// Learns the GPU's name once (`loadDeviceReports`; the reports are kept per GPU): `tests().gpu`, "" until known.
pub(super) fn learn_gpu(wake: Rc<dyn Fn()>) {
    if GPU_ASKED.replace(true) {
        return;
    }
    wasm_bindgen_futures::spawn_local(async move {
        let name = client_ml::service::web::gpu_name().await;
        tests().borrow_mut().gpu = name;
        wake();
    });
}

/// Set as the client starts.
pub fn set_site(site: Site) {
    SITE.with(|s| *s.borrow_mut() = site);
}

/// The reports kept, read-only: their writes go through `llm_try`.
struct Reports(Option<String>);

impl Store for Reports {
    fn get(&self, key: &str) -> Option<String> {
        (key == devices::KEY).then(|| self.0.clone()).flatten()
    }
    fn set(&mut self, _: &str, _: String) {}
    fn remove(&mut self, _: &str) {}
}

pub(super) fn device_of(s: Setting) -> Option<Device> {
    match s {
        Setting::Auto => None,
        Setting::Gpu => Some(Device::Gpu),
        Setting::Cpu => Some(Device::Cpu),
    }
}

fn voice_settings(s: &Settings) -> VoiceSettings {
    VoiceSettings {
        voices: s.voices,
        device: match s.voice_device {
            Setting::Auto => DeviceMode::Auto,
            Setting::Gpu => DeviceMode::Gpu,
            Setting::Cpu => DeviceMode::Cpu,
        },
        language: "en".into(),
    }
}

/// Compiles the ML module and makes the services over it (once a thread).
fn make_hub(settings: VoiceSettings, wake: Rc<dyn Fn()>) {
    if MAKING.with(|m| m.replace(true)) {
        return;
    }
    let site = SITE.with(|s| s.borrow().clone());
    wasm_bindgen_futures::spawn_local(async move {
        let compiled = async {
            let response = client_web::fetch::fetch_response(&site.module, "low", None)
                .await
                .ok()?;
            let module =
                wasm_bindgen_futures::JsFuture::from(js_sys::WebAssembly::compile_streaming(
                    &js_sys::Promise::resolve(&response).unchecked_into(),
                ))
                .await
                .ok()?;
            Some(module)
        };
        let Some(module) = compiled.await else {
            web_sys::console::warn_1(
                &format!("[voices] {}: the ML module did not compile", site.module).into(),
            );
            return;
        };
        let hub = Hub::with_module(&site.worker, module, settings);
        hub.borrow_mut().on_pump = Some(wake.clone());
        HUB.with(|h| *h.borrow_mut() = Some(hub));
        wake();
    });
}

/// A language's hand-written lines and the model's words (None: did not load).
type Language = (Option<Lines>, Option<TalkText>);

pub struct Voices {
    pub director: Director,
    /// The voice language's files as they came (None: still loading).
    language: Option<&'static str>,
    files: Rc<RefCell<Option<Language>>>,
    /// Clips being made, to keep in the clip cache as they come.
    keep: HashMap<u32, (String, ml::VoiceParams)>,
    /// The director's replies asked for (the device test's, `__llmBench`, are its own).
    replies: std::collections::HashSet<u32>,
    applied: Option<(VoiceSettings, Option<Device>)>,
    started: bool,
    hold: Option<Hold>,
    answers: Vec<(f64, f64, String, String)>,
    pub hidden: bool,
    /// The last frame's time (the frames' clock, ms).
    now: f64,
    /// The subtitles: who, what, until when (ms) (`__voices.stats`; G-12's bubbles show them).
    pub said: VecDeque<(f64, String, f64)>,
    /// The subtitles not yet handed to the bubbles: who, what, for how long (ms).
    fresh: Vec<(f64, String, f64)>,
    page: String,
    wake: Rc<dyn Fn()>,
    /// The director's share of a frame (ms): a running mean, and the most.
    pub ms: [f64; 2],
    /// A bench's stall each frame (ms of busy work: `__voices.stall`), and lines asked by hand.
    #[cfg(feature = "bench")]
    pub stall: f64,
    #[cfg(feature = "bench")]
    pub asked: Vec<(f64, String)>,
}

impl Voices {
    pub fn new(content: Rc<Content>, page: &str, wake: Rc<dyn Fn()>) -> Voices {
        Voices {
            director: Director::new(content),
            language: None,
            files: Rc::default(),
            keep: HashMap::new(),
            replies: Default::default(),
            applied: None,
            started: false,
            hold: None,
            answers: Vec::new(),
            hidden: false,
            now: 0.0,
            said: VecDeque::new(),
            fresh: Vec::new(),
            page: page.to_string(),
            wake,
            ms: [0.0; 2],
            #[cfg(feature = "bench")]
            stall: 0.0,
            #[cfg(feature = "bench")]
            asked: Vec::new(),
        }
    }

    /// The player started a conversation (`Effect::Conversation`).
    /// The subtitles since the last call: who, what, for how long (ms). The speech bubbles show them.
    pub fn take_said(&mut self) -> Vec<(f64, String, f64)> {
        std::mem::take(&mut self.fresh)
    }

    pub fn conversation(&mut self, a: f64, b: f64, now: f64) {
        self.director.player_conversation(a, b, now);
    }

    /// Walk mode's chat (`Effect::Answer`): answered at the next frame into `Session::answered`.
    pub fn answer(&mut self, with: f64, from: f64, words: String, before: String) {
        self.answers.push((with, from, words, before));
    }

    /// The model's lines are chosen, and the device test found it usable where it runs.
    fn llm_writes(&self, s: &Settings) -> bool {
        let t = tests();
        let t = t.borrow();
        s.voices
            && s.voice_writer == VoiceWriter::Llm
            && !t.gpu.is_empty()
            && t.usable_here(device_of(s.llm_device))
    }

    /// The language's lines and the model's words, fetched once (with the content packs' laid over them).
    fn ensure_language(&mut self, content: &Content) {
        let lang = "en";
        if self.language == Some(lang) {
            if let Some((lines, talk)) = self.files.borrow_mut().take() {
                self.director.set_language(lines, talk);
            }
            return;
        }
        self.language = Some(lang);
        let (into, wake, page) = (self.files.clone(), self.wake.clone(), self.page.clone());
        let (voice_pack, talk_pack) = (
            content.voice.get(lang).cloned(),
            content.talk.get(lang).cloned(),
        );
        wasm_bindgen_futures::spawn_local(async move {
            let base = Url::parse(&page, None);
            let get = |path: &'static str| {
                let url = base
                    .as_ref()
                    .and_then(|b| Url::parse(path, Some(b)))
                    .map(|u| u.href());
                async move {
                    match url {
                        Some(u) => client_web::fetch::fetch_text(&u).await.ok(),
                        None => None,
                    }
                }
            };
            let lines = get("../content/voice/en.json")
                .await
                .and_then(|t| Lines::from_json(&t, voice_pack.as_ref()));
            let talk = get("../content/talk/en.json").await.and_then(|t| {
                let v: serde_json::Value = serde_json::from_str(&t).ok()?;
                let v = match &talk_pack {
                    Some(p) => client_base::content_index::merge_deep(&v, p),
                    None => v,
                };
                serde_json::from_value(v).ok()
            });
            *into.borrow_mut() = Some((lines, talk));
            wake();
        });
    }

    /// The services follow the settings (`talk.svelte.ts`, the voice service's effect): voices loaded or unloaded,
    /// the device, the model loaded while its lines are used.
    /// `now`: the frames' clock, the page's `performance.now()` as the services' is (not `worker::now`'s epoch).
    fn follow(&mut self, hub: &mut Hub, s: &Settings, revealed: bool, building: bool, now: f64) {
        if revealed && !self.started {
            self.started = true;
            hub.sched.start_models();
        }
        // (A scene being built holds speech off: its frames are the lot's.)
        match (building, self.hold.take()) {
            (true, None) => self.hold = Some(hub.sched.hold(now, "scene")),
            (true, Some(h)) => self.hold = Some(h),
            (false, Some(h)) => hub.sched.release(now, h),
            (false, None) => {}
        }
        // (Nothing changes while the device test runs: it loads what it tests, and unloads it after.)
        if tests().borrow().running {
            return;
        }
        let want = (voice_settings(s), self.llm_device(s));
        if self.applied.as_ref() == Some(&want)
            && !(want.1.is_some() && hub.llm.status.state == State::Off)
        {
            return;
        }
        let Hub {
            sched,
            voice,
            llm: model,
            ..
        } = hub;
        if self.applied.as_ref().map(|a| &a.0) != Some(&want.0) {
            voice.settings = want.0.clone();
            voice.apply_settings(sched);
        }
        match want.1 {
            Some(d) => model.ensure(sched, js_sys::Date::now(), Some(d)),
            None if model.status.state != State::Off => model.unload(sched),
            None => {}
        }
        self.applied = Some(want);
    }

    /// A frame of the game's: the director takes what came, moves its lines on and decides new ones. Whether it
    /// wants frames to keep coming (a line being made, written or played).
    #[allow(clippy::too_many_arguments)]
    pub fn frame(
        &mut self,
        now: f64,
        f: &Frame,
        session: &mut Session,
        life: Option<&mut Life>,
        camera: &PlayCamera,
        css: (f64, f64),
        world: Option<&World>,
        content: &Content,
        sim: Option<SimThreadStats>,
        building: bool,
    ) -> bool {
        let began = worker::now();
        // (Borrowed, not copied: the roster and the settings are read each frame.)
        let settings = &session.settings;
        if settings.voices {
            make_hub(voice_settings(settings), self.wake.clone());
            // (The reports are kept per graphics card: its name first.)
            learn_gpu(self.wake.clone());
        }
        self.ensure_language(content);
        let Some(hub) = HUB.with(|h| h.borrow().clone()) else {
            return false;
        };
        let mut hub = hub.borrow_mut();
        self.follow(&mut hub, settings, session.revealed(), building, now);
        self.now = now;
        hub.pump();
        let g = &session.game;
        let game = Game {
            inspected: g.people.inspected,
            live: g.live.mode == GameMode::Live,
            hidden: self.hidden,
            speed: g.clock.speed,
            roster: &g.people.roster,
            voices: settings.voices,
            subtitles: settings.subtitles,
            auto_device: settings.voice_device == Setting::Auto,
            llm_writes: self.llm_writes(settings),
        };
        let device = self.llm_device(settings);
        let told = Told {
            game: g,
            world,
            content,
        };
        let mut link = Link {
            hub: &mut hub,
            keep: &mut self.keep,
            replies: &mut self.replies,
            testing: tests().borrow().running,
            now,
        };
        let mut show = Show {
            life,
            camera,
            css,
            now,
            said: &mut self.said,
            fresh: &mut self.fresh,
            toasts: Vec::new(),
        };
        self.director
            .update(f, &game, sim.as_ref(), &mut link, &mut show, &told);
        for (with, from, words, before) in std::mem::take(&mut self.answers) {
            if let Some(d) = device {
                link.hub
                    .llm
                    .ensure(&mut link.hub.sched, js_sys::Date::now(), Some(d));
            }
            self.director
                .answer(with, from, &words, &before, f, &game, &mut link, &told);
        }
        #[cfg(feature = "bench")]
        for (id, text) in std::mem::take(&mut self.asked) {
            self.director.say_now(id, &text, f, &game, &mut link);
        }
        let toasts = std::mem::take(&mut show.toasts);
        let stats = self.director.stats(&game);
        drop(hub);
        for reply in self.director.take_answers() {
            session.answered(reply);
        }
        for t in toasts {
            session.toast(&t);
        }
        self.said.retain(|s| s.2 > now);
        #[cfg(feature = "bench")]
        if self.stall > 0.0 && stats.in_flight + stats.writing > 0 {
            // (A bench's slow frames while speech is made: the step-down's check.)
            let until = worker::now() + self.stall;
            while worker::now() < until {}
        }
        let took = worker::now() - began;
        self.ms = [
            self.ms[0] + (took - self.ms[0]) * 0.05,
            self.ms[1].max(took),
        ];
        stats.speaking + stats.in_flight + stats.writing > 0
    }

    /// Where walk mode's chat asks the model (None: its lines are not chosen here).
    fn llm_device(&self, s: &Settings) -> Option<Device> {
        self.llm_writes(s)
            .then(|| tests().borrow().llm_device(device_of(s.llm_device)))
    }

    /// `__voices.stats()`: the director's counts, the services' states, the lines heard, the subtitles, the rows
    /// whose mouths move.
    #[cfg(feature = "bench")]
    pub fn json(&self, session: &Session, life: Option<&Life>) -> serde_json::Value {
        let s = &session.settings;
        let g = &session.game;
        let game = Game {
            inspected: g.people.inspected,
            live: g.live.mode == GameMode::Live,
            hidden: self.hidden,
            speed: g.clock.speed,
            roster: &g.people.roster,
            voices: s.voices,
            subtitles: s.subtitles,
            auto_device: s.voice_device == Setting::Auto,
            llm_writes: self.llm_writes(s),
        };
        let st = self.director.stats(&game);
        let services = HUB.with(|h| {
            h.borrow().as_ref().map(|hub| {
                let hub = hub.borrow();
                let v = hub.voice.stats(self.now);
                serde_json::json!({
                    "voice": format!("{:?}", hub.voice.status.state),
                    "voiceDevice": hub.voice.status.device.map(|d| d.as_str()),
                    "voiceError": hub.voice.status.error,
                    "llm": format!("{:?}", hub.llm.status.state),
                    "lines": v.lines, "rtf": v.rtf, "lastMs": v.last_ms, "busy": v.busy, "cachedClips": v.cached_clips,
                    "held": hub.sched.held(),
                })
            })
        });
        serde_json::json!({
            "speaking": st.speaking, "inFlight": st.in_flight, "writing": st.writing, "ahead": st.ahead,
            "spoken": st.spoken, "dropped": st.dropped, "language": st.language, "writer": st.writer,
            "paused": self.director.paused(), "pausedWhy": self.director.paused_why.map(|w| format!("{w:?}")),
            "steppedDown": self.director.stepped_down,
            "heard": self.director.heard.iter().collect::<Vec<_>>(),
            "said": self.said.iter().map(|(id, text, until)| serde_json::json!({ "id": id, "text": text, "until": until })).collect::<Vec<_>>(),
            "mouths": life.map(|l| l.speaking().iter().map(|m| m.0).collect::<Vec<_>>()).unwrap_or_default(),
            "segments": life.map(|l| l.speaking().iter().map(|m| m.1).collect::<Vec<_>>()).unwrap_or_default(),
            "services": services,
            "gpu": tests().borrow().gpu, "reports": tests().borrow().reports.len(),
            "frameMs": { "mean": self.ms[0], "most": self.ms[1] },
        })
    }
}

/// The game's session ended (`dispose`): voices paused for it may start again, its hold goes, its lines stop.
impl Drop for Voices {
    fn drop(&mut self) {
        let Some(hub) = HUB.with(|h| h.borrow().clone()) else {
            return;
        };
        let Ok(mut hub) = hub.try_borrow_mut() else {
            return;
        };
        let Hub {
            sched, voice, llm, ..
        } = &mut *hub;
        if let Some(h) = self.hold.take() {
            sched.release(self.now, h);
        }
        if self.director.paused() {
            voice.resume();
            voice.apply_settings(sched);
        }
        for job in self.director.writing_jobs() {
            llm.abort(job);
        }
    }
}

/// The services as the director sees them.
struct Link<'a> {
    hub: &'a mut Hub,
    keep: &'a mut HashMap<u32, (String, ml::VoiceParams)>,
    replies: &'a mut std::collections::HashSet<u32>,
    testing: bool,
    /// The frames' clock (the services' and the schedule's clock: `performance.now()`).
    now: f64,
}

pub(super) fn ml_voice(v: &VoiceParams) -> ml::VoiceParams {
    ml::VoiceParams {
        style: v.style.clone(),
        pitch: v.pitch as f32,
        depth: v.depth as f32,
        speed: v.speed,
    }
}

fn clip_of(c: ml::Clip) -> Clip {
    Clip {
        visemes: parse_visemes(&c.visemes),
        samples: c.samples,
    }
}

impl Speech for Link<'_> {
    fn voice_ready(&self) -> bool {
        self.hub.voice.ready()
    }
    fn voice_on_gpu(&self) -> bool {
        self.hub.voice.status.device == Some(Device::Gpu)
    }
    fn has_clip(&self, text: &str, v: &VoiceParams) -> bool {
        self.hub.voice.has_clip(text, &ml_voice(v))
    }
    fn cached_clip(&mut self, text: &str, v: &VoiceParams) -> Option<Clip> {
        self.hub.voice.cached_clip(text, &ml_voice(v)).map(clip_of)
    }
    fn speak(&mut self, text: &str, v: &VoiceParams) -> u32 {
        let v = ml_voice(v);
        let Hub { sched, voice, .. } = &mut *self.hub;
        let job = voice.synthesize(sched, text, &v);
        self.keep.insert(job, (text.to_string(), v));
        job
    }
    fn take_clips(&mut self) -> Vec<(u32, Option<Clip>)> {
        // (Only the director's: Settings' sample and speed test wait on theirs.)
        let (out, others) = std::mem::take(&mut self.hub.voice_out)
            .into_iter()
            .partition(|(job, _)| self.keep.contains_key(job));
        self.hub.voice_out = others;
        let out: Vec<(u32, Outcome<ml::Clip>)> = out;
        out.into_iter()
            .map(|(job, o)| {
                let kept = self.keep.remove(&job);
                match o {
                    Outcome::Done(c) => {
                        if let Some((text, v)) = kept {
                            self.hub.voice.keep(&text, &v, &c);
                        }
                        (job, Some(clip_of(c)))
                    }
                    _ => (job, None),
                }
            })
            .collect()
    }
    fn llm_ready(&self) -> bool {
        self.hub.llm.ready()
    }
    fn llm_on(&self) -> bool {
        self.hub.llm.status.state != State::Off
    }
    fn generate(&mut self, ask: Ask) -> u32 {
        let Hub { sched, llm, .. } = &mut *self.hub;
        let wall = js_sys::Date::now();
        let job = llm.generate(
            sched,
            wall,
            ml::Ask {
                messages: ask.messages,
                params: ask.params,
                reply: ask.reply,
                lead: ask.lead,
                deadline: wall + ask.budget_ms,
            },
        );
        self.replies.insert(job);
        job
    }
    fn abort(&mut self, job: u32) {
        self.hub.llm.abort(job);
    }
    fn take_replies(&mut self) -> Vec<(u32, Option<Reply>)> {
        // (Only the director's: the device test waits on its own.)
        let (out, others): (Vec<_>, Vec<_>) = std::mem::take(&mut self.hub.llm_out)
            .into_iter()
            .partition(|(job, _)| self.replies.remove(job));
        self.hub.llm_out = others;
        out.into_iter()
            .map(|(job, o)| match o {
                Outcome::Done(r) => (
                    job,
                    Some(Reply {
                        cut: devices::cut_short(&r),
                        non_finite: r.non_finite,
                        text: r.text,
                    }),
                ),
                _ => (job, None),
            })
            .collect()
    }
    fn unload_llm(&mut self) {
        let Hub { sched, llm, .. } = &mut *self.hub;
        llm.unload(sched);
    }
    fn step_down(&mut self) -> bool {
        let Hub { sched, voice, .. } = &mut *self.hub;
        voice.step_down(sched)
    }
    fn pause(&mut self) {
        let Hub { sched, voice, .. } = &mut *self.hub;
        voice.pause(sched);
    }
    fn resume(&mut self) {
        let Hub { sched, voice, .. } = &mut *self.hub;
        voice.resume();
        voice.apply_settings(sched);
    }
    fn busy(&self) -> f64 {
        self.hub.voice.stats(self.now).busy + self.hub.llm.stats(self.now).busy
    }
    fn held(&self) -> bool {
        self.hub.sched.held()
    }
    fn held_since(&self, since: f64) -> bool {
        self.hub.sched.held_since(since)
    }
    fn testing(&self) -> bool {
        self.testing
    }
}

/// The sound, the mouths, the subtitles and the toasts.
struct Show<'a> {
    life: Option<&'a mut Life>,
    camera: &'a PlayCamera,
    css: (f64, f64),
    now: f64,
    said: &'a mut VecDeque<(f64, String, f64)>,
    fresh: &'a mut Vec<(f64, String, f64)>,
    toasts: Vec<String>,
}

impl Out for Show<'_> {
    fn play(&mut self, samples: Vec<f32>, place: Place) -> Option<u32> {
        sound::with(|h| h.clip_play(samples, place)).flatten()
    }
    fn set_place(&mut self, clip: u32, place: Place) {
        sound::with(|h| h.clip_place(clip, place));
    }
    fn started(&self, clip: u32) -> Option<f64> {
        let ahead = sound::with(|h| h.clip_heard_in(clip)).flatten()?;
        Some(self.now / 1000.0 + ahead)
    }
    fn stop(&mut self, clip: u32) {
        sound::with(|h| h.clip_stop(clip));
    }
    fn take_ended(&mut self) -> Vec<u32> {
        sound::with(|h| h.clips_ended()).unwrap_or_default()
    }
    fn place_for(&self, row: usize, x: f64, z: f64) -> Place {
        // Left to right by where they are on screen (a voice is not quieter for the camera's distance).
        let pan = self
            .life
            .as_ref()
            .and_then(|l| l.head(row))
            .and_then(|h| {
                self.camera
                    .camera
                    .project(h[0], h[1], h[2], self.css.0, self.css.1)
            })
            .map_or(0.0, |p| {
                ((p[0] / self.css.0.max(1.0)) * 2.0 - 1.0).clamp(-1.0, 1.0) * 0.7
            });
        let pan = if pan.is_finite() { pan } else { 0.0 };
        if !x.is_finite() || !z.is_finite() {
            return Place {
                pan,
                ..Place::default()
            };
        }
        sound::with(|h| h.voice_place(pan, x, z)).unwrap_or(Place {
            pan,
            ..Place::default()
        })
    }
    fn set_speech(&mut self, row: usize, track: Option<&VisemeTrack>, start: f64) {
        if let Some(l) = self.life.as_mut() {
            l.set_speech(row, track.cloned(), start);
        }
    }
    fn subtitle(&mut self, id: f64, text: &str, ms: f64) {
        self.said.retain(|s| s.0 != id);
        self.said.push_back((id, text.to_string(), self.now + ms));
        self.fresh.push((id, text.to_string(), ms));
    }
    fn toast(&mut self, text: &str, _ms: f64) {
        self.toasts.push(text.to_string());
    }
}

/// The game's state as the moment's words read it.
struct Told<'a> {
    game: &'a client_game::state::Game,
    world: Option<&'a World>,
    content: &'a Content,
}

impl TalkWorld for Told<'_> {
    fn roster(&self) -> &[SimInfo] {
        &self.game.people.roster
    }
    fn everyone(&self) -> &[SimInfo] {
        &self.game.people.everyone
    }
    fn sim(&self, id: f64) -> Option<&SimView> {
        self.game
            .people
            .sims
            .iter()
            .find(|s| s.id == id)
            .map(|s| &**s)
    }
    fn households(&self) -> &[HouseholdInfo] {
        &self.game.people.households
    }
    fn relationship(&self, a: f64, b: f64) -> Option<&RelationshipView> {
        self.game
            .people
            .relationships
            .iter()
            .find(|r| r.a == a && r.b == b)
            .map(|r| &**r)
    }
    fn room(&self, id: f64) -> Option<&RoomView> {
        self.game
            .place
            .rooms
            .iter()
            .find(|r| r.id == id)
            .map(|r| &**r)
    }
    fn objects(&self) -> &[Rc<ObjectPlacement>] {
        &self.game.place.objects
    }
    fn weekday(&self) -> f64 {
        self.game.clock.weekday
    }
    fn minute(&self) -> f64 {
        self.game.clock.minute
    }
    fn room_at(&self, x: f64, z: f64) -> Option<f64> {
        let w = self.world?;
        if x < 0.0 || z < 0.0 {
            return None;
        }
        let i = z.floor() * w.width + x.floor();
        w.rooms.get(i as usize).map(|r| f64::from(*r))
    }
    fn public_place(&self, plot: f64) -> Option<String> {
        let lots = client_logic::place::Lots {
            plots: &self.game.place.plots,
            flats: Some(&self.game.place.flats),
        };
        client_logic::place::plot_info(&lots, Some(plot))
            .filter(|p| p.public)
            .map(|p| p.name)
    }
    fn goal_text(&self, g: &GoalView) -> String {
        client_ui::screens::planner::goal_text(
            self.content,
            &g.def,
            g.target,
            g.skill.as_deref(),
            g.category.as_deref(),
            g.object.as_deref(),
        )
    }
    fn goal_text_of(&self, goal: f64) -> String {
        let def = (goal >= 0.0)
            .then(|| self.content.goals.get(goal as usize))
            .flatten()
            .map_or("", |g| g.id.as_str());
        client_ui::screens::planner::goal_text(self.content, def, f64::NAN, None, None, None)
    }
    fn friend_label(&self, friendship: f64, back: f64) -> &'static str {
        client_logic::format::friend_label(friendship, back)
    }
}

impl Moments for Told<'_> {
    fn moment(&self, text: &TalkText, req: &LineRequest, f: &Frame) -> Option<Moment> {
        gather_moment(text, self.content, self, req, f)
    }
}

// ---- Settings > Voices: the model's state, a sample, the speed test (`SettingsPanel.svelte`, `voice/service`) ----

/// The speed test's result as kept (`littlelives.voiceBench`, `BenchResult`).
#[derive(Clone, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Bench {
    rtf: f64,
    line_ms: f64,
    worst_frame_ms: f64,
    cores: f64,
    model: String,
    device: String,
    date: String,
}

const BENCH_KEY: &str = "littlelives.voiceBench";
const BENCH_LINES: [&str; 3] = [
    "Hello there!",
    "I'm so hungry, I could eat a whole pizza by myself.",
    "What a lovely garden. I should water the roses before it gets dark.",
];

#[derive(Default)]
struct Tryout {
    sampling: bool,
    samples: u32,
    /// The speed test running: the frames' gaps meanwhile (the last frame's time, the worst gap, ms).
    testing: Option<(f64, f64)>,
    /// The kept result, read once (None inside: none valid for this model and computer); a new one to store.
    bench: Option<Option<Bench>>,
    store: bool,
}

thread_local! {
    static TRYOUT: RefCell<Tryout> = RefCell::default();
}

fn cores() -> f64 {
    worker::get(
        &worker::get(&js_sys::global(), "navigator"),
        "hardwareConcurrency",
    )
    .as_f64()
    .unwrap_or(0.0)
}

async fn sleep(ms: f64) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let global = js_sys::global();
        let set: js_sys::Function = worker::get(&global, "setTimeout").unchecked_into();
        let _ = set.call2(&global, &resolve, &ms.into());
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// What Settings > Voices shows (`voiceStatus`): the services' if made, else not loaded. Called each frame while
/// the page is open or the speed test runs: the test's frames are these; its result is kept in `local`.
pub fn tryout(
    local: &mut client_web::storage::Local,
    now: f64,
) -> client_ui::screens::shell::VoiceTry {
    use client_ui::screens::shell::{VoiceBench, VoiceState, VoiceTry};
    let status = HUB.with(|h| h.borrow().as_ref().map(|h| h.borrow().voice.status.clone()));
    TRYOUT.with(|t| {
        let mut t = t.borrow_mut();
        if let Some((last, worst)) = &mut t.testing {
            *worst = worst.max(now - *last);
            *last = now;
        }
        let kept = || -> Option<Bench> {
            let b: Bench = serde_json::from_str(local.get(BENCH_KEY)?).ok()?;
            (b.model == ml::VOICE_MODEL_ID && b.cores == cores()).then_some(b)
        };
        let bench = t.bench.get_or_insert_with(kept).clone();
        if std::mem::take(&mut t.store)
            && let Some(text) = bench.as_ref().and_then(|b| serde_json::to_string(b).ok())
        {
            local.set(BENCH_KEY, text);
        }
        let mut v = VoiceTry {
            bench: bench.map(|b| VoiceBench {
                on_cpu: b.device == "cpu",
                line_ms: b.line_ms,
                rtf: b.rtf,
                worst_frame_ms: b.worst_frame_ms,
            }),
            sampling: t.sampling,
            testing: t.testing.is_some(),
            download_mb: ml::voice_files("")
                .iter()
                .map(|f| f.size as f64)
                .sum::<f64>()
                / 1e6,
            ..VoiceTry::default()
        };
        if let Some(s) = status {
            v.state = match s.state {
                State::Loading => VoiceState::Loading,
                State::Ready => VoiceState::Ready,
                State::Error => VoiceState::Error,
                _ => VoiceState::Off,
            };
            v.on_cpu = s.device == Some(Device::Cpu);
            v.progress = s.progress as f32;
            v.error = s.error;
        }
        v
    })
}

/// The voice's and the model's workers as `__threads()` and debug reports show them (`voiceThreadStats`,
/// `llmStats`); null each before the services are made.
pub fn thread_stats(now: f64) -> (serde_json::Value, serde_json::Value) {
    HUB.with(|h| {
        let Some(hub) = h.borrow().clone() else {
            return (serde_json::Value::Null, serde_json::Value::Null);
        };
        let hub = hub.borrow();
        let (v, l) = (hub.voice.stats(now), hub.llm.stats(now));
        (
            serde_json::json!({ "state": format!("{:?}", hub.voice.status.state), "device": hub.voice.status.device.map(|d| d.as_str()),
                "busy": v.busy, "lines": v.lines, "queued": v.queued, "lastMs": v.last_ms, "avgMs": v.avg_ms, "rtf": v.rtf,
                "loadMs": v.load_ms, "cachedClips": v.cached_clips, "cacheBytes": v.cache_bytes }),
            serde_json::json!({ "state": format!("{:?}", hub.llm.status.state), "busy": l.busy, "replies": l.replies,
                "skipped": l.skipped, "queued": l.queued, "loadMs": l.load_ms, "lastTokPerS": l.last_tok_per_s,
                "avgTokPerS": l.avg_tok_per_s }),
        )
    })
}

/// The services (made with `s` if there are none yet), once they are.
pub(crate) async fn hub_for(s: &Settings, wake: Rc<dyn Fn()>) -> Option<HubRef> {
    make_hub(voice_settings(s), wake);
    for _ in 0..600 {
        if let Some(h) = HUB.with(|h| h.borrow().clone()) {
            return Some(h);
        }
        sleep(50.0).await;
    }
    None
}

/// "Hear a sample": a woman's line, then a man's, each in a voice of the ten.
pub fn hear_sample(s: &Settings, wake: Rc<dyn Fn()>) {
    let n = TRYOUT.with(|t| {
        let mut t = t.borrow_mut();
        (!std::mem::replace(&mut t.sampling, true)).then(|| {
            t.samples += 1;
            t.samples
        })
    });
    let Some(n) = n else { return };
    let s = s.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let male = n % 2 == 0;
        let text = if male {
            "Hey! I'm one of your residents. Is this what I sound like?"
        } else {
            "Hi! I'm one of your residents. This is how I sound."
        };
        let voice = client_base::voices::voice_for(
            f64::from(n),
            Some(if male { "male" } else { "female" }),
            None,
            None,
        );
        if let Some(hub) = hub_for(&s, wake.clone()).await {
            match client_ml::service::web::synthesize_on(&hub, text, &ml_voice(&voice)).await {
                Ok(clip) => {
                    sound::with(|h| h.clip_play(clip.samples, Place::default()));
                }
                Err(e) => web_sys::console::warn_1(&format!("[voices] the sample: {e}").into()),
            }
        }
        TRYOUT.with(|t| t.borrow_mut().sampling = false);
        wake();
    });
}

/// Creation's "Hear": `text` in `voice` (U-07F; `speak` then `playClip`). Whether a sample is being made, and the voice's
/// state as its note says it (`loading`, `ready`, `error`, else not loaded), its progress and error.
pub fn say(s: &Settings, text: String, voice: VoiceParams, wake: Rc<dyn Fn()>) {
    if TRYOUT.with(|t| std::mem::replace(&mut t.borrow_mut().sampling, true)) {
        return;
    }
    let s = s.clone();
    wasm_bindgen_futures::spawn_local(async move {
        if let Some(hub) = hub_for(&s, wake.clone()).await {
            match client_ml::service::web::synthesize_on(&hub, &text, &ml_voice(&voice)).await {
                Ok(clip) => {
                    sound::with(|h| h.clip_play(clip.samples, Place::default()));
                }
                Err(e) => web_sys::console::warn_1(&format!("[voices] the sample: {e}").into()),
            }
        }
        TRYOUT.with(|t| t.borrow_mut().sampling = false);
        wake();
    });
}

/// Whether `say` is making a sample, and the voice's state (`loading`, `ready`, `error` or empty), progress, error.
pub fn saying() -> (bool, &'static str, f64, String) {
    let status = HUB.with(|h| h.borrow().as_ref().map(|h| h.borrow().voice.status.clone()));
    let sampling = TRYOUT.with(|t| t.borrow().sampling);
    match status {
        Some(st) => (
            sampling,
            match st.state {
                State::Loading => "loading",
                State::Ready => "ready",
                State::Error => "error",
                _ => "",
            },
            st.progress,
            st.error,
        ),
        None => (sampling, "", 0.0, String::new()),
    }
}

/// The voice's download in MB (`DOWNLOAD_MB`).
pub fn download_mb() -> f64 {
    ml::voice_files("")
        .iter()
        .map(|f| f.size as f64)
        .sum::<f64>()
        / 1e6
}

/// "Speed test" (`runBenchmark`): three typical lines made while the frames go on; how fast, and the worst frame.
pub fn speed_test(s: &Settings, wake: Rc<dyn Fn()>) {
    if TRYOUT.with(|t| t.borrow().testing.is_some()) {
        return;
    }
    TRYOUT.with(|t| t.borrow_mut().testing = Some((f64::NAN, 0.0)));
    let s = s.clone();
    wasm_bindgen_futures::spawn_local(async move {
        let result = async {
            let hub = hub_for(&s, wake.clone()).await.ok_or("no services")?;
            // The voice the speed test uses: one of the bundled men's (Arlo), as he is.
            let v = ml::VoiceParams {
                style: "M1".into(),
                pitch: 1.0,
                depth: 1.0,
                speed: 1.0,
            };
            // (A warm-up: the graphics card sets up its kernels.)
            client_ml::service::web::synthesize_on(&hub, "Ready.", &v).await?;
            // (The frames are watched from here.)
            TRYOUT.with(|t| t.borrow_mut().testing = Some((worker::now(), 0.0)));
            let mut runs = Vec::new();
            for line in BENCH_LINES {
                let start = worker::now();
                let clip = client_ml::service::web::synthesize_on(&hub, line, &v).await?;
                let ms = worker::now() - start;
                runs.push((
                    ms,
                    ms / 1000.0 / (clip.samples.len() as f64 / ml::SAMPLE_RATE),
                ));
            }
            let median = |k: fn(&(f64, f64)) -> f64| {
                let mut xs: Vec<f64> = runs.iter().map(k).collect();
                xs.sort_by(f64::total_cmp);
                xs[xs.len() / 2]
            };
            let device = hub.borrow().voice.status.device;
            Ok::<Bench, String>(Bench {
                rtf: median(|r| r.1),
                line_ms: median(|r| r.0),
                worst_frame_ms: TRYOUT.with(|t| t.borrow().testing.map_or(0.0, |t| t.1)),
                cores: cores(),
                model: ml::VOICE_MODEL_ID.into(),
                device: if device == Some(Device::Cpu) {
                    "cpu"
                } else {
                    "gpu"
                }
                .into(),
                date: js_sys::Date::new_0().to_iso_string().into(),
            })
        }
        .await;
        TRYOUT.with(|t| {
            let mut t = t.borrow_mut();
            t.testing = None;
            match result {
                Ok(b) => {
                    t.bench = Some(Some(b));
                    t.store = true;
                }
                Err(e) => web_sys::console::warn_1(&format!("[voices] the speed test: {e}").into()),
            }
        });
        wake();
    });
}
