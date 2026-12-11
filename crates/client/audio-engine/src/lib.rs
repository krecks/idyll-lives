//! The mixer in the audio worklet: plain `extern "C"` exports,
//! no wasm-bindgen (the worklet scope has no `TextDecoder`), memory fixed at 64 MB (`build.rs`), nothing
//! allocated: every buffer is in the one `Engine`, a zeroed static.
//!
//! Each quantum the generated processor (`cargo client-loader`'s worklet template) copies the ring's new records
//! to `cmd_ptr` with one `set`, calls `process`, copies the two channels out of `out_ptr`, does the one copy
//! `copy_ptr` asks for (a slice of a sound from the stage into the arena, under `BUDGET`), and the stats out of
//! `stats_ptr` into the ring's header.
//!
//! The graph:
//!
//! ```text
//! voice: resample → level → [wall: gain, low-pass] → pan ─┬─→ space ──────────────────────┐ (PLACED)
//!                                                         └→ sends → rooms (by size) → space
//!        resample → level → pan ───────────────────────────────────────────────────────── bus (PANNED; DIRECT: no pan)
//! space: the world's through [distance: low-pass, gain]; the voices' and effects' straight on → bus
//! buses: gain each, the world's under the duck (while a voice speaks) → limiter → master → out
//! ```
//!
//! Settings ease by `setTargetAtTime`'s curve (each its own time constant), a step a quantum, ramped within it.
//! The low-passes are the `BiquadFilterNode`'s maths; the pan the `StereoPannerNode`'s; the rooms the
//! `ConvolverNode`'s (mono in, stereo out, `normalize = false`). The limiter stands for the
//! `DynamicsCompressorNode` (`LIMIT`): the same threshold, ratio, attack, release and make-up gain, not its
//! exact detector (not matched bit for bit).

mod conv;
pub mod fft;
pub mod wire;

use conv::Conv;
use fft::Fft;
use wire::*;

/// Frames a render quantum.
pub const Q: usize = 128;
pub const VOICES: usize = 128;
pub const BUFS: usize = 1024;
/// The sounds' room, in floats (40 MB).
pub const ARENA: usize = 10 << 20;
/// Records taken a quantum (more wait for the next).
pub const CMDS: usize = 1024;
/// Room sizes a space has.
pub const ROOMS: usize = 3;
/// Buses (`wire::EFFECTS`, `VOICES`, `WORLD`, `MUSIC`); `VOICES` and `WORLD` have rooms.
pub const BUSES: usize = 4;
pub const ROOMED: usize = 2;
/// Floats copied from the stage a quantum (64 KB: a 30 s stereo piece at 48 kHz in about half a second).
pub const BUDGET: u32 = 16384;
/// Partitions of a room's response transformed a quantum (one room at a time).
pub const PREPARE: u32 = 16;
/// A refused upload's place in the copy queue.
const REFUSED: u16 = u16::MAX;

/// The world under a voice: its share while any voice plays on the voices' bus, and the
/// seconds to give way and to come back (a third of each is the time constant).
pub const DUCK: (f32, f32, f32) = (0.5, 0.08, 0.5);
/// The limiter over everything: threshold dBFS, ratio, attack and release in seconds.
pub const LIMIT: (f32, f32, f32, f32) = (-3.0, 20.0, 0.003, 0.25);

/// The stats (i32 words, copied to the ring's header each quantum).
pub const STATS: usize = 64;
pub const S_FRAMES_LO: usize = 0;
pub const S_FRAMES_HI: usize = 1;
pub const S_PLAYING: usize = 2;
pub const S_COMMANDS: usize = 3;
pub const S_ERRORS: usize = 4;
/// The last quantum's time in the worklet, its most, their mean (tenths of a µs), and quanta timed.
pub const S_SPENT: usize = 5;
pub const S_SPENT_MAX: usize = 6;
pub const S_SPENT_MEAN: usize = 7;
pub const S_TIMED: usize = 8;
/// Quanta over a fifth of a quantum's time, and that fifth (tenths of a µs).
pub const S_OVER: usize = 9;
pub const S_BUDGET: usize = 10;
/// The output's peak, falling 1 % a quantum (millionths).
pub const S_PEAK: usize = 11;
pub const S_BUFS_READY: usize = 12;
pub const S_PARTS_READY: usize = 13;
pub const S_ARENA_USED: usize = 14;
pub const S_STARTED: usize = 15;
/// Voices playing on the voices' bus (`mixNow().speaking`), the world's level under them (millionths), what the
/// limiter takes off (hundredths of a dB), and uploads finished, copied in whole or refused (a count, in the order
/// they came: the stage of the first that many is free again).
pub const S_SPEAKING: usize = 16;
pub const S_DUCK: usize = 17;
pub const S_LIMIT: usize = 18;
pub const S_UPLOADS_DONE: usize = 19;
/// Which voices are on: four words of 32 bits (voice `v` is bit `v % 32` of word `v / 32`).
pub const S_ON: usize = 20;
/// From here, quanta by time: bucket `i` holds those under `(i + 1) * HIST_US` µs; the last, the rest.
pub const S_HIST: usize = 24;
pub const HIST_US: f32 = 25.0;

#[derive(Clone, Copy)]
struct Buf {
    used: bool,
    /// Where in the arena, its frames and channels (planar), floats copied in, where it waits in the stage, and
    /// its rate against the context's.
    at: u32,
    frames: u32,
    channels: u32,
    filled: u32,
    stage: u32,
    ratio: f32,
}

impl Buf {
    fn floats(&self) -> u32 {
        self.frames * self.channels
    }

    fn ready(&self) -> bool {
        self.used && self.filled == self.floats()
    }
}

/// A setting easing to its target by `k` a quantum (`setTargetAtTime`'s curve, sampled at the quantum's ends).
#[derive(Clone, Copy)]
struct Ease {
    now: f32,
    to: f32,
    k: f32,
}

impl Ease {
    fn jump(&mut self, v: f32) {
        self.now = v;
        self.to = v;
    }

    /// To `v` with time constant `tau` s (0: at once) at `rate` Hz.
    fn set(&mut self, v: f32, tau: f32, rate: f32) {
        if tau > 0.0 {
            self.to = v;
            self.k = 1.0 - (-(Q as f32) / (rate * tau)).exp();
        } else {
            self.jump(v);
        }
    }

    /// The quantum's start and end values.
    fn step(&mut self) -> (f32, f32) {
        let from = self.now;
        if self.now != self.to {
            self.now += (self.to - self.now) * self.k;
            if (self.now - self.to).abs() < 1e-6 * self.to.abs().max(1e-3) {
                self.now = self.to;
            }
        }
        (from, self.now)
    }
}

/// A `BiquadFilterNode` low-pass (`Q` -3.01 dB, flat), on up to two channels.
#[derive(Clone, Copy)]
struct Lowpass {
    /// Its corner as last set, off when at or over half the rate, its coefficients and its state a channel.
    corner: f32,
    open: bool,
    coef: [f32; 5],
    z: [[f32; 4]; 2],
}

impl Lowpass {
    fn reset(&mut self) {
        self.corner = -1.0;
        self.z = [[0.0; 4]; 2];
    }

    fn tune(&mut self, corner: f32, rate: f32) {
        if corner != self.corner {
            self.corner = corner;
            self.open = corner >= rate / 2.0;
            self.coef = lowpass(corner as f64, rate as f64);
        }
    }

    fn run(&mut self, c: usize, x: &mut [f32]) {
        if self.open {
            return;
        }
        let [b0, b1, b2, a1, a2] = self.coef;
        let [mut x1, mut x2, mut y1, mut y2] = self.z[c];
        for x in x {
            let y = b0 * *x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
            x2 = x1;
            x1 = *x;
            y2 = y1;
            y1 = y;
            *x = y;
        }
        self.z[c] = [x1, x2, y1, y2];
    }
}

#[derive(Clone, Copy)]
struct Voice {
    on: bool,
    looped: bool,
    /// `wire::EFFECTS`, `VOICES` or `WORLD`; `wire::PLACED`, `PANNED` or `DIRECT`.
    bus: u8,
    route: u8,
    buf: u32,
    /// The frame it starts at (low 32 bits); 0: at once.
    start: u32,
    pos: f64,
    level: Ease,
    gain: Ease,
    pan: Ease,
    rate: Ease,
    cutoff: Ease,
    send: [Ease; ROOMS],
    wall: Lowpass,
}

/// The limiter (`LIMIT`): an envelope on both channels' peak (rising by the attack, falling by the release), and
/// what of it is over the threshold taken down by the ratio.
struct Limiter {
    threshold: f32,
    slope: f32,
    attack: f32,
    release: f32,
    makeup: f32,
    envelope: f32,
    /// The last frame's gain (1: nothing taken off).
    gain: f32,
}

/// Smooth true-peak safety ceiling: identity below `0.92`, smoothly saturating towards `1.0` above it so fast
/// transients during the limiter's attack never hard-clip past full scale.
#[inline]
fn soft_clip(x: f32) -> f32 {
    let a = x.abs();
    if a <= 0.92 {
        x
    } else {
        x.signum() * (0.92 + 0.08 * ((a - 0.92) / 0.08).tanh())
    }
}

impl Limiter {
    fn init(&mut self, rate: f32) {
        let (t, ratio, attack, release) = LIMIT;
        self.threshold = 10f32.powf(t / 20.0);
        self.slope = 1.0 / ratio - 1.0;
        self.attack = 1.0 - (-1.0 / (attack * rate)).exp();
        self.release = 1.0 - (-1.0 / (release * rate)).exp();
        // The compressor's own make-up (Chromium's `DynamicsCompressorKernel`): the full-scale output's shortfall
        // to the power 0.6; with no knee -(t - t / ratio) * 0.6 dB, +1.71 dB at -3 and 20.
        self.makeup = 10f32.powf(-(t - t / ratio) * 0.6 / 20.0);
        self.envelope = 0.0;
        self.gain = 1.0;
    }

    fn run(&mut self, left: &mut [f32; Q], right: &mut [f32; Q]) {
        let (mut env, mut g) = (self.envelope, 1.0);
        for i in 0..Q {
            let peak = left[i].abs().max(right[i].abs());
            env += (peak - env)
                * if peak > env {
                    self.attack
                } else {
                    self.release
                };
            g = if env > self.threshold {
                (env / self.threshold).powf(self.slope)
            } else {
                1.0
            };
            left[i] = soft_clip(left[i] * g * self.makeup);
            right[i] = soft_clip(right[i] * g * self.makeup);
        }
        self.envelope = env;
        self.gain = g;
    }
}

pub struct Engine {
    rate: f32,
    frames: u64,
    peak: f32,
    spent_sum: f64,
    cmd: [Record; CMDS],
    out: [f32; 2 * Q],
    copy: [u32; 3],
    copying: u32,
    stats: [i32; STATS],
    bufs: [Buf; BUFS],
    /// The buffers in use by where they are in the arena (first fit).
    order: [u16; BUFS],
    order_len: u32,
    queue: [u16; BUFS],
    queue_head: u32,
    queue_len: u32,
    arena_used: u32,
    uploads_done: u32,
    voices: [Voice; VOICES],
    /// The rooms: the voices' three sizes, then the world's.
    rooms: [Conv; ROOMED * ROOMS],
    room_ir: [u32; ROOMED * ROOMS],
    room_on: [bool; ROOMED * ROOMS],
    room_send: [f32; ROOMED * ROOMS],
    fft: Fft,
    master: Ease,
    bus_gain: [Ease; BUSES],
    duck: Ease,
    distance_gain: Ease,
    distance_cutoff: Ease,
    distance: Lowpass,
    limiter: Limiter,
    left: [f32; Q],
    right: [f32; Q],
    src: [[f32; Q]; 2],
    /// Each bus's space (before the world's distance) and what joins it straight (after), two channels each.
    space: [[[f32; Q]; 2]; BUSES],
    direct: [[[f32; Q]; 2]; BUSES],
    sends: [[f32; Q]; ROOMED * ROOMS],
    arena: [f32; ARENA],
}

impl Engine {
    /// An engine on the heap, for native tests and tools (the worklet's is a static).
    pub fn boxed(rate: f32) -> Box<Engine> {
        // SAFETY: every field is numbers, bools or arrays of them, all valid as zeros.
        let mut e = unsafe { Box::<Engine>::new_zeroed().assume_init() };
        e.init(rate);
        e
    }

    pub fn init(&mut self, rate: f32) {
        self.rate = rate;
        self.fft.init();
        self.master.jump(1.0);
        for g in &mut self.bus_gain {
            g.jump(1.0);
        }
        self.duck.jump(1.0);
        self.distance_gain.jump(1.0);
        self.distance_cutoff.jump(rate / 2.0);
        self.distance.reset();
        self.limiter.init(rate);
        self.stats[S_BUDGET] = (0.2 * Q as f32 / rate * 1e7) as i32;
        self.stats[S_DUCK] = 1_000_000;
    }

    /// Where the processor copies the quantum's records (`CMDS` of them at most).
    pub fn cmd(&mut self) -> &mut [Record; CMDS] {
        &mut self.cmd
    }

    /// The quantum just made: 128 frames left, then 128 right.
    pub fn out(&self) -> &[f32; 2 * Q] {
        &self.out
    }

    /// The copy asked for: `len` floats from the stage at `src` to the module's memory at float `dst`.
    pub fn copy(&self) -> [u32; 3] {
        self.copy
    }

    /// The arena's start as a float index into the module's memory (what `copy`'s `dst` counts from).
    pub fn arena_base(&self) -> u32 {
        (self.arena.as_ptr() as usize / 4) as u32
    }

    pub fn arena(&mut self) -> &mut [f32; ARENA] {
        &mut self.arena
    }

    pub fn stats(&self) -> &[i32; STATS] {
        &self.stats
    }

    /// The limiter's make-up gain (what a sound under its threshold comes out multiplied by).
    pub fn makeup(&self) -> f32 {
        self.limiter.makeup
    }

    /// One quantum: the asked copy counted as done, `n` records applied, the output made, the next copy asked.
    /// `spent`: the last quantum's µs in the worklet, as the processor timed it (below 0: not timed).
    pub fn process(&mut self, n: u32, spent: f32) {
        if spent >= 0.0 {
            self.timed(spent);
        }
        if self.copy[2] > 0 {
            self.bufs[self.copying as usize].filled += self.copy[2];
            self.copy = [0; 3];
        }
        for i in 0..(n as usize).min(CMDS) {
            self.command(self.cmd[i]);
        }
        self.stats[S_COMMANDS] = self.stats[S_COMMANDS].wrapping_add(n as i32);
        self.render();
        self.next_copy();
        let mut parts = 0;
        let mut prepared = false;
        for r in 0..ROOMED * ROOMS {
            let b = self.bufs[self.room_ir[r] as usize];
            if !prepared
                && self.room_on[r]
                && b.ready()
                && self.rooms[r].ready < self.rooms[r].total
            {
                let (at, n) = (b.at as usize, b.frames as usize);
                let (left, right) = self.arena[at..at + 2 * n].split_at(n);
                self.rooms[r].prepare(&self.fft, left, right, PREPARE);
                prepared = true;
            }
            parts += self.rooms[r].ready;
        }
        self.frames += Q as u64;
        let s = &mut self.stats;
        s[S_FRAMES_LO] = self.frames as u32 as i32;
        s[S_FRAMES_HI] = (self.frames >> 32) as i32;
        s[S_PARTS_READY] = parts as i32;
        s[S_ARENA_USED] = self.arena_used as i32;
        s[S_UPLOADS_DONE] = self.uploads_done as i32;
    }

    fn timed(&mut self, spent: f32) {
        let s = &mut self.stats;
        let tenths = (spent * 10.0) as i32;
        s[S_SPENT] = tenths;
        s[S_SPENT_MAX] = s[S_SPENT_MAX].max(tenths);
        s[S_TIMED] += 1;
        self.spent_sum += spent as f64;
        s[S_SPENT_MEAN] = (self.spent_sum / s[S_TIMED] as f64 * 10.0) as i32;
        if tenths > s[S_BUDGET] {
            s[S_OVER] += 1;
        }
        let bucket = ((spent / HIST_US) as usize).min(STATS - S_HIST - 1);
        s[S_HIST + bucket] += 1;
    }

    fn command(&mut self, c: Record) {
        let a = (c[0] >> 16) as usize;
        let small = (c[0] >> 8) & 0xff;
        let value = f32::from_bits(c[2]);
        let tau = f32::from_bits(c[3]);
        let rate = self.rate;
        let ok = match c[0] & 0xff {
            UPLOAD => {
                let ok = self.upload(a, c[1], c[2], small, f32::from_bits(c[3]));
                // (A refused upload still takes its turn in the queue, so `S_UPLOADS_DONE` stays in order.)
                if !ok && (self.queue_len as usize) < BUFS {
                    self.enqueue(REFUSED);
                }
                ok
            }
            // (A buffer not uploaded would hold its voice on, waiting, for good.)
            PLAY if a < VOICES
                && self
                    .bufs
                    .get((c[1] & 0xffff) as usize)
                    .is_some_and(|b| b.used)
                && (small & 0xf) < BUSES as u32
                && small >> 4 <= DIRECT =>
            {
                let open = self.rate / 2.0;
                let v = &mut self.voices[a];
                *v = Voice {
                    on: true,
                    looped: c[1] >> 31 != 0,
                    bus: (small & 0xf) as u8,
                    route: (small >> 4) as u8,
                    buf: c[1] & 0xffff,
                    start: c[2],
                    pos: c[3] as f64,
                    ..*v
                };
                v.wall.reset();
                v.level.jump(1.0);
                v.gain.jump(1.0);
                v.pan.jump(0.0);
                v.rate.jump(1.0);
                v.cutoff.jump(open);
                for s in &mut v.send {
                    s.jump(0.0);
                }
                self.stats[S_STARTED] += 1;
                true
            }
            SET if a < VOICES && value.is_finite() && tau.is_finite() => {
                let v = &mut self.voices[a];
                let (ease, value) = match c[1] {
                    GAIN => (Some(&mut v.gain), value),
                    PAN => (Some(&mut v.pan), value.clamp(-1.0, 1.0)),
                    RATE => (Some(&mut v.rate), value.clamp(0.0, 64.0)),
                    CUTOFF => (Some(&mut v.cutoff), value.max(10.0)),
                    LEVEL => (Some(&mut v.level), value),
                    s if (SEND..SEND + ROOMS as u32).contains(&s) => {
                        (Some(&mut v.send[(s - SEND) as usize]), value)
                    }
                    _ => (None, value),
                };
                let known = ease.is_some();
                if let Some(e) = ease {
                    e.set(value, tau, rate);
                }
                known
            }
            STOP if a < VOICES => {
                self.voices[a].on = false;
                true
            }
            MIX if value.is_finite() && tau.is_finite() => {
                let (ease, value) = match c[1] {
                    MASTER => (Some(&mut self.master), value),
                    s if (BUS_GAIN..BUS_GAIN + BUSES as u32).contains(&s) => {
                        (Some(&mut self.bus_gain[(s - BUS_GAIN) as usize]), value)
                    }
                    DISTANCE_GAIN => (Some(&mut self.distance_gain), value),
                    DISTANCE_CUTOFF => (Some(&mut self.distance_cutoff), value.max(10.0)),
                    _ => (None, value),
                };
                let known = ease.is_some();
                if let Some(e) = ease {
                    e.set(value, tau, rate);
                }
                known
            }
            ROOM if a < ROOMED * ROOMS && (c[1] as usize) < BUFS && value.is_finite() => {
                self.room_ir[a] = c[1];
                self.room_on[a] = self.bufs[c[1] as usize].used;
                self.room_send[a] = value;
                self.rooms[a].reset(self.bufs[c[1] as usize].frames);
                true
            }
            FREE if a < BUFS => {
                self.free(a);
                true
            }
            _ => false,
        };
        if !ok {
            self.stats[S_ERRORS] += 1;
        }
    }

    /// Buffer `id` out of use: its voices stopped, its rooms off, its arena room given back.
    fn free(&mut self, id: usize) {
        if !self.bufs[id].used {
            return;
        }
        for v in &mut self.voices {
            if v.buf as usize == id {
                v.on = false;
            }
        }
        for r in 0..ROOMED * ROOMS {
            if self.room_ir[r] as usize == id {
                self.room_on[r] = false;
            }
        }
        let b = &mut self.bufs[id];
        b.used = false;
        self.arena_used -= b.floats();
        let n = self.order_len as usize;
        if let Some(i) = self.order[..n].iter().position(|&o| o as usize == id) {
            self.order.copy_within(i + 1..n, i);
            self.order_len -= 1;
        }
    }

    /// Room for `floats` in the arena (the lowest gap that fits) and where in `order` it goes.
    fn fit(&self, floats: u32) -> Option<(u32, usize)> {
        let mut end = 0u32;
        for (i, &o) in self.order[..self.order_len as usize].iter().enumerate() {
            let b = &self.bufs[o as usize];
            if b.at - end >= floats {
                return Some((end, i));
            }
            end = b.at + b.floats();
        }
        (ARENA as u32 - end >= floats).then_some((end, self.order_len as usize))
    }

    fn upload(&mut self, id: usize, stage: u32, frames: u32, channels: u32, made_at: f32) -> bool {
        let floats = frames as u64 * channels as u64;
        if id >= BUFS
            || !(1..=2).contains(&channels)
            || floats > ARENA as u64
            || self.queue_len as usize >= BUFS
            || !(made_at == 0.0 || made_at.is_finite() && made_at > 0.0)
        {
            return false;
        }
        self.free(id);
        let Some((at, i)) = self.fit(floats as u32) else {
            return false;
        };
        let n = self.order_len as usize;
        self.order.copy_within(i..n, i + 1);
        self.order[i] = id as u16;
        self.order_len += 1;
        self.bufs[id] = Buf {
            used: true,
            at,
            frames,
            channels,
            filled: 0,
            stage,
            ratio: if made_at > 0.0 {
                made_at / self.rate
            } else {
                1.0
            },
        };
        self.arena_used += floats as u32;
        self.enqueue(id as u16);
        true
    }

    fn enqueue(&mut self, id: u16) {
        self.queue[((self.queue_head + self.queue_len) as usize) % BUFS] = id;
        self.queue_len += 1;
    }

    fn next_copy(&mut self) {
        while self.queue_len > 0 {
            let id = self.queue[self.queue_head as usize];
            let b = self.bufs.get(id as usize).copied().unwrap_or(Buf {
                used: false,
                ..self.bufs[0]
            });
            let left = b.floats() - b.filled;
            if !b.used || left == 0 {
                // (Counted as it leaves the queue, so in order: its stage is not read again.)
                self.queue_head = (self.queue_head + 1) % BUFS as u32;
                self.queue_len -= 1;
                self.uploads_done = self.uploads_done.wrapping_add(1);
                continue;
            }
            let len = left.min(BUDGET);
            // (Wrapping: natively the base is a truncated pointer; in wasm it is a real index and never wraps.)
            let dst = self.arena_base().wrapping_add(b.at + b.filled);
            self.copy = [b.stage + b.filled, dst, len];
            self.copying = id as u32;
            return;
        }
    }

    fn render(&mut self) {
        self.space = [[[0.0; Q]; 2]; BUSES];
        self.direct = [[[0.0; Q]; 2]; BUSES];
        self.sends = [[0.0; Q]; ROOMED * ROOMS];
        let (mut playing, mut speaking) = (0, 0);
        let mut on = [0u32; VOICES / 32];
        for v in 0..VOICES {
            if self.voices[v].on {
                playing += 1;
                speaking += (self.voices[v].bus as u32 == wire::VOICES) as i32;
                self.voice(v);
            }
            on[v / 32] |= (self.voices[v].on as u32) << (v % 32);
        }
        for r in 0..ROOMED * ROOMS {
            if self.room_on[r] {
                let g = self.room_send[r];
                for x in &mut self.sends[r] {
                    *x *= g;
                }
                let [l, rr] = &mut self.space[1 + r / ROOMS];
                self.rooms[r].run(&self.fft, &self.sends[r], l, rr);
            }
        }
        // The world's space at the camera's distance.
        let world = WORLD as usize;
        self.distance.tune(self.distance_cutoff.step().1, self.rate);
        let (d0, d1) = self.distance_gain.step();
        for c in 0..2 {
            self.distance.run(c, &mut self.space[world][c]);
        }
        // The duck: down while a voice plays, up once none does.
        let (level, down, up) = DUCK;
        let (target, tau) = if speaking > 0 {
            (level, down)
        } else {
            (1.0, up)
        };
        if self.duck.to != target {
            self.duck.set(target, tau / 3.0, self.rate);
        }
        let (w0, w1) = self.duck.step();
        self.left = [0.0; Q];
        self.right = [0.0; Q];
        let step = 1.0 / Q as f32;
        for b in 0..BUSES {
            let (mut g0, mut g1) = self.bus_gain[b].step();
            if b == world || b == MUSIC as usize {
                (g0, g1) = (g0 * w0, g1 * w1);
            }
            let (s0, s1) = if b == world {
                (g0 * d0, g1 * d1)
            } else {
                (g0, g1)
            };
            let [sl, sr] = &self.space[b];
            let [dl, dr] = &self.direct[b];
            for i in 0..Q {
                let t = i as f32 * step;
                let (g, s) = (g0 + (g1 - g0) * t, s0 + (s1 - s0) * t);
                self.left[i] += sl[i] * s + dl[i] * g;
                self.right[i] += sr[i] * s + dr[i] * g;
            }
        }
        self.limiter.run(&mut self.left, &mut self.right);
        let (m0, m1) = self.master.step();
        let mut peak = self.peak * 0.99;
        for i in 0..Q {
            let g = m0 + (m1 - m0) * (i as f32 * step);
            let (l, r) = (self.left[i] * g, self.right[i] * g);
            self.out[i] = l;
            self.out[Q + i] = r;
            peak = peak.max(l.abs()).max(r.abs());
        }
        self.peak = peak;
        let s = &mut self.stats;
        s[S_PEAK] = (peak * 1e6) as i32;
        s[S_PLAYING] = playing;
        s[S_SPEAKING] = speaking;
        s[S_DUCK] = (self.duck.now * 1e6) as i32;
        s[S_LIMIT] = (-20.0 * self.limiter.gain.log10() * 100.0) as i32;
        s[S_ON..S_ON + VOICES / 32].copy_from_slice(&on.map(|w| w as i32));
        s[S_BUFS_READY] = self.bufs.iter().filter(|b| b.ready()).count() as i32;
    }

    /// One voice's quantum, added into its bus (its space and the space's sends, or straight in).
    fn voice(&mut self, index: usize) {
        let frames = self.frames as u32;
        let rate_hz = self.rate;
        let v = &mut self.voices[index];
        let b = self.bufs[v.buf as usize];
        if !b.ready() {
            return;
        }
        let mut from = 0;
        if v.start != 0 {
            let ahead = v.start.wrapping_sub(frames) as i32;
            if ahead >= Q as i32 {
                return;
            }
            from = ahead.max(0) as usize;
            v.start = 0;
        }
        let (l0, l1) = v.level.step();
        let (w0, w1) = v.gain.step();
        let (g0, g1) = (l0 * w0, l1 * w1);
        let (p0, p1) = v.pan.step();
        let rate = v.rate.step().1 as f64 * b.ratio as f64;
        v.wall.tune(v.cutoff.step().1, rate_hz);
        let mut send = [(0.0, 0.0); ROOMS];
        for (s, e) in send.iter_mut().zip(&mut v.send) {
            *s = e.step();
        }

        // The source, resampled.
        let n = b.frames as usize;
        let stereo = b.channels == 2;
        let at = b.at as usize;
        let mut i = from;
        let mut ended = false;
        while i < Q {
            if v.pos >= n as f64 {
                if v.looped && n > 0 {
                    v.pos %= n as f64;
                    continue;
                }
                ended = true;
                break;
            }
            let p = v.pos as usize;
            if rate == 1.0 && v.pos == p as f64 {
                let m = (Q - i).min(n - p);
                for c in 0..b.channels as usize {
                    let ch = at + c * n + p;
                    self.src[c][i..i + m].copy_from_slice(&self.arena[ch..ch + m]);
                }
                i += m;
                v.pos += m as f64;
            } else {
                let f = (v.pos - p as f64) as f32;
                let q = if p + 1 < n {
                    p + 1
                } else if v.looped {
                    0
                } else {
                    p
                };
                for c in 0..b.channels as usize {
                    let ch = at + c * n;
                    let (x0, x1) = (self.arena[ch + p], self.arena[ch + q]);
                    self.src[c][i] = x0 + (x1 - x0) * f;
                }
                i += 1;
                v.pos += rate;
            }
        }
        let to = i;
        if ended {
            v.on = false;
        }

        // Filtered, then level, gain and pan ramped across the quantum, into the space (and the sends, from the
        // panned sound's two sides added, half each: the room's down-mix) or straight into the bus.
        for (c, src) in self.src.iter_mut().take(b.channels as usize).enumerate() {
            v.wall.run(c, &mut src[from..to]);
        }
        let route = v.route as u32;
        let (m0, m1) = if route == DIRECT {
            let m = if stereo {
                [1.0, 0.0, 0.0, 1.0]
            } else {
                [1.0, 0.0, 1.0, 0.0]
            };
            (m, m)
        } else {
            (pan_matrix(p0, stereo), pan_matrix(p1, stereo))
        };
        let bus = v.bus as usize;
        let [out_l, out_r] = if route == PLACED {
            &mut self.space[bus]
        } else {
            &mut self.direct[bus]
        };
        let step = 1.0 / Q as f32;
        for j in from..to {
            let t = j as f32 * step;
            let g = g0 + (g1 - g0) * t;
            let l = self.src[0][j] * g;
            let r = if stereo { self.src[1][j] * g } else { 0.0 };
            let ll = m0[0] + (m1[0] - m0[0]) * t;
            let rl = m0[1] + (m1[1] - m0[1]) * t;
            let lr = m0[2] + (m1[2] - m0[2]) * t;
            let rr = m0[3] + (m1[3] - m0[3]) * t;
            let (pl, pr) = (l * ll + r * rl, l * lr + r * rr);
            out_l[j] += pl;
            out_r[j] += pr;
            // (Kept for the sends: the source is not needed again this quantum.)
            self.src[0][j] = (pl + pr) * 0.5;
        }
        // (Only the voices' and the world's buses have rooms: the music's has none to send to.)
        if route != PLACED || bus == EFFECTS as usize || bus > ROOMED {
            return;
        }
        for (size, (s0, s1)) in send.into_iter().enumerate() {
            if s0 == 0.0 && s1 == 0.0 {
                continue;
            }
            let into = &mut self.sends[(bus - 1) * ROOMS + size];
            for j in from..to {
                let t = j as f32 * step;
                into[j] += self.src[0][j] * (s0 + (s1 - s0) * t);
            }
        }
    }
}

/// A `StereoPannerNode`'s gains at `pan`: left from left, left from right, right from left, right from right (a
/// mono sound uses the first column: left from it, right from it).
fn pan_matrix(pan: f32, stereo: bool) -> [f32; 4] {
    let pan = pan.clamp(-1.0, 1.0);
    let half = std::f32::consts::FRAC_PI_2;
    if !stereo {
        let x = (pan + 1.0) / 2.0;
        return [(x * half).cos(), 0.0, (x * half).sin(), 0.0];
    }
    if pan <= 0.0 {
        let x = pan + 1.0;
        [1.0, (x * half).cos(), 0.0, (x * half).sin()]
    } else {
        [(pan * half).cos(), 0.0, (pan * half).sin(), 1.0]
    }
}

/// The low-pass's coefficients as a `BiquadFilterNode` computes them, `Q` -3.01 dB (flat), as
/// `sound::node_filter` does: b0, b1, b2, a1, a2 over a0.
fn lowpass(frequency: f64, rate: f64) -> [f32; 5] {
    let w = 2.0 * std::f64::consts::PI * frequency.min(rate / 2.0) / rate;
    let (c, s) = (w.cos(), w.sin());
    // 2 · 10^(-3.01 / 20).
    let alpha = s / 1.414_262_401_362_602_2;
    let a0 = 1.0 + alpha;
    let edge = (1.0 - c) / 2.0;
    [
        (edge / a0) as f32,
        (2.0 * edge / a0) as f32,
        (edge / a0) as f32,
        (-2.0 * c / a0) as f32,
        ((1.0 - alpha) / a0) as f32,
    ]
}

/// The worklet's exports: the one engine, a zeroed static (in `.bss`, inside the fixed memory).
#[cfg(target_arch = "wasm32")]
mod exports {
    use super::*;
    use std::cell::UnsafeCell;

    struct One(UnsafeCell<Engine>);
    // SAFETY: the worklet runs the module on one thread.
    unsafe impl Sync for One {}
    // SAFETY: every field is numbers, bools or arrays of them, all valid as zeros.
    static ENGINE: One = One(UnsafeCell::new(unsafe {
        std::mem::MaybeUninit::zeroed().assume_init()
    }));

    fn e() -> &'static mut Engine {
        // SAFETY: one thread, and each export takes the reference only for its own call.
        unsafe { &mut *ENGINE.0.get() }
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn init(rate: f32) {
        e().init(rate);
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cmd_ptr() -> *mut Record {
        e().cmd.as_mut_ptr()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn cmd_cap() -> u32 {
        CMDS as u32
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn out_ptr() -> *const f32 {
        e().out.as_ptr()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn copy_ptr() -> *const u32 {
        e().copy.as_ptr()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn stats_ptr() -> *const i32 {
        e().stats.as_ptr()
    }

    #[unsafe(no_mangle)]
    pub extern "C" fn process(n: u32, spent: f32) {
        e().process(n, spent);
    }
}

#[cfg(test)]
mod tests;
