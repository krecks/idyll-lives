//! The dev play log (`web/src/debug/devlog.ts`, `devlogWatch.svelte.ts`): what happens while the game is played, so it
//! can be read afterwards. A `dev` build's page load is one log, `<repo>/dev-logs/<id>.jsonl` (one JSON object a line;
//! `dev-logs/latest.txt` names the newest), written by the dev server (`cargo serve`, POST `/__debug/devlog`). Off
//! with `?bench` (a measure) and `?devlog=0`. Lines go every `FLUSH_MS`, and once more as the page is left.
//!
//! Lines (each `{at, t, kind, ...}`; `t` ms on the client thread's clock):
//! - `start`: the page, the browser, cores, isolation, WebGPU, the thread the client runs on; `renderer` once the
//!   device is made (the adapter, the preset); `window` when the canvas' size changes;
//! - `log`: every warning and error of the client's thread (`debug::log`), `crash` its fatal error;
//! - `screen` (the shell's screen, an overlay), `settings` (what changed: `[before, after]`), `visibility`;
//! - `session`: a game opening, revealed, closed;
//! - `sample` every `SAMPLE_MS` while a game shows: frames (the renderer's stats), the simulation's thread, the game's
//!   day, time and speed, the client's allocations (a bench build); `resolution` when the size drawn changed;
//! - `slowFrame`: a gap between drawn frames of `SLOW_FRAME_MS` or more, not behind a menu or a hidden page;
//! - `perf`: every span `hooks::spans` records (a bench build's: the world build, saves, menus, New game, streaming).

use super::log;
use client_web::worker;
use serde_json::{Value, json};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;

/// How often a game's state is sampled, and how often lines go to the dev server (ms).
pub const SAMPLE_MS: f64 = 5000.0;
const FLUSH_MS: i32 = 2000;
/// A flush this long or longer (characters) is not sent `keepalive` (64 kB in flight at most).
const KEEPALIVE_MAX: usize = 32_000;
/// A gap between drawn frames this long is a stall worth a line (ms).
pub const SLOW_FRAME_MS: f64 = 100.0;
/// Stall lines kept per sample period at most.
const SLOW_FRAMES_PER_SAMPLE: u32 = 20;

/// What the log has seen, to say only what changed.
#[derive(Default)]
struct State {
    id: String,
    queue: Vec<String>,
    slow: u32,
    /// Gaps before this time are not stalls (a menu or the page's visibility changed within the last second).
    paused_until: f64,
    last_drawn: Option<f64>,
    last_sample: f64,
    screen: Option<Screen>,
    size: (f64, f64, f64),
    /// The settings last seen (compared each frame; written out only when they change).
    settings: Option<client_base::settings::Settings>,
    /// The game: opening (a lot made), shown.
    game: (bool, bool),
    drawn_size: String,
    renderer: bool,
}

thread_local! {
    static LOG: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Whether a page at `url` keeps a log (a `dev` build: not a measure, not `?devlog=0`).
pub fn wanted(url: &str) -> bool {
    let q = url
        .split_once('?')
        .map_or("", |(_, q)| q)
        .split('#')
        .next()
        .unwrap_or("");
    let mut on = true;
    for pair in q.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        on &= k != "bench" && !(k == "devlog" && v == "0");
    }
    on
}

/// The log's name: its start to the second and four letters, so two tabs never share one.
fn id() -> String {
    let d = js_sys::Date::new_0();
    let p = |n: u32| format!("{n:02}");
    let letters: String = (0..4)
        .map(|_| char::from_digit((js_sys::Math::random() * 36.0) as u32 % 36, 36).unwrap_or('x'))
        .collect();
    format!(
        "{}-{}-{}_{}{}{}_{letters}",
        d.get_full_year(),
        p(d.get_month() + 1),
        p(d.get_date()),
        p(d.get_hours()),
        p(d.get_minutes()),
        p(d.get_seconds())
    )
}

/// Starts the log (once a page): its `start` line, the client's warnings and errors, the flushes.
pub fn start(url: &str, in_worker: bool) {
    if !wanted(url) || LOG.with_borrow(Option::is_some) {
        return;
    }
    let id = id();
    LOG.set(Some(State {
        id: id.clone(),
        ..State::default()
    }));
    let (user_agent, cores) = super::navigator();
    let webgpu = !worker::get(&worker::get(&js_sys::global(), "navigator"), "gpu").is_undefined();
    line(
        "start",
        json!({ "id": id, "url": url, "userAgent": user_agent, "cores": cores, "isolated": worker::isolated(),
            "webgpu": webgpu, "client": "rs", "thread": if in_worker { "worker" } else { "main" } }),
    );
    log::watch(|e| line("log", json!({ "level": e.level, "text": e.text })));
    let tick = Closure::<dyn Fn()>::new(|| flush(false));
    let global = js_sys::global();
    if let Ok(every) = worker::get(&global, "setInterval").dyn_into::<js_sys::Function>() {
        let _ = every.call2(&global, tick.as_ref(), &FLUSH_MS.into());
    }
    tick.forget();
}

/// Whether this page keeps a log (started, and wanted).
pub fn on() -> bool {
    LOG.with_borrow(Option::is_some)
}

/// Adds a line: `kind` and `data`'s fields, with the wall-clock time and ms on the thread's clock.
pub fn line(kind: &str, data: Value) {
    LOG.with_borrow_mut(|s| {
        let Some(s) = s else { return };
        let mut v = json!({ "at": String::from(js_sys::Date::new_0().to_iso_string()),
            "t": (worker::now() - worker::time_origin()).round(), "kind": kind });
        if let (Some(v), Value::Object(data)) = (v.as_object_mut(), data) {
            v.extend(data);
        }
        s.queue.push(v.to_string());
    });
}

/// Sends the lines so far (`leaving`: the page goes: sent kept alive, whatever its size).
pub fn flush(leaving: bool) {
    let body = LOG.with_borrow_mut(|s| {
        let s = s.as_mut().filter(|s| !s.queue.is_empty())?;
        let lines = std::mem::take(&mut s.queue);
        Some(json!({ "id": s.id, "lines": lines }).to_string())
    });
    let Some(body) = body else { return };
    // (A request kept alive past the page carries 64 kB at most, all of them together: a bigger one is refused.)
    if let Some(sent) = super::post(
        "/__debug/devlog",
        &body,
        leaving || body.len() < KEEPALIVE_MAX,
    ) {
        // (No dev server: the lines are lost, as the TS's.)
        wasm_bindgen_futures::spawn_local(async move {
            let _ = wasm_bindgen_futures::JsFuture::from(sent).await;
        });
    }
}

/// The page is left: a `leave` line and the last flush.
pub fn leave() {
    line("leave", json!({}));
    flush(true);
}

/// The client stopped for good: its reason, sent at once (nothing of the client runs after).
pub fn crash(why: &str) {
    line("crash", json!({ "crash": why }));
    flush(true);
}

/// A menu opened or closed, or the page hidden or shown: the next frame's gap is not a stall.
pub fn pause() {
    LOG.with_borrow_mut(|s| {
        if let Some(s) = s {
            s.paused_until = worker::now() + 1000.0;
        }
    });
}

/// What the client's frame shows the log.
pub struct Seen<'a> {
    /// The canvas: CSS width, height and the pixel ratio.
    pub size: (f64, f64, f64),
    pub visible: bool,
    pub settings: &'a client_base::settings::Settings,
    /// The shell's screen and overlay (None: no screens, a bench or dev page).
    pub screen: Option<Screen>,
    /// A game: made, shown.
    pub game: (bool, bool),
    /// The renderer's stats and adapter, once there is one.
    pub renderer: Option<&'a client_render::frame::Renderer>,
    /// Whether this frame drew a picture.
    pub drawn: bool,
    /// The game's own part of a sample (`LotView::devlog`: the day, time, speed, the simulation's thread).
    /// (Asked only when a sample is taken: nothing is made each frame.)
    pub game_sample: &'a dyn Fn() -> Option<Value>,
    /// A menu holds the game (no gap is a stall).
    pub covered: bool,
}

/// After each frame: what changed since the last one said, a stall noted, a sample every `SAMPLE_MS`.
pub fn frame(now: f64, f: &Seen) {
    if LOG.with_borrow(Option::is_none) {
        return;
    }
    let mut lines: Vec<(&str, Value)> = Vec::new();
    LOG.with_borrow_mut(|s| {
        let Some(s) = s else { return };
        if f.size != s.size && f.size.0 > 0.0 {
            s.size = f.size;
            lines.push(("window", window(f.size)));
        }
        if f.screen.is_some() && f.screen != s.screen {
            s.screen = f.screen;
            s.paused_until = now + 1000.0;
            lines.push(("screen", screen_json(f.screen)));
        }
        match &s.settings {
            Some(before) if before != f.settings => {
                let value = |x| serde_json::to_value(x).unwrap_or_default();
                lines.push(("settings", json!({ "changed": changes(&value(before), &value(f.settings)) })));
                s.settings = Some(f.settings.clone());
            }
            Some(_) => {}
            None => s.settings = Some(f.settings.clone()),
        }
        if f.game != s.game {
            let event = match f.game {
                (true, false) if !s.game.0 => Some("opening"),
                (true, true) => Some("revealed"),
                (false, _) => Some("closed"),
                _ => None,
            };
            if let Some(event) = event {
                lines.push(("session", json!({ "event": event })));
            }
            s.game = f.game;
        }
        if let (Some(r), false) = (f.renderer, s.renderer) {
            s.renderer = true;
            let i = &r.gpu.info;
            lines.push(("renderer", json!({ "backend": "webgpu", "preset": format!("{:?}", r.quality.preset),
                "gpu": { "vendor": i.vendor.to_string(), "device": i.device.to_string(), "name": i.name, "driver": i.driver } })));
        }
        if f.drawn {
            if let Some(last) = s.last_drawn {
                let gap = now - last;
                if gap >= SLOW_FRAME_MS && f.visible && !f.covered && now >= s.paused_until && s.slow < SLOW_FRAMES_PER_SAMPLE {
                    s.slow += 1;
                    let mut v = screen_json(s.screen);
                    v["ms"] = gap.round().into();
                    lines.push(("slowFrame", v));
                }
            }
            s.last_drawn = Some(now);
        }
        if f.game.1 && now - s.last_sample >= SAMPLE_MS {
            s.last_sample = now;
            s.slow = 0;
            let mut sample = json!({ "game": (f.game_sample)() });
            if let Some(r) = f.renderer {
                let (render, resolution) = render_sample(r, &mut s.drawn_size, f.size);
                sample["render"] = render;
                if let Some(changed) = resolution {
                    lines.push(("resolution", changed));
                }
            }
            #[cfg(feature = "bench")]
            {
                sample["alloc"] = crate::hooks::spans::alloc_json();
            }
            lines.push(("sample", sample));
        }
    });
    for (kind, data) in lines {
        line(kind, data);
    }
}

/// The shell's screen and the dialog over it (`app.screen`, `app.overlay`).
pub type Screen = (
    client_ui::screens::shell::Screen,
    Option<client_ui::screens::shell::Overlay>,
);

fn screen_json(s: Option<Screen>) -> Value {
    let name = |x: &dyn std::fmt::Debug| format!("{x:?}").to_lowercase();
    s.map_or(json!({}), |(screen, overlay)| json!({ "screen": name(&screen), "overlay": overlay.map(|o| name(&o)) }))
}

/// The page's visibility changed.
pub fn visibility(visible: bool) {
    pause();
    line("visibility", json!({ "hidden": !visible }));
}

fn window((w, h, dpr): (f64, f64, f64)) -> Value {
    json!({ "window": [w, h], "dpr": dpr, "devicePixels": [(w * dpr).round(), (h * dpr).round()] })
}

/// The renderer's part of a sample (`renderSample`), and a `resolution` line when the size drawn changed.
fn render_sample(
    r: &client_render::frame::Renderer,
    drawn: &mut String,
    size: (f64, f64, f64),
) -> (Value, Option<Value>) {
    let s = r.stats();
    let at = format!("{}x{}", s.render_width, s.render_height);
    let changed = (at != *drawn).then(|| {
        let mut v = json!({ "from": (!drawn.is_empty()).then(|| drawn.clone()), "to": at, "scale": s.render_scale });
        if let (Some(v), Value::Object(w)) = (v.as_object_mut(), window(size)) {
            v.extend(w);
        }
        v
    });
    drawn.clone_from(&at);
    let round = |x: f64, d: i32| (x * 10f64.powi(d)).round() / 10f64.powi(d);
    (
        json!({ "backend": s.backend, "preset": s.preset, "fps": round(s.fps, 1), "frameMs": round(s.frame_ms, 2),
            "cpuMs": round(s.cpu_ms, 2), "gpuMs": s.gpu_ms.map(|g| round(g, 2)), "residentsMs": round(s.residents_ms, 2),
            "drawCalls": s.draw_calls, "held": s.hold_still_frames, "size": at, "scale": round(s.render_scale, 3),
            "refreshHz": s.refresh_hz.round(), "divisor": s.refresh_divisor }),
        changed,
    )
}

/// What changed between two plain objects, one level deep: `{ key: [before, after] }` (`changes`).
pub fn changes(before: &Value, after: &Value) -> Value {
    let (empty_a, empty_b) = (serde_json::Map::new(), serde_json::Map::new());
    let a = before.as_object().unwrap_or(&empty_a);
    let b = after.as_object().unwrap_or(&empty_b);
    let mut out = serde_json::Map::new();
    for key in a.keys().chain(b.keys()) {
        let (x, y) = (
            a.get(key).unwrap_or(&Value::Null),
            b.get(key).unwrap_or(&Value::Null),
        );
        if x != y && !out.contains_key(key) {
            out.insert(key.clone(), json!([x, y]));
        }
    }
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_measure_or_devlog_0_keeps_no_log() {
        assert!(wanted("http://localhost:5173/rs/"));
        assert!(wanted("http://localhost:5173/rs/?debug&state=village"));
        assert!(!wanted("http://localhost:5173/rs/?bench=village"));
        assert!(!wanted("http://localhost:5173/rs/?x=1&bench"));
        assert!(!wanted("http://localhost:5173/rs/?devlog=0"));
        assert!(wanted("http://localhost:5173/rs/?devlog=1#bench"));
    }

    #[test]
    fn changes_lists_each_key_once_with_before_and_after() {
        let c = changes(
            &json!({ "a": 1, "b": 2, "c": 3 }),
            &json!({ "a": 1, "b": 5, "d": 4 }),
        );
        assert_eq!(c, json!({ "b": [2, 5], "c": [3, null], "d": [null, 4] }));
    }
}
