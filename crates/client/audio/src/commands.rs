//! The producer's end of the mixer: the records the directors write, the sounds
//! made and kept (cached per (kind, rate), made by a `Maker`: a job worker in the browser), their samples
//! staged and uploaded, the buffers freed when the arena runs short, the voices handed out of pools, the mix's
//! settings. Everything native: the browser gives it a `Port` (the ring and the stage), the tests the engine.
//!
//! Times are seconds on the audio clock, the worklet's frame count over the context's rate; a start is a frame
//! count `at` in the future (0: at once).

use crate::made::{Maker, Want};
use crate::wire::{self, Record};
use client_media::acoustics::muffled;
use client_media::audio_kinds::ROOMS;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;

/// The stage's floats (`client_web::audio::STAGE`) and the engine's arena (`audio_engine::ARENA`).
pub const STAGE_FLOATS: usize = 8 << 20;
pub const ARENA_FLOATS: usize = 10 << 20;
/// Voices and buffers the engine has.
pub const VOICES: usize = 128;
pub const BUFFERS: usize = 1024;
/// Seconds for a place, a wall or the distance to ease to a new value (a third of it is the time constant).
pub const EASE: f64 = 0.3;
/// Seconds past a sound's end a voice is kept before it is handed out again.
const TAIL: f64 = 0.05;
/// The stats' words (`audio_engine::S_*`).
pub const S_FRAMES_LO: usize = 0;
pub const S_ERRORS: usize = 4;
pub const S_SPEAKING: usize = 16;
pub const S_DUCK: usize = 17;
pub const S_LIMIT: usize = 18;
pub const S_UPLOADS_DONE: usize = 19;

/// The voices the directors take from, by what they play.
pub const WORLD: Pool = Pool(0..48);
pub const OUTSIDE: Pool = Pool(48..58);
pub const BIRDS: Pool = Pool(58..70);
pub const ONCE: Pool = Pool(70..86);
pub const STEPS: Pool = Pool(86..94);
pub const BLIPS: Pool = Pool(94..110);
pub const SPEECH: Pool = Pool(110..124);
pub const SOUNDTRACK: Pool = Pool(124..128);

#[derive(Clone, Debug)]
pub struct Pool(pub Range<u16>);

/// The producer's two ends: the ring the records go through, the stage the samples wait in, the engine's stats.
pub trait Port {
    /// The records taken, in order (as many as there is room for).
    fn push(&mut self, records: &[Record]) -> usize;
    /// `channels` written one after the other at float `at` of the stage.
    fn put(&mut self, at: usize, channels: &[&[f32]]);
    fn stats(&self) -> [i32; 64];
    /// The context's sample rate.
    fn rate(&self) -> f32;
    /// The output's latency (s): what the sound card holds a sample before it is heard.
    fn latency(&self) -> f64 {
        0.0
    }
}

/// A sound uploaded: its buffer, its length in seconds and its channels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sound {
    pub id: u16,
    pub secs: f64,
    pub frames: u32,
    pub channels: u8,
}

/// Where a sound is: left to right, behind a wall or not, and the share made in a room of each size.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Place {
    pub pan: f64,
    pub muffle: f64,
    pub rooms: [f64; 3],
}

struct Buf {
    frames: u32,
    channels: u8,
    secs: f64,
    /// Upload number it is ready at (the stats' `S_UPLOADS_DONE` reaches it), 0: not sent yet.
    seq: u32,
    last: f64,
    pinned: bool,
    want: Option<Want>,
}

impl Buf {
    fn floats(&self) -> usize {
        self.frames as usize * self.channels as usize
    }
}

struct Waiting {
    id: u16,
    channels: Vec<Vec<f32>>,
    rate: f32,
}

#[derive(Clone, Copy)]
struct Voice {
    /// Audio time it ends (infinite: a loop; 0: free).
    until: f64,
    buf: u16,
    set: [f32; 8],
}

const DEFAULTS: [f32; 8] = [1.0, 0.0, 1.0, f32::NAN, 0.0, 0.0, 0.0, 1.0];

/// The mixer as the directors see it.
pub struct Mixer<P: Port, M: Maker> {
    pub port: P,
    maker: M,
    queue: VecDeque<Record>,
    voices: Vec<Voice>,
    bufs: Vec<Option<Buf>>,
    by_want: HashMap<Want, u16>,
    asked: HashMap<Want, f64>,
    waiting: VecDeque<Waiting>,
    stage_next: usize,
    stage_pending: VecDeque<(u32, usize, usize)>,
    issued: u32,
    held: usize,
    /// Where the engine has each buffer in its arena, by place: (buffer, at, floats). The engine places an upload in the
    /// lowest gap that fits, in the order the records come, so this is its own table, and no upload is refused for
    /// want of a gap.
    arena: Vec<(u16, u32, u32)>,
    mix: [f32; 8],
    rooms_sent: [bool; 3],
    /// Times the ring had no room, uploads started, buffers freed for room, records written.
    pub stalled: u32,
    pub uploads: u32,
    pub evicted: u32,
    pub written: u64,
}

impl<P: Port, M: Maker> Mixer<P, M> {
    pub fn new(port: P, maker: M) -> Self {
        Mixer {
            port,
            maker,
            queue: VecDeque::new(),
            voices: vec![
                Voice {
                    until: 0.0,
                    buf: 0,
                    set: DEFAULTS
                };
                VOICES
            ],
            bufs: (0..BUFFERS).map(|_| None).collect(),
            by_want: HashMap::new(),
            asked: HashMap::new(),
            waiting: VecDeque::new(),
            stage_next: 0,
            stage_pending: VecDeque::new(),
            issued: 0,
            held: 0,
            arena: Vec::new(),
            mix: [f32::NAN; 8],
            rooms_sent: [false; 3],
            stalled: 0,
            uploads: 0,
            evicted: 0,
            written: 0,
        }
    }

    pub fn rate(&self) -> f64 {
        f64::from(self.port.rate())
    }

    /// The output's latency (s).
    pub fn latency(&self) -> f64 {
        self.port.latency()
    }

    pub fn maker(&mut self) -> &mut M {
        &mut self.maker
    }

    /// Frames the worklet has made.
    pub fn frames(&self) -> u64 {
        let s = self.port.stats();
        u64::from(s[S_FRAMES_LO] as u32) | u64::from(s[S_FRAMES_LO + 1] as u32) << 32
    }

    /// The audio clock (s).
    pub fn now(&self) -> f64 {
        self.frames() as f64 / self.rate().max(1.0)
    }

    pub fn stat(&self, word: usize) -> i32 {
        self.port.stats()[word]
    }

    /// The frame count (low 32 bits) a start `ahead` s from now is given.
    fn frame_at(&self, ahead: f64) -> u32 {
        if ahead <= 0.0 {
            return 0;
        }
        ((self.frames() as f64 + ahead * self.rate()) as u64 as u32).max(1)
    }

    fn send(&mut self, r: Record) {
        self.queue.push_back(r);
    }

    fn uploaded(&self, seq: u32) -> bool {
        seq != 0 && self.port.stats()[S_UPLOADS_DONE].wrapping_sub(seq as i32) >= 0
    }

    // The sounds ---------------------------------------------------------------------------------------------

    /// The sound `want`, if it has been made and its upload has finished; else it is asked for (once).
    pub fn sound(&mut self, want: &Want) -> Option<Sound> {
        let now = self.now();
        if let Some(&id) = self.by_want.get(want) {
            let (seq, secs, frames, channels) = {
                let b = self.bufs[id as usize].as_mut()?;
                b.last = now;
                (b.seq, b.secs, b.frames, b.channels)
            };
            return self.uploaded(seq).then_some(Sound {
                id,
                secs,
                frames,
                channels,
            });
        }
        if !self.asked.contains_key(want) {
            self.asked.insert(want.clone(), now);
            let rate = self.port.rate();
            self.maker.ask(want, rate);
        }
        None
    }

    /// Whether `want` is asked for or made already.
    pub fn wanted(&self, want: &Want) -> bool {
        self.asked.contains_key(want) || self.by_want.contains_key(want)
    }

    /// Frees sound `id` if it still holds `want` (else it was freed to make room, and its slot may hold another
    /// sound now); whether it did.
    pub fn free_want(&mut self, want: &Want, id: u16) -> bool {
        let kept = self.by_want.get(want) == Some(&id);
        if kept {
            self.free(id);
        }
        kept
    }

    /// A clip made by the caller (a resident's line, at its own rate): uploaded, not cached; `free` it when done.
    pub fn clip(&mut self, samples: Vec<f32>, rate: f32) -> Option<u16> {
        if samples.is_empty() {
            return None;
        }
        let id = self.alloc_buf()?;
        let frames = samples.len() as u32;
        self.bufs[id as usize] = Some(Buf {
            frames,
            channels: 1,
            secs: f64::from(frames) / f64::from(rate),
            seq: 0,
            last: self.now(),
            pinned: false,
            want: None,
        });
        self.waiting.push_back(Waiting {
            id,
            channels: vec![samples],
            rate,
        });
        Some(id)
    }

    /// A clip's sound once its upload has finished.
    pub fn clip_ready(&self, id: u16) -> Option<Sound> {
        let b = self.bufs.get(id as usize)?.as_ref()?;
        self.uploaded(b.seq).then_some(Sound {
            id,
            secs: b.secs,
            frames: b.frames,
            channels: b.channels,
        })
    }

    pub fn free(&mut self, id: u16) {
        if let Some(b) = self.bufs[id as usize].take() {
            if let Some(w) = &b.want {
                self.by_want.remove(w);
                self.asked.remove(w);
            }
            // (Still waiting for its upload: nothing was sent.)
            self.waiting.retain(|w| w.id != id);
            if b.seq != 0 {
                self.held -= b.floats();
                self.arena.retain(|a| a.0 != id);
                self.send(wire::free(id));
            }
            for v in self.voices.iter_mut().filter(|v| v.buf == id) {
                v.until = 0.0;
            }
        }
    }

    fn alloc_buf(&mut self) -> Option<u16> {
        self.bufs.iter().position(Option::is_none).map(|i| i as u16)
    }

    /// Buffers kept and what they hold (floats).
    pub fn kept(&self) -> (usize, usize) {
        (self.bufs.iter().flatten().count(), self.held)
    }

    // Voices ---------------------------------------------------------------------------------------------------

    /// A free voice of `pool`.
    pub fn voice(&self, pool: &Pool) -> Option<u16> {
        let now = self.now();
        pool.0
            .clone()
            .find(|&v| self.voices[v as usize].until <= now)
    }

    /// Plays `sound` on a voice of `pool` into `bus` by `route`: at once, or `ahead` s on, `offset` s into it, at
    /// playback `rate`. A loop runs until it is stopped. Its settings start at the defaults.
    #[allow(clippy::too_many_arguments)]
    pub fn play(
        &mut self,
        pool: &Pool,
        sound: Sound,
        bus: u32,
        route: u32,
        looped: bool,
        ahead: f64,
        offset: f64,
        rate: f64,
    ) -> Option<u16> {
        let v = self.voice(pool)?;
        let start = self.frame_at(ahead);
        let skip = (offset.max(0.0) * f64::from(sound.frames) / sound.secs.max(1e-9)) as u32;
        self.send(wire::play(v, sound.id, bus, route, looped, start, skip));
        let until = if looped {
            f64::INFINITY
        } else {
            self.now() + ahead.max(0.0) + (sound.secs - offset).max(0.0) / rate.max(0.05) + TAIL
        };
        self.voices[v as usize] = Voice {
            until,
            buf: sound.id,
            set: DEFAULTS,
        };
        if (rate - 1.0).abs() > 1e-9 {
            self.set(v, wire::RATE, rate, 0.0);
        }
        Some(v)
    }

    /// Voice `v` goes on until audio time `until` (a clip whose length is not known when it starts).
    pub fn hold(&mut self, v: u16, until: f64) {
        self.voices[v as usize].until = until;
    }

    pub fn ends(&self, v: u16) -> f64 {
        self.voices[v as usize].until
    }

    /// Voice `v` stops (and is free again).
    pub fn stop(&mut self, v: u16) {
        if self.voices[v as usize].until != 0.0 {
            self.voices[v as usize].until = 0.0;
            self.send(wire::stop(v));
        }
    }

    /// Whether the voice still plays (a one-shot has not run out).
    pub fn on(&self, v: u16) -> bool {
        self.voices[v as usize].until > self.now()
    }

    /// Voice `v`'s setting, eased with time constant `tau` s (a record only when the value changes).
    pub fn set(&mut self, v: u16, setting: u32, value: f64, tau: f64) {
        let value = if value.is_finite() { value as f32 } else { 0.0 };
        let at = &mut self.voices[v as usize].set[setting as usize];
        if *at == value {
            return;
        }
        *at = value;
        self.send(wire::set(v, setting, value, tau as f32));
    }

    /// The voice's level (the director's fades), eased over `fade` s (a third of it is the time constant).
    pub fn level(&mut self, v: u16, level: f64, fade: f64) {
        self.set(v, wire::LEVEL, level, fade / 3.0);
    }

    /// Moves a placed voice: eased from now, or at once.
    pub fn place(&mut self, v: u16, place: &Place, at_once: bool) {
        let tau = if at_once { 0.0 } else { EASE / 3.0 };
        let pan = if place.pan.is_finite() {
            place.pan.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let m = muffled(place.muffle);
        let hz = m.cutoff.min(self.rate() / 2.0);
        self.set(v, wire::PAN, pan, tau);
        self.set(v, wire::CUTOFF, hz, tau);
        self.set(v, wire::GAIN, m.gain, tau);
        for (size, share) in place.rooms.iter().enumerate() {
            self.set(v, wire::SEND + size as u32, *share, tau);
        }
    }

    /// A mix setting (`wire::MASTER`, `BUS_GAIN` + bus, the distance's), eased with `tau` s.
    pub fn mix(&mut self, setting: u32, value: f64, tau: f64) {
        let value = if value.is_finite() { value as f32 } else { 0.0 };
        let at = &mut self.mix[setting as usize];
        if *at == value {
            return;
        }
        *at = value;
        self.send(wire::mix(setting, value, tau as f32));
    }

    // Each tick -------------------------------------------------------------------------------------------------

    /// The tick: sounds that were made are taken in, their uploads started as the stage and the arena have room, the
    /// rooms' responses connected once made, the records written.
    pub fn pump(&mut self) {
        for (want, made) in self.maker.done() {
            let Some(channels) = made.filter(|c| !c.is_empty() && !c[0].is_empty()) else {
                // Not a sound that can be made: not asked again.
                continue;
            };
            if self.by_want.contains_key(&want) {
                continue;
            }
            let frames = channels[0].len();
            let Some(id) = self.alloc_buf() else { continue };
            let rate = self.port.rate();
            self.bufs[id as usize] = Some(Buf {
                frames: frames as u32,
                channels: channels.len() as u8,
                secs: frames as f64 / f64::from(rate),
                seq: 0,
                last: self.now(),
                pinned: want.is_room(),
                want: Some(want.clone()),
            });
            self.by_want.insert(want, id);
            self.waiting.push_back(Waiting { id, channels, rate });
        }
        self.upload();
        self.connect_rooms();
        self.flush();
    }

    fn upload(&mut self) {
        let done = self.port.stats()[S_UPLOADS_DONE];
        while let Some(&(seq, _, _)) = self.stage_pending.front() {
            if done.wrapping_sub(seq as i32) < 0 {
                break;
            }
            self.stage_pending.pop_front();
        }
        while let Some(w) = self.waiting.front() {
            let floats = w.channels.iter().map(Vec::len).sum::<usize>();
            if floats > ARENA_FLOATS {
                // (Never fits: the sound is given up.)
                let w = self.waiting.pop_front().expect("waiting");
                if let Some(want) = self.bufs[w.id as usize].take().and_then(|b| b.want) {
                    self.by_want.remove(&want);
                }
                continue;
            }
            // The engine's place for it, freeing the least recently used sounds until there is a gap.
            let place = loop {
                if let Some(at) = self.fit(floats as u32) {
                    break Some(at);
                }
                if !self.evict_one() {
                    break None;
                }
            };
            let Some(place) = place else { break };
            let Some(at) = self.stage_room(floats) else {
                break;
            };
            let w = self.waiting.pop_front().expect("waiting");
            let refs: Vec<&[f32]> = w.channels.iter().map(Vec::as_slice).collect();
            self.port.put(at, &refs);
            self.issued = self.issued.wrapping_add(1);
            self.stage_pending.push_back((self.issued, at, floats));
            let frames = w.channels[0].len() as u32;
            let channels = w.channels.len() as u32;
            // A sound made at the context's rate is not resampled (rate 0), as a clip at another is.
            let rate = if (w.rate - self.port.rate()).abs() < 0.5 {
                0.0
            } else {
                w.rate
            };
            self.send(wire::upload(w.id, at as u32, frames, channels, rate));
            let k = self
                .arena
                .iter()
                .position(|a| a.1 > place)
                .unwrap_or(self.arena.len());
            self.arena.insert(k, (w.id, place, floats as u32));
            self.held += floats;
            self.uploads += 1;
            if let Some(b) = self.bufs[w.id as usize].as_mut() {
                b.seq = self.issued;
            }
        }
    }

    /// The engine's `fit`: the lowest gap in the arena that holds `floats`.
    fn fit(&self, floats: u32) -> Option<u32> {
        let mut end = 0u32;
        for &(_, at, len) in &self.arena {
            if at - end >= floats {
                return Some(end);
            }
            end = at + len;
        }
        (ARENA_FLOATS as u32 - end >= floats).then_some(end)
    }

    fn stage_room(&mut self, floats: usize) -> Option<usize> {
        if floats > STAGE_FLOATS {
            return None;
        }
        let start = if self.stage_next + floats <= STAGE_FLOATS {
            self.stage_next
        } else {
            0
        };
        let end = start + floats;
        if self
            .stage_pending
            .iter()
            .any(|&(_, s, l)| s < end && start < s + l)
        {
            return None;
        }
        self.stage_next = end;
        Some(start)
    }

    /// Frees the least recently used sound that is made, uploaded and not playing; false if there is none.
    fn evict_one(&mut self) -> bool {
        let now = self.now();
        let playing: Vec<u16> = self
            .voices
            .iter()
            .filter(|v| v.until > now)
            .map(|v| v.buf)
            .collect();
        let done = self.port.stats()[S_UPLOADS_DONE];
        let victim = self
            .bufs
            .iter()
            .enumerate()
            .filter_map(|(i, b)| b.as_ref().map(|b| (i as u16, b)))
            .filter(|(i, b)| {
                !b.pinned
                    && b.seq != 0
                    && done.wrapping_sub(b.seq as i32) >= 0
                    && !playing.contains(i)
                    && b.want.is_some()
            })
            .min_by(|a, b| a.1.last.total_cmp(&b.1.last))
            .map(|(i, _)| i);
        let Some(id) = victim else { return false };
        self.evicted += 1;
        self.free(id);
        true
    }

    /// The rooms' responses, once made, are the voices' and the world's reverbs.
    fn connect_rooms(&mut self) {
        for size in 0..3 {
            if self.rooms_sent[size] {
                continue;
            }
            let Some(s) = self.sound(&Want::room(ROOMS[size].0)) else {
                continue;
            };
            self.rooms_sent[size] = true;
            for bus in [wire::VOICES, wire::WORLD] {
                self.send(wire::room(
                    bus,
                    size as u16,
                    s.id,
                    ROOMS[size].1.send as f32,
                ));
            }
        }
    }

    /// Whether every room is connected (before it, sounds are dry).
    pub fn rooms_ready(&self) -> bool {
        self.rooms_sent.iter().all(|&r| r)
    }

    fn flush(&mut self) {
        while !self.queue.is_empty() {
            let (a, b) = self.queue.as_slices();
            let slice = if a.is_empty() { b } else { a };
            let len = slice.len();
            let n = self.port.push(slice);
            self.written += n as u64;
            self.queue.drain(..n);
            if n < len {
                self.stalled += 1;
                break;
            }
        }
    }

    /// Records waiting for room in the ring.
    pub fn queued(&self) -> usize {
        self.queue.len()
    }
}
