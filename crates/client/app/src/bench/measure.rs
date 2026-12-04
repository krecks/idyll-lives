//! A `?bench=<scene>` page's measurement (`web/src/debug/bench.ts` `measure`): the scene's state fetched, `warmup`
//! seconds of the camera path, `__benchReady`, then `secs` seconds measured and the result as `__benchResult`, in
//! the shape `tools/bench/render.mjs` reads. Every time is the client thread's: the intervals between its frame
//! callbacks, its frame's work (its own part and the renderer's), the GPU's per frame (timestamps).

use super::{Bench, report};
use client_logic::bench_flags::{BenchCamera, BenchRes};
use client_render::frame::Renderer;
use client_web::worker;
use serde_json::{Value, json};

enum Phase {
    /// The scene's state being fetched.
    Scene,
    Warm {
        until: f64,
    },
    Measured {
        from: f64,
        until: f64,
    },
}

thread_local! {
    static MEASURING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// A `?bench=` page's measured stretch is running: what only the tools read (the page's title) waits, as it costs the
/// frame a player's build does not pay.
pub fn measuring() -> bool {
    MEASURING.get()
}

pub struct Measure {
    started_at: String,
    phase: Phase,
    error: Option<String>,
    intervals: Vec<f64>,
    cpu_frame: Vec<f64>,
    cpu_update: Vec<f64>,
    cpu_render: Vec<f64>,
    /// Every measured callback's client frame, drawn or held: its time a second is the client thread's work.
    cpu_callback: Vec<f64>,
    /// The paused still view (`cam=mirror-still`): measured as a player gets it, the client asking for the frames
    /// it wants and no others (none while its picture holds); the measurement's end wakes it by a timer.
    still: bool,
    gpu: Vec<f64>,
    gpu_seen: usize,
    draws: f64,
    /// Draw commands into the sun's map; its redraws (with the still casters' picture, of what moves only) and why
    /// the picture was drawn again (`policy::sun::Still`'s order).
    shadow: f64,
    sun: (u32, u32),
    sun_why: [u32; 8],
    callbacks: u32,
    last: Option<f64>,
    slow: Vec<Value>,
    long_from: usize,
}

impl Drop for Measure {
    fn drop(&mut self) {
        MEASURING.set(false);
    }
}

impl Measure {
    pub fn new() -> Measure {
        Measure {
            started_at: String::from(js_sys::Date::new_0().to_iso_string()),
            phase: Phase::Scene,
            error: None,
            intervals: Vec::new(),
            cpu_frame: Vec::new(),
            cpu_update: Vec::new(),
            cpu_render: Vec::new(),
            cpu_callback: Vec::new(),
            still: false,
            gpu: Vec::new(),
            gpu_seen: 0,
            draws: 0.0,
            shadow: 0.0,
            sun: (0, 0),
            sun_why: [0; 8],
            callbacks: 0,
            last: None,
            slow: Vec::new(),
            long_from: 0,
        }
    }

    /// Whether the measurement wants every refresh (not the paused still view's measured stretch).
    pub fn wants_frames(&self) -> bool {
        !(self.still && matches!(self.phase, Phase::Measured { .. }))
    }

    /// The scene's state came (or not). (Nothing starts it yet: the game layer is G-01's; the scene drawn is the
    /// client's M0 frame.)
    pub fn scene(&mut self, state: Result<f64, String>) {
        match state {
            Ok(_) => self.phase = Phase::Warm { until: f64::NAN },
            Err(why) => self.error = Some(format!("Benchmark scene not found: {why}")),
        }
    }

    /// Before the renderer's frame (one call a frame callback). Whether the measurement is over.
    pub fn before(&mut self, bench: &mut Bench, renderer: &mut Renderer, now: f64) -> bool {
        let at = worker::now();
        if let Some(why) = self.error.take() {
            bench.mirror(
                "__benchResult",
                &self.result(bench, renderer, Some(why), 0.0),
            );
            return true;
        }
        let f = &bench.flags;
        // The camera path moves (it is held frozen and held, `diag=freeze` with `hold`, and in the paused still view:
        // nothing then marks the scene changed, so the client holds its picture as in play).
        let moving = !(bench.frozen && f.hold) && f.cam != BenchCamera::MirrorStill;
        match self.phase {
            Phase::Scene => return false,
            // (The warm-up counts from the scene's first drawn frame: until the lot is built only the canvas is
            // cleared, and without vsync those frames come thousands a second.)
            Phase::Warm { until } if until.is_nan() => {
                if renderer.stats.last.draws > 0 {
                    self.phase = Phase::Warm {
                        until: at + f.warmup * 1000.0,
                    };
                }
            }
            Phase::Warm { until } if at >= until => {
                bench.mirror("__benchReady", &json!(true));
                self.long_from = bench.long_tasks.len();
                renderer.timing.restart();
                self.phase = Phase::Measured {
                    from: at,
                    until: at + f.secs * 1000.0,
                };
                self.still = f.cam == BenchCamera::MirrorStill;
                MEASURING.set(true);
                if let (true, Some(direct)) = (self.still, bench.direct.clone()) {
                    wake_after(f.secs * 1000.0, direct);
                }
            }
            Phase::Measured { from, until } => {
                self.callbacks += 1;
                if let Some(last) = self.last {
                    self.intervals.push(now - last);
                    if now - last > 33.4 {
                        self.slow.push(
                            json!({ "at": ((now - from) / 1000.0 * 1000.0).round() / 1000.0,
                            "ms": (now - last).round(), "building": "" }),
                        );
                    }
                }
                self.last = Some(now);
                if at >= until {
                    let secs = (at - from) / 1000.0;
                    bench.mirror("__benchResult", &self.result(bench, renderer, None, secs));
                    if bench.flags.gpu {
                        renderer.measure_gpu(false);
                    }
                    return true;
                }
            }
            Phase::Warm { .. } => {}
        }
        if moving {
            let from = match self.phase {
                Phase::Measured { from, .. } => from,
                _ => 0.0,
            };
            bench.view["at"] = json!(bench.flags.at + (at - from) / 1000.0);
            // (Not while the lot is still being built: its first frame marks the scene itself, and clears drawn as
            // fast as they come starve the loading without vsync.)
            if !matches!(self.phase, Phase::Warm { until } if until.is_nan()) {
                renderer.gate.scene_changed();
            }
        }
        false
    }

    /// After the renderer's frame: a drawn frame's times and counts while measured.
    pub fn after(&mut self, renderer: &Renderer, start: f64, updated: f64, end: f64, drew: bool) {
        if !matches!(self.phase, Phase::Measured { .. }) {
            return;
        }
        self.cpu_callback.push(end - start);
        if !drew {
            return;
        }
        self.cpu_frame.push(end - start);
        self.cpu_update.push(updated - start);
        self.cpu_render.push(end - updated);
        let last = &renderer.stats.last;
        self.draws += f64::from(last.draws);
        self.shadow += f64::from(last.shadow_draws);
        match last.sun {
            0 => {}
            1 => self.sun.1 += 1,
            why => {
                self.sun.0 += 1;
                self.sun_why[usize::from(why - 2)] += 1;
            }
        }
        // A new whole-frame GPU time (they arrive a few frames late).
        if let Some((n, ms)) = renderer.timing.latest()
            && n != self.gpu_seen
        {
            self.gpu_seen = n;
            self.gpu.push(ms);
        }
    }

    /// `BenchResult`; `error`: the run failed.
    fn result(
        &self,
        bench: &Bench,
        renderer: &Renderer,
        error: Option<String>,
        secs: f64,
    ) -> Value {
        let f = &bench.flags;
        let frames = self.cpu_frame.len();
        let per = |n: f64| if frames > 0 { n / frames as f64 } else { 0.0 };
        let timed: Vec<f64> = self.gpu.iter().copied().filter(|ms| *ms > 0.0).collect();
        let gpu_frame = report::stats(&timed);
        let overlapped = !timed.is_empty()
            && self.callbacks > 0
            && gpu_frame["avg"].as_f64().unwrap_or(0.0) > secs * 1000.0 / f64::from(self.callbacks);
        let passes = report::passes(renderer);
        let samples: f64 = passes
            .iter()
            .map(|p| p["width"].as_f64().unwrap_or(0.0) * p["height"].as_f64().unwrap_or(0.0))
            .sum();
        let bytes: f64 = passes
            .iter()
            .map(|p| {
                p["width"].as_f64().unwrap_or(0.0)
                    * p["height"].as_f64().unwrap_or(0.0)
                    * (p["colorBytes"].as_f64().unwrap_or(0.0)
                        + p["depthBytes"].as_f64().unwrap_or(0.0))
            })
            .sum();
        let long = &bench.long_tasks[self.long_from.min(bench.long_tasks.len())..];
        let long_ms: Vec<f64> = long.iter().filter_map(|t| t["ms"].as_f64()).collect();
        let (width, height, scale) = renderer.render_size();
        let q = &renderer.quality.settings;
        let sun_why: serde_json::Map<String, Value> = client_render::policy::sun::Still::ALL
            .iter()
            .map(|w| (w.name().to_string(), json!(self.sun_why[*w as usize])))
            .collect();
        let ok = error.is_none();
        let navigator =
            js_sys::Reflect::get(&js_sys::global(), &"navigator".into()).unwrap_or_default();
        let read = |key: &str| js_sys::Reflect::get(&navigator, &key.into()).unwrap_or_default();
        json!({
            "ok": ok,
            "error": error,
            "client": "rs",
            "thread": if worker::on_main() { "main" } else { "worker" },
            "version": env!("CARGO_PKG_VERSION"),
            "scene": f.scene,
            "label": f.label,
            "url": bench.url,
            "flags": {
                "scene": f.scene, "tile": f.tile, "big": f.big, "quality": f.quality.map(|q| format!("{q:?}").to_lowercase()),
                "hour": f.hour, "cam": super::cam_name(f.cam),
                "res": match f.res { BenchRes::Auto => json!("auto"), BenchRes::Res(n) => json!(n) },
                "secs": f.secs, "warmup": f.warmup, "cap": f.cap, "speed": f.speed, "hud": f.hud, "summary": f.summary,
                "gpu": f.gpu, "at": f.at, "hold": f.hold,
                "orbit": { "radius": f.orbit.radius, "beta": f.orbit.beta, "tx": f.orbit.tx, "tz": f.orbit.tz, "town": f.orbit.town },
                "over": bench.view["over"], "walls": bench.view["walls"], "diag": f.diag, "label": f.label,
            },
            "startedAt": self.started_at,
            "machine": {
                "userAgent": read("userAgent").as_string(),
                "devicePixelRatio": bench.pixel_ratio,
                "screen": Value::Null,
                "cores": read("hardwareConcurrency").as_f64().unwrap_or(0.0),
                "adapter": { "name": renderer.gpu.info.name, "backend": format!("{:?}", renderer.gpu.info.backend) },
            },
            "frames": frames,
            "secs": secs,
            // (Frames drawn, not callbacks: a capped or held refresh is not a frame.)
            "fps": if secs > 0.0 { frames as f64 / secs } else { 0.0 },
            "interval": report::stats(&self.intervals),
            "cpu": if frames > 0 { json!({ "frame": report::stats(&self.cpu_frame), "update": report::stats(&self.cpu_update),
                "render": report::stats(&self.cpu_render) }) } else { Value::Null },
            // (The client thread's frames, drawn or held: their work a second and how many.)
            "clientMs": { "perSecond": self.cpu_callback.iter().sum::<f64>() / secs.max(1e-9), "callbacks": self.cpu_callback.len() },
            "drawsPerSecond": self.draws / secs.max(1e-9),
            "gpu": { "frame": gpu_frame, "source": if !timed.is_empty() { "frame" } else if passes.is_empty() { "none" } else { "passes" },
                "overlapped": overlapped, "passes": report::gpu_passes(renderer) },
            // (Draws are the renderer's commands, OD-7; mirror passes and triangle counts come with their packages.)
            "drawCalls": { "total": per(self.draws), "shadow": per(self.shadow), "mirrors": 0 },
            "triangles": { "total": 0, "shadow": 0, "mirrors": 0 },
            "passes": passes,
            "pixelSamples": samples,
            "targetBytes": bytes,
            "residentsMs": renderer.stats.residents_ms,
            "lightingPerSecond": 0,
            "reflectionsPerSecond": 0,
            "sunShadowsPerSecond": { "whole": f64::from(self.sun.0) / secs.max(1e-9), "moving": f64::from(self.sun.1) / secs.max(1e-9) },
            "sunShadowWhy": { "why": sun_why, "by": {} },
            "longTasks": { "count": long.len(), "maxMs": long_ms.iter().copied().fold(0.0, f64::max), "totalMs": long_ms.iter().sum::<f64>() },
            "over33": self.intervals.iter().filter(|ms| **ms > 33.4).count(),
            "slow": self.slow,
            "render": {
                "backend": "WebGPU", "adapter": renderer.gpu.info.name,
                "render": { "width": width, "height": height, "scale": scale },
                "quality": { "preset": format!("{:?}", renderer.quality.preset).to_lowercase(), "shadowMapSize": q.shadow_map_size,
                    "postSamples": q.msaa_samples },
                "diag": renderer.diag.names().collect::<Vec<_>>(),
                "timerQuery": format!("{:?}", renderer.timing.mode),
            },
            "fingerprint": "m0-m0-s0-s0-n0-r0-m0",
        })
    }
}

/// The page's flags applied once the renderer is there: the resolution, the frame cap, GPU timing.
pub fn start(bench: &mut Bench, renderer: &mut Renderer) {
    let f = &bench.flags;
    if let BenchRes::Res(lines) = f.res {
        renderer.set_resolution(lines);
    }
    // (0: every refresh, as `bench.ts` sets it: a new player's 60 a second would halve a 120 Hz run's frames.)
    renderer.set_fps_cap(f.cap);
    if f.gpu {
        renderer.measure_gpu(true);
    }
}

/// `wake` called after `ms` (the thread's `setTimeout`, on the main thread or in a worker).
fn wake_after(ms: f64, wake: std::rc::Rc<dyn Fn()>) {
    use wasm_bindgen::JsCast;
    let global = js_sys::global();
    let call = wasm_bindgen::closure::Closure::once_into_js(move || wake());
    if let Ok(timer) = js_sys::Reflect::get(&global, &"setTimeout".into())
        && let Some(timer) = timer.dyn_ref::<js_sys::Function>()
    {
        let _ = timer.call2(&global, &call, &ms.into());
    }
}
