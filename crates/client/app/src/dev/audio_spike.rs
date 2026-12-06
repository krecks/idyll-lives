//! AU-01's worklet spike (GATE-4, `render-plan/gate-4.md`): the Rust mixer in the audio worklet fed through the
//! ring from Rust, measured by `tools/bench/audio.mjs`. It runs on the page's thread (the client module loaded
//! there, as `?thread=main` would): the `AudioContext` is the main thread's, and the ring and stage work from any
//! thread, so AU-03 moves the producer into the client worker by posting the two buffers.
//!
//! Sounds are the game's (`sound`): four loops, the "pick" blip and the three rooms' responses at the context's
//! rate. AU-02's whole graph: three voices in four play on the world's bus and the rest on the voices' (so the
//! world is ducked throughout), each a loop, low-passed, panned, sending to its bus's three rooms (six convolvers);
//! the world's distance filter on; the limiter at work. `audio_spike_tick` (each frame) moves every voice's pan,
//! cutoff and gain, eased, and the distance's corner, and plays a blip on the effects' bus every half second on its
//! frame.

#[allow(dead_code)]
#[path = "../../../audio-engine/src/wire.rs"]
mod wire;

use client_web::audio::{self, Output};
use js_sys::{Object, Reflect};
use std::cell::RefCell;
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;

const LOOPS: [&str; 4] = ["tap", "crickets", "tv", "fountain"];
const BLIP: u16 = 100;
const IR: u16 = 200;
/// The blip's voice (above the loops').
const BLIP_VOICE: u16 = 127;

struct Spike {
    context: web_sys::AudioContext,
    out: Output,
    voices: u16,
    blips: u32,
    next_blip: f64,
}

thread_local! {
    static SPIKE: RefCell<Option<Spike>> = const { RefCell::new(None) };
}

/// A sound by kind at `rate`: its channels.
fn made(kind: &str, rate: f64) -> Vec<Vec<f32>> {
    match sound::make(kind, rate) {
        Some(sound::Made::Stereo(s)) => vec![s.left, s.right],
        Some(sound::Made::Mono(m)) => vec![m],
        None => vec![sound::mono::make(kind, rate).unwrap_or_default()],
    }
}

/// A sound into the stage and its upload record.
fn upload(out: &mut Output, buf: u16, channels: &[Vec<f32>]) -> Result<wire::Record, JsValue> {
    let refs: Vec<&[f32]> = channels.iter().map(|c| c.as_slice()).collect();
    let at = out.stage.put(&refs).ok_or("the stage is full")?;
    Ok(wire::upload(
        buf,
        at,
        channels[0].len() as u32,
        channels.len() as u32,
        0.0,
    ))
}

fn get(of: &JsValue, key: &str) -> JsValue {
    Reflect::get(of, &key.into()).unwrap_or(JsValue::UNDEFINED)
}

fn set(on: &Object, key: &str, value: impl Into<JsValue>) {
    let _ = Reflect::set(on, &key.into(), &value.into());
}

/// Starts the spike: a context (`latencyHint: "interactive"`), the engine from `engine` with the processor at
/// `worklet`, `voices` loops at `master` gain. `clock`: a SharedArrayBuffer kept at `performance.now()` (the
/// processor times its quanta on it), or undefined. Resolves what was made and how long that took.
#[wasm_bindgen]
pub async fn audio_spike_start(
    worklet: String,
    engine: String,
    voices: u32,
    master: f32,
    clock: JsValue,
) -> Result<JsValue, JsValue> {
    let context = audio::context()?;
    JsFuture::from(context.resume()?).await?;
    let rate = context.sample_rate() as f64;
    let module = audio::engine(&engine).await?;
    let clock = clock.dyn_into::<js_sys::SharedArrayBuffer>().ok();
    let mut out = audio::connect(&context, &worklet, &module, clock.as_ref()).await?;
    let t0 = js_sys::Date::now();
    let voices = voices.min(BLIP_VOICE as u32) as u16;
    let mut records = vec![
        wire::mix(wire::MASTER, master, 0.0),
        wire::mix(wire::DISTANCE_GAIN, 0.8, 0.0),
    ];
    let mut channels = Vec::new();
    for (i, kind) in LOOPS.iter().enumerate() {
        let sound = made(kind, rate);
        channels.push(sound.len());
        records.push(upload(&mut out, i as u16, &sound)?);
    }
    records.push(upload(
        &mut out,
        BLIP,
        &[sound::blips::make("pick", rate).ok_or("no blip")?],
    )?);
    let mut ir_frames = Vec::new();
    for (i, size) in ["small", "medium", "large"].iter().enumerate() {
        let ir = sound::rooms::response(size, rate).ok_or("no room")?;
        ir_frames.push(ir.left.len());
        records.push(upload(&mut out, IR + i as u16, &[ir.left, ir.right])?);
        for bus in [wire::VOICES, wire::WORLD] {
            records.push(wire::room(bus, i as u16, IR + i as u16, 0.2));
        }
    }
    let made_ms = js_sys::Date::now() - t0;
    for v in 0..voices {
        let bus = if v % 4 == 3 {
            wire::VOICES
        } else {
            wire::WORLD
        };
        let buf = v % LOOPS.len() as u16;
        records.push(wire::play(v, buf, bus, wire::PLACED, true, 0, 0));
        records.push(wire::set(v, wire::LEVEL, 0.25, 0.0));
        records.push(wire::set(v, wire::PAN, (v as f32 * 0.37).sin(), 0.0));
        records.push(wire::set(
            v,
            wire::CUTOFF,
            1800.0 + (v as f32 * 331.0) % 9000.0,
            0.0,
        ));
        if v % 3 != 0 {
            records.push(wire::set(v, wire::RATE, 0.97, 0.0));
        }
        for r in 0..3 {
            records.push(wire::set(v, wire::SEND + r, 1.0, 0.0));
        }
    }
    let pushed = out.ring.push(&records);
    let said = Object::new();
    set(&said, "rate", rate);
    set(&said, "madeMs", made_ms);
    set(&said, "records", records.len() as u32);
    set(&said, "pushed", pushed as u32);
    set(&said, "irFrames", format!("{ir_frames:?}"));
    set(&said, "loopChannels", format!("{channels:?}"));
    SPIKE.with(|s| {
        *s.borrow_mut() = Some(Spike {
            context,
            out,
            voices,
            blips: 0,
            next_blip: 0.0,
        })
    });
    Ok(said.into())
}

/// A frame's worth of work for the mixer (`now_ms`: the page's clock): every voice's pan, cutoff and gain moved
/// (eased), and a blip every half second, two quanta ahead on the worklet's frame clock. Records pushed.
#[wasm_bindgen]
pub fn audio_spike_tick(now_ms: f64) -> u32 {
    SPIKE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(s) = s.as_mut() else { return 0 };
        let t = (now_ms / 1000.0) as f32;
        let mut records = Vec::with_capacity(s.voices as usize * 3 + 1);
        for v in 0..s.voices {
            let p = v as f32 * 0.7;
            records.push(wire::set(v, wire::PAN, (t * 0.3 + p).sin(), 0.1));
            records.push(wire::set(
                v,
                wire::CUTOFF,
                1800.0 + 9000.0 * (1.0 + (t * 0.5 + p).sin()),
                0.1,
            ));
            records.push(wire::set(
                v,
                wire::GAIN,
                0.67 + 0.33 * (t * 0.2 + p).sin(),
                0.1,
            ));
        }
        records.push(wire::mix(
            wire::DISTANCE_CUTOFF,
            4000.0 + 3000.0 * (t * 0.7).sin(),
            0.1,
        ));
        if now_ms >= s.next_blip {
            s.next_blip = now_ms + 500.0;
            s.blips += 1;
            let at = (s.out.ring.frames() as u32).wrapping_add(256).max(1);
            records.push(wire::play(
                BLIP_VOICE,
                BLIP,
                wire::EFFECTS,
                wire::DIRECT,
                false,
                at,
                0,
            ));
            records.push(wire::set(BLIP_VOICE, wire::LEVEL, 0.5, 0.0));
        }
        let latency = get(&s.context, "baseLatency").as_f64().unwrap_or(0.0)
            + get(&s.context, "outputLatency").as_f64().unwrap_or(0.0);
        s.out.ring.set_latency(latency);
        s.out.ring.push(&records) as u32
    })
}

/// The engine's stats (`audio_engine::S_*`, as an array), the frames made, the context's clock and latencies, and
/// Chrome's `playbackStats` (underruns), as one object.
#[wasm_bindgen]
pub fn audio_spike_stats() -> JsValue {
    SPIKE.with(|s| {
        let s = s.borrow();
        let Some(s) = s.as_ref() else {
            return JsValue::NULL;
        };
        let said = Object::new();
        let stats = js_sys::Int32Array::new_with_length(audio::STATS_LEN as u32);
        stats.copy_from(&s.out.ring.stats());
        set(&said, "stats", stats);
        set(&said, "frames", s.out.ring.frames() as f64);
        set(&said, "time", s.context.current_time());
        set(&said, "state", get(&s.context, "state"));
        set(&said, "baseLatency", get(&s.context, "baseLatency"));
        set(&said, "outputLatency", get(&s.context, "outputLatency"));
        set(&said, "blips", s.blips);
        let playback = get(&s.context, "playbackStats");
        if !playback.is_undefined() {
            let copy = Object::new();
            for key in [
                "underrunDuration",
                "underrunEvents",
                "totalDuration",
                "averageLatency",
                "minimumLatency",
                "maximumLatency",
            ] {
                set(&copy, key, get(&playback, key));
            }
            set(&said, "playback", copy);
        }
        said.into()
    })
}

/// The spike's context closed.
#[wasm_bindgen]
pub async fn audio_spike_stop() -> Result<(), JsValue> {
    let context = SPIKE.with(|s| s.borrow_mut().take().map(|s| s.context));
    if let Some(context) = context {
        JsFuture::from(context.close()?).await?;
    }
    Ok(())
}

/// The path checked sample by sample: one second rendered offline at 48 kHz through the worklet, a loop (level 0.5,
/// from frame 9600, placed in the world) and the blip (panned -0.5 on the effects' bus, from frame 4800), against
/// the same sums made here (times the limiter's make-up: both stay under its threshold). Resolves
/// `{ maxError, peak, frames }`.
#[wasm_bindgen]
pub async fn audio_spike_offline(worklet: String, engine: String) -> Result<JsValue, JsValue> {
    let rate = 48000.0;
    let frames = 48000usize;
    let context =
        web_sys::OfflineAudioContext::new_with_number_of_channels_and_length_and_sample_rate(
            2,
            frames as u32,
            rate as f32,
        )?;
    let module = audio::engine(&engine).await?;
    let mut out = audio::connect(&context, &worklet, &module, None).await?;
    let looped = sound::mono::make("crickets", rate).ok_or("no loop")?;
    let blip = sound::blips::make("pick", rate).ok_or("no blip")?;
    let records = [
        upload(&mut out, 0, std::slice::from_ref(&looped))?,
        upload(&mut out, 1, std::slice::from_ref(&blip))?,
        wire::play(0, 0, wire::WORLD, wire::PLACED, true, 9600, 0),
        wire::set(0, wire::LEVEL, 0.5, 0.0),
        wire::play(1, 1, wire::EFFECTS, wire::PANNED, false, 4800, 0),
        wire::set(1, wire::PAN, -0.5, 0.0),
    ];
    out.ring.push(&records);
    let rendered: web_sys::AudioBuffer = JsFuture::from(context.start_rendering()?)
        .await?
        .unchecked_into();
    let (mut left, mut right) = (vec![0.0f32; frames], vec![0.0f32; frames]);
    rendered.copy_from_channel(&mut left, 0)?;
    rendered.copy_from_channel(&mut right, 1)?;
    let half = std::f32::consts::FRAC_PI_2;
    let (bl, br) = ((0.25 * half).cos(), (0.25 * half).sin());
    let (ll, lr) = ((0.5 * half).cos(), (0.5 * half).sin());
    // (The engine's `Limiter::init`: -3 dBFS, ratio 20.)
    let makeup = 10f32.powf(-(-3.0f32 - -3.0 / 20.0) * 0.6 / 20.0);
    let (mut worst, mut peak) = (0.0f32, 0.0f32);
    for i in 0..frames {
        let (mut l, mut r) = (0.0f32, 0.0f32);
        if i >= 4800 && i - 4800 < blip.len() {
            let x = blip[i - 4800];
            l += x * bl;
            r += x * br;
        }
        if i >= 9600 {
            let x = looped[(i - 9600) % looped.len()] * 0.5;
            l += x * ll;
            r += x * lr;
        }
        let (l, r) = (l * makeup, r * makeup);
        worst = worst.max((left[i] - l).abs()).max((right[i] - r).abs());
        peak = peak.max(left[i].abs());
    }
    let said = Object::new();
    set(&said, "maxError", worst);
    set(&said, "peak", peak);
    set(&said, "frames", frames as u32);
    set(&said, "loopFrames", looped.len() as u32);
    Ok(said.into())
}
