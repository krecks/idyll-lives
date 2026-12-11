//! The client's sound: the directors (`client_audio`) over the mixer in the audio worklet. The shell makes the
//! `AudioContext` and the mixer's node and sends the ring and the stage (`ToClient::Sound`); from then on records go
//! into the ring from here, the client worker, and the sounds are made in a job worker of their own (`job_main`'s
//! "sound" job), uploaded through the stage as they come.
//!
//! One hub for the thread (`HUB`), as the lot view, the session's effects and the hooks all reach it: `connect` makes
//! it, `tick` runs each frame, `blip` plays an interface sound, `world` and `frame` give the world's sound what the
//! lot shows and the snapshot says.

use client_audio::commands::{Mixer, Place, Port};
use client_audio::feed::{Frame, Game, View, WorldView};
use client_audio::lifecycle::{Ctx, Lifecycle};
use client_audio::made::{Maker, Want, from_bytes};
use client_audio::sfx::Sfx;
use client_audio::soundtrack::{Mood, Soundtrack};
use client_audio::voices::player::Clips;
use client_audio::wire::Record;
use client_audio::world::WorldSound;
use client_base::content_index::Content;
use client_base::render_types::ViewRect;
use client_base::settings::Settings;
use client_base::snapshot_layout::SnapshotLayout;
use client_web::audio::{
    CTX, CTX_CLOSED, CTX_INTERRUPTED, CTX_RUNNING, CTX_SUSPENDED, Ring, Stage,
};
use client_web::events::Input;
use client_web::jobs::Jobs;
use client_web::worker;
use js_sys::SharedArrayBuffer;
use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use wasm_bindgen::{JsCast, JsValue};

/// The producer's ends in this thread.
pub struct WebPort {
    ring: Ring,
    stage: Stage,
    rate: f32,
}

impl Port for WebPort {
    fn push(&mut self, records: &[Record]) -> usize {
        self.ring.push(records)
    }

    fn put(&mut self, at: usize, channels: &[&[f32]]) {
        self.stage.put_at(at, channels);
    }

    fn stats(&self) -> [i32; 64] {
        self.ring.stats()
    }

    fn rate(&self) -> f32 {
        self.rate
    }

    fn latency(&self) -> f64 {
        self.ring.latency()
    }
}

type Done = Rc<RefCell<Vec<(Want, Option<Vec<Vec<f32>>>)>>>;

/// Makes the sounds in a job worker: each ask is a "sound" job (the rate, then the key), its answer the samples.
pub struct JobMaker {
    jobs: Jobs,
    done: Done,
    wake: Rc<dyn Fn()>,
}

impl Maker for JobMaker {
    fn ask(&mut self, want: &Want, rate: f32) {
        let mut input = rate.to_le_bytes().to_vec();
        input.extend(want.key().as_bytes());
        let answer = self.jobs.ask("sound", input, None);
        let (done, want, wake) = (self.done.clone(), want.clone(), self.wake.clone());
        wasm_bindgen_futures::spawn_local(async move {
            let made = answer.await.ok().and_then(|bytes| from_bytes(&bytes));
            done.borrow_mut().push((want, made));
            wake();
        });
    }

    fn done(&mut self) -> Vec<(Want, Option<Vec<Vec<f32>>>)> {
        std::mem::take(&mut *self.done.borrow_mut())
    }
}

pub struct Hub {
    pub mixer: Mixer<WebPort, JobMaker>,
    /// The context as the shell has it, for its volumes and `running`: the shell's own is what acts.
    life: Lifecycle,
    world: Option<WorldSound>,
    sfx: Sfx,
    soundtrack: Soundtrack,
    clips: Clips,
    /// The wind's noise, for the gust the leaves are heard by.
    gust: Vec<u8>,
    seed: u32,
    /// When the world's sound was last given a frame (the shared clock, ms).
    frame_at: f64,
    /// When `tick` last ran (the shared clock, ms): the soundtrack plays in menus, where the world gets no frames.
    tick_at: f64,
    /// The thread's time in `tick` and in the world's `frame` (ms): a running mean and the most.
    spent: [[f64; 2]; 2],
    /// The loading screen (its start, ms) whose first sounds were all in: kept, as a game started later may want
    /// them made again (the mixer frees sounds to make room).
    warmed: Option<f64>,
    /// The sounds a game wants first (`warm`), written once.
    first: Vec<Want>,
}

thread_local! {
    static HUB: RefCell<Option<Hub>> = const { RefCell::new(None) };
}

/// Runs `f` on the hub, if there is one (before the shell's first gesture there is none: nothing sounds).
pub fn with<T>(f: impl FnOnce(&mut Hub) -> T) -> Option<T> {
    HUB.with(|h| h.borrow_mut().as_mut().map(f))
}

/// The shell's context is up: the hub made over its ring and stage. `files`: the site's (the job worker's script).
pub fn connect(
    ring: &JsValue,
    stage: &JsValue,
    rate: f64,
    files: &js_sys::Object,
    wake: Rc<dyn Fn()>,
) {
    let (Ok(ring), Ok(stage)) = (
        ring.clone().dyn_into::<SharedArrayBuffer>(),
        stage.clone().dyn_into::<SharedArrayBuffer>(),
    ) else {
        return;
    };
    let Some(script) = worker::get(files, "job-worker.js").as_string() else {
        return;
    };
    let port = WebPort {
        ring: Ring::on(&ring),
        stage: Stage::on(&stage),
        rate: rate as f32,
    };
    let maker = JobMaker {
        jobs: Jobs::web(&script, None, client_web::jobs::IDLE_MS),
        done: Rc::default(),
        wake,
    };
    let seed = (js_sys::Math::random() * f64::from(u32::MAX)) as u32;
    let hub = Hub {
        mixer: Mixer::new(port, maker),
        life: Lifecycle::new(false),
        world: None,
        sfx: Sfx::default(),
        soundtrack: Soundtrack::default(),
        clips: Clips::default(),
        gust: client_scene::nature::grass::gust_noise(),
        seed,
        frame_at: worker::now(),
        tick_at: worker::now(),
        spent: [[0.0; 2]; 2],
        warmed: None,
        first: client_audio::world::FIRST
            .iter()
            .chain(&client_audio::world::AHEAD)
            .map(|k| Want::sound(k))
            .chain(
                client_media::audio_kinds::ROOMS
                    .iter()
                    .map(|r| Want::room(r.0)),
            )
            .collect(),
    };
    HUB.with(|h| *h.borrow_mut() = Some(hub));
    // (Frames stop with the picture; this does not.)
    let every = wasm_bindgen::closure::Closure::<dyn Fn()>::new(|| {
        with(Hub::hush);
    });
    let global = js_sys::global();
    if let Ok(set) = js_sys::Reflect::get(&global, &"setInterval".into())
        && let Some(set) = set.dyn_ref::<js_sys::Function>()
    {
        let _ = set.call2(&global, every.as_ref(), &1000.into());
    }
    every.forget();
}

/// Focus and visibility (`Input`), as the shell's page has them: the volumes' fade while another window has focus,
/// and clips ending as the tab is hidden.
pub fn input(event: &Input) {
    with(|h| match event {
        Input::Focus(on) => h.life.focus(!*on),
        Input::Visible(on) => {
            h.life.visibility(!*on);
            if !*on {
                h.clips.stop_all(&mut h.mixer);
            }
        }
        _ => {}
    });
}

fn ctx_of(word: i32) -> Ctx {
    match word {
        CTX_SUSPENDED => Ctx::Suspended,
        CTX_RUNNING => Ctx::Running,
        CTX_INTERRUPTED => Ctx::Interrupted,
        CTX_CLOSED => Ctx::Closed,
        _ => Ctx::None,
    }
}

impl Hub {
    /// Each frame: the context's state as the shell wrote it, the volumes, what was made taken in, the records
    /// written, the clips that ran out.
    pub fn tick(&mut self, settings: &Settings, mood: Mood) {
        let began = worker::now();
        self.tick_at = began;
        let ctx = ctx_of(self.mixer.port.ring.word(CTX));
        self.life.state(ctx);
        self.life.drain();
        client_audio::lifecycle::apply(&mut self.life, &mut self.mixer, settings);
        let diegetic = self.world.as_ref().is_some_and(WorldSound::music_playing);
        self.soundtrack.update(
            &mut self.mixer,
            self.life.running(),
            settings,
            mood,
            diegetic,
        );
        // Under the soundtrack (Build mode's, the menus') the rain and the wind are kept down.
        if let Some(w) = self.world.as_mut() {
            w.under_music(self.soundtrack.heard());
        }
        self.mixer.pump();
        self.clips.tick(&mut self.mixer);
        self.took(0, worker::now() - began);
    }

    fn took(&mut self, which: usize, ms: f64) {
        let s = &mut self.spent[which];
        s[0] += (ms - s[0]) * 0.02;
        s[1] = s[1].max(ms);
    }

    /// The sounds a game wants first, asked for (each once): the lot's loops and door sounds
    /// (`client_audio::world::FIRST`, `AHEAD`) and the rooms' echoes; once they are in, Build mode's next music
    /// (`Soundtrack::ahead`), not waited for: the job worker makes them in that order, one at a time. Whether the
    /// first are all in: the loading screen started at `since` waits for them (`ShellUi`). With the game's sound off,
    /// or no sound yet, nothing is waited for.
    pub fn warm(&mut self, settings: &Settings, since: f64) -> bool {
        if self.warmed == Some(since)
            || !self.life.running()
            || !settings.world_sound
            || settings.world_volume <= 0.0
        {
            return true;
        }
        // (Every one asked for, not only up to the first missing.)
        let mut all = true;
        for w in &self.first {
            all &= self.mixer.sound(w).is_some();
        }
        if all {
            for w in self.soundtrack.ahead(settings) {
                self.mixer.sound(&w);
            }
            self.warmed = Some(since);
        }
        all
    }

    /// An interface sound (`Effect::Sound`), `now` ms on the frames' clock.
    pub fn blip(&mut self, name: &str, now: f64, settings: &Settings) {
        let running = self.life.running();
        self.sfx.play(&mut self.mixer, running, settings, name, now);
    }

    /// The world's structure changed (a world from the simulation), with the lot in view.
    pub fn set_world(&mut self, content: &Rc<Content>, world: &WorldView, view: Option<ViewRect>) {
        let seed = self.seed;
        self.world
            .get_or_insert_with(|| WorldSound::new(content.clone(), seed))
            .set_world(world, view);
    }

    /// The curtains drawn shut now.
    pub fn curtains(&mut self, shut: &HashSet<i32>) {
        if let Some(w) = &mut self.world {
            w.curtains(shut);
        }
    }

    /// The world's sound for a frame: the loops, the events, the cars, the birds, the feet.
    pub fn frame(
        &mut self,
        settings: &Settings,
        snap: &[f32],
        layout: &SnapshotLayout,
        now: f64,
        game: Game,
        view: &mut dyn View,
    ) {
        let running = self.life.running();
        let began = worker::now();
        self.frame_at = began;
        let Some(world) = &mut self.world else { return };
        let frame = Frame {
            curr: snap,
            layout,
            now,
        };
        world.update(&mut self.mixer, running, settings, frame, game, view);
        self.took(1, worker::now() - began);
    }

    /// Asked every second: if no frame has come for a while (the picture stopped), everything fades out.
    pub fn hush(&mut self) {
        let (running, idle) = (self.life.running(), worker::now() - self.frame_at);
        if let Some(w) = &mut self.world {
            w.hush(&mut self.mixer, idle, running);
        }
        if worker::now() - self.tick_at >= client_audio::world::STALE_MS && running {
            self.soundtrack.hush(&mut self.mixer);
        }
        self.mixer.pump();
    }

    /// A voice clip (24 kHz) at `place` (the voices' director): its handle, None while sound cannot play.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn clip_play(&mut self, samples: Vec<f32>, place: Place) -> Option<u32> {
        let running = self.life.running();
        let rate = client_audio::voices::player::SAMPLE_RATE;
        self.clips
            .play(&mut self.mixer, running, samples, rate, place)
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn clip_place(&mut self, id: u32, place: Place) {
        self.clips.set_place(&mut self.mixer, id, place);
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn clip_stop(&mut self, id: u32) {
        self.clips.stop(&mut self.mixer, id);
    }

    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn clips_ended(&mut self) -> Vec<u32> {
        self.clips.take_ended()
    }

    /// How long until the clip's first sample is heard (s; below 0: since), once it started.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn clip_heard_in(&self, id: u32) -> Option<f64> {
        Some(self.clips.heard_at(id)? - self.mixer.now())
    }

    /// Where a voice at tile point (`x`, `z`) is heard from at `pan`: the room's reverb, a wall's muffling.
    #[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))] // (The voices' call, which a native build has not.)
    pub fn voice_place(&self, pan: f64, x: f64, z: f64) -> Place {
        self.world.as_ref().map_or(
            Place {
                pan,
                ..Place::default()
            },
            |w| client_audio::world::place_at(&w.acoustics, pan, x, z),
        )
    }

    /// The gust over the ground at (x, z) at `now` ms (as the grass shader reads it).
    pub fn gust(&self, now: f64, x: f64, z: f64) -> f64 {
        client_scene::nature::grass::gust_at(&self.gust, now / 1000.0, x, z)
    }

    #[cfg(feature = "bench")]
    pub fn world(&self) -> Option<&WorldSound> {
        self.world.as_ref()
    }

    /// `__osw.mix()`'s answer.
    #[cfg(feature = "bench")]
    pub fn mix_json(&self, settings: &Settings) -> serde_json::Value {
        client_audio::hooks::mix(&self.mixer, self.life.running(), settings)
    }

    /// Counts for `__gameStats().sound`: what the producer has done.
    #[cfg(feature = "bench")]
    pub fn stats(&self) -> serde_json::Value {
        let (buffers, floats) = self.mixer.kept();
        serde_json::json!({
            "running": self.life.running(),
            "rooms": self.mixer.rooms_ready(),
            "records": self.mixer.written,
            "queued": self.mixer.queued(),
            "stalled": self.mixer.stalled,
            "uploads": self.mixer.uploads,
            "evicted": self.mixer.evicted,
            "buffers": buffers,
            "floats": floats,
            "blips": self.sfx.played,
            "errors": self.mixer.stat(client_audio::commands::S_ERRORS),
            "frames": self.mixer.frames(),
            "playing": self.mixer.stat(2),
            "peak": f64::from(self.mixer.stat(11)) / 1e6,
            "spentMean": f64::from(self.mixer.stat(7)) / 10.0,
            "spentMax": f64::from(self.mixer.stat(6)) / 10.0,
            "over": self.mixer.stat(9),
            "timed": self.mixer.stat(8),
            "tickMs": { "mean": self.spent[0][0], "most": self.spent[0][1] },
            "frameMs": { "mean": self.spent[1][0], "most": self.spent[1][1] },
            "master": self.life.master(),
            "away": self.life.away(),
            "ctx": format!("{:?}", self.life.ctx()),
        })
    }
}

/// Whether the shell's audio is there (a hub is made once the context and the node are).
pub fn ready() -> bool {
    HUB.with(|h| h.borrow().is_some())
}
