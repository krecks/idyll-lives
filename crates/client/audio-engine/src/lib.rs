//! The mixer in the audio worklet (RUST-PLAN.md 1.1, 1.2, 5; AU-01's spike, AU-02 the whole graph): plain
//! `extern "C"` exports, no wasm-bindgen (the worklet scope has no `TextDecoder`), memory fixed at 64 MB
//! (`build.rs`), nothing allocated: every buffer is in the one `Engine`, a zeroed static.
//!
//! Each quantum the generated processor (`cargo client-loader`'s worklet template) copies the ring's new records
//! to `cmd_ptr` with one `set`, calls `process`, copies the two channels out of `out_ptr`, does the one copy
//! `copy_ptr` asks for (a slice of a sound from the stage into the arena, under `BUDGET`), and the stats out of
//! `stats_ptr` into the ring's header.
//!
//! The graph so far: per voice resample (linear), low-pass (the `BiquadFilterNode`'s maths), gain, equal-power pan
//! (`StereoPannerNode`'s), three sends; three rooms' convolvers; master gain. Settings ease by `setTargetAtTime`'s
//! curve, a step a quantum, ramped within it. AU-02 adds the buses, distance filter, duck and limiter.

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
pub const ROOMS: usize = 3;
/// Floats copied from the stage a quantum (64 KB: a 30 s stereo piece at 48 kHz in about half a second).
pub const BUDGET: u32 = 16384;
/// A room's partitions transformed a quantum.
pub const PREPARE: u32 = 16;
/// `setTargetAtTime`'s time constant for eased settings (`space.ts` `EASE / 3`).
const TAU: f64 = 0.1;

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
/// From here, quanta by time: bucket `i` holds those under `(i + 1) * HIST_US` µs; the last, the rest.
pub const S_HIST: usize = 16;
pub const HIST_US: f32 = 25.0;

#[derive(Clone, Copy)]
struct Buf {
    used: bool,
    /// Where in the arena, its frames and channels (planar), floats copied in, and where it waits in the stage.
    at: u32,
    frames: u32,
    channels: u32,
    filled: u32,
    stage: u32,
}

impl Buf {
    fn floats(&self) -> u32 {
        self.frames * self.channels
    }

    fn ready(&self) -> bool {
        self.used && self.filled == self.floats()
    }
}

/// A setting easing to its target, a step a quantum.
#[derive(Clone, Copy)]
struct Ease {
    now: f32,
    to: f32,
}

impl Ease {
    fn jump(&mut self, v: f32) {
        self.now = v;
        self.to = v;
    }

    /// The quantum's start and end values.
    fn step(&mut self, k: f32) -> (f32, f32) {
        let from = self.now;
        self.now += (self.to - self.now) * k;
        if (self.now - self.to).abs() < 1e-6 {
            self.now = self.to;
        }
        (from, self.now)
    }
}

#[derive(Clone, Copy)]
struct Voice {
    on: bool,
    looped: bool,
    buf: u32,
    /// The frame it starts at (low 32 bits); 0: at once.
    start: u32,
    pos: f64,
    gain: Ease,
    pan: Ease,
    rate: Ease,
    cutoff: Ease,
    send: [Ease; ROOMS],
    /// The low-pass: its corner as last set, off when at or over half the rate, its coefficients and its state a channel.
    corner: f32,
    open: bool,
    coef: [f32; 5],
    z: [[f32; 4]; 2],
}

pub struct Engine {
    rate: f32,
    ease: f32,
    frames: u64,
    peak: f32,
    spent_sum: f64,
    cmd: [Record; CMDS],
    out: [f32; 2 * Q],
    copy: [u32; 3],
    copying: u32,
    stats: [i32; STATS],
    bufs: [Buf; BUFS],
    queue: [u16; BUFS],
    queue_head: u32,
    queue_len: u32,
    arena_used: u32,
    voices: [Voice; VOICES],
    rooms: [Conv; ROOMS],
    room_ir: [u32; ROOMS],
    room_on: [bool; ROOMS],
    fft: Fft,
    master: Ease,
    left: [f32; Q],
    right: [f32; Q],
    src: [[f32; Q]; 2],
    sends: [[f32; Q]; ROOMS],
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
        self.ease = (1.0 - (-(Q as f64) / (rate as f64 * TAU)).exp()) as f32;
        self.fft.init();
        self.master.jump(1.0);
        self.stats[S_BUDGET] = (0.2 * Q as f32 / rate * 1e7) as i32;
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
        for r in 0..ROOMS {
            let b = self.bufs[self.room_ir[r] as usize];
            if self.room_on[r] && b.ready() && self.rooms[r].ready < self.rooms[r].total {
                let (at, n) = (b.at as usize, b.frames as usize);
                let (left, right) = self.arena[at..at + 2 * n].split_at(n);
                self.rooms[r].prepare(&self.fft, left, right, PREPARE);
            }
            parts += self.rooms[r].ready;
        }
        self.frames += Q as u64;
        let s = &mut self.stats;
        s[S_FRAMES_LO] = self.frames as u32 as i32;
        s[S_FRAMES_HI] = (self.frames >> 32) as i32;
        s[S_PARTS_READY] = parts as i32;
        s[S_ARENA_USED] = self.arena_used as i32;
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
        let ok = match c[0] & 0xff {
            UPLOAD => self.upload(a, c[1], c[2], c[3]),
            PLAY if a < VOICES && ((c[1] & 0xffff) as usize) < BUFS => {
                let gain = f32::from_bits(c[3]);
                let open = self.rate / 2.0;
                let v = &mut self.voices[a];
                *v = Voice {
                    on: true,
                    looped: c[1] >> 31 != 0,
                    buf: c[1] & 0xffff,
                    start: c[2],
                    pos: 0.0,
                    corner: -1.0,
                    z: [[0.0; 4]; 2],
                    ..*v
                };
                v.gain.jump(gain);
                v.pan.jump(0.0);
                v.rate.jump(1.0);
                v.cutoff.jump(open);
                for s in &mut v.send {
                    s.jump(0.0);
                }
                self.stats[S_STARTED] += 1;
                true
            }
            SET if a < VOICES => {
                let v = &mut self.voices[a];
                let value = f32::from_bits(c[2]);
                let ease = match c[1] {
                    GAIN => Some(&mut v.gain),
                    PAN => Some(&mut v.pan),
                    RATE => Some(&mut v.rate),
                    CUTOFF => Some(&mut v.cutoff),
                    s if s >= SEND && ((s - SEND) as usize) < ROOMS => {
                        Some(&mut v.send[(s - SEND) as usize])
                    }
                    _ => None,
                };
                if let Some(ease) = ease {
                    if c[3] != 0 {
                        ease.to = value;
                    } else {
                        ease.jump(value);
                    }
                }
                ease_ok(c[1])
            }
            STOP if a < VOICES => {
                self.voices[a].on = false;
                true
            }
            MASTER => {
                let gain = f32::from_bits(c[2]);
                if c[3] != 0 {
                    self.master.to = gain;
                } else {
                    self.master.jump(gain);
                }
                true
            }
            ROOM if a < ROOMS && (c[1] as usize) < BUFS => {
                self.room_ir[a] = c[1];
                self.room_on[a] = true;
                self.rooms[a].reset(self.bufs[c[1] as usize].frames);
                true
            }
            _ => false,
        };
        if !ok {
            self.stats[S_ERRORS] += 1;
        }
    }

    /// shortcut: the arena only grows (a buffer uploaded again takes new room), fine for a spike's few sounds;
    /// AU-02 frees and reuses.
    fn upload(&mut self, id: usize, stage: u32, frames: u32, channels: u32) -> bool {
        let floats = frames as u64 * channels as u64;
        if id >= BUFS
            || !(1..=2).contains(&channels)
            || self.arena_used as u64 + floats > ARENA as u64
            || self.queue_len as usize >= BUFS
        {
            return false;
        }
        self.bufs[id] = Buf {
            used: true,
            at: self.arena_used,
            frames,
            channels,
            filled: 0,
            stage,
        };
        self.arena_used += floats as u32;
        self.queue[((self.queue_head + self.queue_len) as usize) % BUFS] = id as u16;
        self.queue_len += 1;
        true
    }

    fn next_copy(&mut self) {
        while self.queue_len > 0 {
            let id = self.queue[self.queue_head as usize];
            let b = self.bufs[id as usize];
            let left = b.floats() - b.filled;
            if left == 0 {
                self.queue_head = (self.queue_head + 1) % BUFS as u32;
                self.queue_len -= 1;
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
        self.left = [0.0; Q];
        self.right = [0.0; Q];
        self.sends = [[0.0; Q]; ROOMS];
        let mut playing = 0;
        for v in 0..VOICES {
            if self.voices[v].on {
                playing += 1;
                self.voice(v);
            }
        }
        for r in 0..ROOMS {
            if self.room_on[r] {
                self.rooms[r].run(&self.fft, &self.sends[r], &mut self.left, &mut self.right);
            }
        }
        let (m0, m1) = self.master.step(self.ease);
        let mut peak = self.peak * 0.99;
        for i in 0..Q {
            let g = m0 + (m1 - m0) * (i as f32 / Q as f32);
            let (l, r) = (self.left[i] * g, self.right[i] * g);
            self.out[i] = l;
            self.out[Q + i] = r;
            peak = peak.max(l.abs()).max(r.abs());
        }
        self.peak = peak;
        let s = &mut self.stats;
        s[S_PEAK] = (peak * 1e6) as i32;
        s[S_PLAYING] = playing;
        s[S_BUFS_READY] = self.bufs.iter().filter(|b| b.ready()).count() as i32;
    }

    /// One voice's quantum, added into the mix and the sends.
    fn voice(&mut self, index: usize) {
        let k = self.ease;
        let frames = self.frames as u32;
        let half = self.rate / 2.0;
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
        let (g0, g1) = v.gain.step(k);
        let (p0, p1) = v.pan.step(k);
        let rate = v.rate.step(k).1 as f64;
        let corner = v.cutoff.step(k).1;
        let mut send = [(0.0, 0.0); ROOMS];
        for (s, e) in send.iter_mut().zip(&mut v.send) {
            *s = e.step(k);
        }
        if corner != v.corner {
            v.corner = corner;
            v.open = corner >= half;
            v.coef = lowpass(corner as f64, self.rate as f64);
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
                    v.pos -= n as f64;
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

        // Filtered, then gain and pan ramped across the quantum; the sends from the filtered sound's middle.
        if !v.open {
            for c in 0..b.channels as usize {
                let [b0, b1, b2, a1, a2] = v.coef;
                let [mut x1, mut x2, mut y1, mut y2] = v.z[c];
                for x in &mut self.src[c][from..to] {
                    let y = b0 * *x + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
                    x2 = x1;
                    x1 = *x;
                    y2 = y1;
                    y1 = y;
                    *x = y;
                }
                v.z[c] = [x1, x2, y1, y2];
            }
        }
        let m0 = pan_matrix(p0, stereo);
        let m1 = pan_matrix(p1, stereo);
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
            self.left[j] += l * ll + r * rl;
            self.right[j] += l * lr + r * rr;
        }
        for (r, (s0, s1)) in send.into_iter().enumerate() {
            if s0 == 0.0 && s1 == 0.0 {
                continue;
            }
            for j in from..to {
                let t = j as f32 * step;
                let g = (g0 + (g1 - g0) * t) * (s0 + (s1 - s0) * t);
                let mid = if stereo {
                    (self.src[0][j] + self.src[1][j]) * 0.5
                } else {
                    self.src[0][j]
                };
                self.sends[r][j] += mid * g;
            }
        }
    }
}

/// Whether `SET` names a setting.
fn ease_ok(setting: u32) -> bool {
    setting < SEND + ROOMS as u32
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

/// The low-pass's coefficients as a `BiquadFilterNode` computes them, `Q` -3.01 dB (flat; `space.ts`), as
/// `sound::node_filter` does: b0, b1, b2, a1, a2 over a0.
fn lowpass(frequency: f64, rate: f64) -> [f32; 5] {
    let w = 2.0 * std::f64::consts::PI * frequency.min(rate / 2.0) / rate;
    let (c, s) = (w.cos(), w.sin());
    let alpha = s / (2.0 * 10f64.powf(-3.01 / 20.0));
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
