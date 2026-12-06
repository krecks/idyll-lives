//! The engine driven as the worklet's processor drives it: records in, a quantum out, the asked copy done.

use super::*;
use std::f32::consts::FRAC_PI_4;

mod space;

const RATE: f32 = 48000.0;

struct Rig {
    e: Box<Engine>,
    stage: Vec<f32>,
    pending: Vec<Record>,
}

impl Rig {
    fn new() -> Rig {
        Rig {
            e: Engine::boxed(RATE),
            stage: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// A sound into the stage and its upload queued (planar channels, at the context's rate).
    fn upload(&mut self, buf: u16, channels: &[&[f32]]) {
        self.upload_at(buf, channels, 0.0);
    }

    fn upload_at(&mut self, buf: u16, channels: &[&[f32]], rate: f32) {
        let at = self.stage.len() as u32;
        for c in channels {
            self.stage.extend_from_slice(c);
        }
        self.pending.push(wire::upload(
            buf,
            at,
            channels[0].len() as u32,
            channels.len() as u32,
            rate,
        ));
    }

    fn send(&mut self, r: Record) {
        self.pending.push(r);
    }

    /// One quantum, as the processor does it: (left, right).
    fn quantum(&mut self) -> (Vec<f32>, Vec<f32>) {
        let n = self.pending.len().min(CMDS);
        let records: Vec<Record> = self.pending.drain(..n).collect();
        self.e.cmd()[..n].copy_from_slice(&records);
        self.e.process(n as u32, -1.0);
        let [src, dst, len] = self.e.copy();
        if len > 0 {
            let off = dst.wrapping_sub(self.e.arena_base()) as usize;
            let (src, len) = (src as usize, len as usize);
            let from = self.stage[src..src + len].to_vec();
            self.e.arena()[off..off + len].copy_from_slice(&from);
        }
        let out = self.e.out();
        (out[..Q].to_vec(), out[Q..].to_vec())
    }

    fn run(&mut self, quanta: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (Vec::new(), Vec::new());
        for _ in 0..quanta {
            let (a, b) = self.quantum();
            l.extend(a);
            r.extend(b);
        }
        (l, r)
    }

    /// Quanta run until `n` uploads in all are in.
    fn settle(&mut self, n: i32) {
        while self.e.stats()[S_UPLOADS_DONE] < n {
            self.quantum();
        }
    }

    /// `frames` of output as they went into the limiter (its make-up taken off: right while under its threshold).
    fn take(&mut self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        let (l, r) = self.run(frames.div_ceil(Q));
        let m = self.e.makeup();
        let back = |c: Vec<f32>| c[..frames].iter().map(|v| v / m).collect::<Vec<f32>>();
        (back(l), back(r))
    }
}

fn noise(n: usize, seed: u32) -> Vec<f32> {
    let mut s = seed.max(1);
    (0..n)
        .map(|_| {
            s ^= s << 13;
            s ^= s >> 17;
            s ^= s << 5;
            s as f32 / u32::MAX as f32 * 2.0 - 1.0
        })
        .collect()
}

fn near(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

fn placed(voice: u16, buf: u16, bus: u32, looped: bool, start: u32) -> Record {
    wire::play(voice, buf, bus, wire::PLACED, looped, start, 0)
}

#[test]
fn a_blip_starts_on_its_frame_panned_to_the_middle() {
    let mut rig = Rig::new();
    let blip = noise(1000, 7);
    rig.upload(3, &[&blip]);
    rig.send(placed(0, 3, wire::WORLD, false, 300));
    let (l, r) = rig.take(12 * Q);
    let g = FRAC_PI_4.cos();
    for i in 0..l.len() {
        let want = if (300..1300).contains(&i) {
            blip[i - 300]
        } else {
            0.0
        };
        assert!(
            near(l[i], want * g, 1e-6),
            "left {i}: {} vs {}",
            l[i],
            want * g
        );
        assert!(near(r[i], want * FRAC_PI_4.sin(), 1e-6), "right {i}");
    }
    // A one-shot frees its voice when it ends.
    assert_eq!(rig.e.stats()[S_PLAYING], 0);
    assert_eq!(rig.e.stats()[S_STARTED], 1);
    assert_eq!(rig.e.stats()[S_ON], 0);
}

#[test]
fn a_stereo_loop_wraps_at_its_level() {
    let mut rig = Rig::new();
    let (a, b) = (noise(200, 3), noise(200, 9));
    rig.upload(1, &[&a, &b]);
    rig.send(placed(5, 1, wire::WORLD, true, 0));
    rig.send(wire::set(5, wire::LEVEL, 0.5, 0.0));
    let (l, r) = rig.take(6 * Q);
    // The first quantum waits for the upload (copied after it), then the loop runs from its start.
    for i in Q..l.len() {
        let k = (i - Q) % 200;
        assert!(near(l[i], a[k] * 0.5, 1e-6), "left {i}");
        assert!(near(r[i], b[k] * 0.5, 1e-6), "right {i}");
    }
    assert_eq!(rig.e.stats()[S_PLAYING], 1);
    assert_eq!(rig.e.stats()[S_ON], 1 << 5);
}

#[test]
fn the_low_pass_is_the_browsers() {
    let mut rig = Rig::new();
    let x = noise(2000, 11);
    rig.upload(0, &[&x]);
    rig.send(placed(0, 0, wire::WORLD, false, 1));
    rig.send(wire::set(0, wire::CUTOFF, 2000.0, 0.0));
    let (l, _) = rig.take(18 * Q);
    // (The voice starts with the quantum after the upload's: its start frame has passed by then.)
    let want = sound::node_filter(
        &x,
        RATE as f64,
        sound::Filter::Lowpass,
        2000.0,
        -3.01,
        false,
    );
    let g = FRAC_PI_4.cos();
    for (i, w) in want.iter().enumerate() {
        assert!(near(l[Q + i] / g, *w, 1e-4), "{i}: {} vs {w}", l[Q + i] / g);
    }
}

#[test]
fn a_room_convolves_as_the_sum_says() {
    let mut rig = Rig::new();
    let (irl, irr) = (noise(1000, 21), noise(1000, 22));
    // (Quiet enough to stay under the limiter's threshold.)
    let x: Vec<f32> = noise(3000, 5).iter().map(|v| v * 0.02).collect();
    rig.upload(7, &[&irl, &irr]);
    rig.send(wire::room(wire::WORLD, 1, 7, 0.5));
    rig.upload(8, &[&x]);
    let start = 5 * Q as u32;
    rig.send(placed(2, 8, wire::WORLD, false, start));
    rig.send(wire::set(2, wire::SEND + 1, 1.0, 0.0));
    let (l, r) = rig.take(40 * Q);
    // A mono sound in the middle: 0.71 a side, both sides added half each into the room.
    let g = FRAC_PI_4.cos();
    let s = start as usize;
    for i in s..l.len() {
        let t = i - s;
        let dry = if t < x.len() { x[t] * g } else { 0.0 };
        let (mut wl, mut wr) = (0.0f64, 0.0f64);
        for k in 0..irl.len().min(t + 1) {
            if t - k < x.len() {
                let into = x[t - k] as f64 * g as f64 * 0.5;
                wl += into * irl[k] as f64;
                wr += into * irr[k] as f64;
            }
        }
        assert!(
            near(l[i], dry + wl as f32, 5e-5),
            "left {i}: {} vs {}",
            l[i],
            dry + wl as f32
        );
        assert!(near(r[i], dry + wr as f32, 5e-5), "right {i}");
    }
    assert_eq!(rig.e.stats()[S_PARTS_READY], 8);
}

#[test]
fn a_room_left_quiet_adds_exact_zeros_and_comes_back() {
    let mut rig = Rig::new();
    let (irl, irr) = (noise(700, 31), noise(700, 32));
    let x: Vec<f32> = noise(400, 6).iter().map(|v| v * 0.05).collect();
    rig.upload(7, &[&irl, &irr]);
    rig.send(wire::room(wire::VOICES, 0, 7, 1.0));
    rig.upload(8, &[&x]);
    rig.settle(2);
    rig.run(2);
    rig.send(placed(0, 8, wire::VOICES, false, 0));
    rig.send(wire::set(0, wire::SEND, 1.0, 0.0));
    let (first, _) = rig.take(30 * Q);
    // Past the sound and its room's tail, next to nothing (the transforms' rounding); once the room has been quiet
    // as long as its response (6 partitions) and a quantum, nothing at all: it stops working.
    assert!(first[400 + 699..].iter().all(|&v| v.abs() < 1e-6));
    assert!(first[(4 + 7) * Q..].iter().all(|&v| v == 0.0));
    rig.send(placed(0, 8, wire::VOICES, false, 0));
    rig.send(wire::set(0, wire::SEND, 1.0, 0.0));
    let (again, _) = rig.take(30 * Q);
    for i in 0..again.len() {
        assert!(near(again[i], first[i], 1e-6), "{i}");
    }
}

#[test]
fn routes_buses_and_their_gains() {
    let mut rig = Rig::new();
    let x = vec![0.25f32; 4 * Q];
    rig.upload(0, &[&x]);
    rig.settle(1);
    // Straight in, a mono sound on both sides; panned hard left; placed and through the world's distance.
    rig.send(wire::play(0, 0, wire::EFFECTS, wire::DIRECT, true, 0, 0));
    rig.send(wire::mix(wire::BUS_GAIN + wire::EFFECTS, 0.5, 0.0));
    let (l, r) = rig.take(Q);
    assert!(l.iter().chain(&r).all(|&v| near(v, 0.125, 1e-7)));
    rig.send(wire::stop(0));
    rig.send(wire::play(1, 0, wire::WORLD, wire::PANNED, true, 0, 0));
    rig.send(wire::set(1, wire::PAN, -1.0, 0.0));
    rig.send(wire::mix(wire::DISTANCE_GAIN, 0.1, 0.0));
    let (l, r) = rig.take(Q);
    // (Panned straight into the bus: the distance is not on it.)
    assert!(l.iter().all(|&v| near(v, 0.25, 1e-7)) && r.iter().all(|&v| v.abs() < 1e-7));
    rig.send(wire::stop(1));
    rig.send(placed(2, 0, wire::WORLD, true, 0));
    rig.send(wire::mix(wire::BUS_GAIN + wire::WORLD, 0.5, 0.0));
    let (l, _) = rig.take(Q);
    assert!(
        l.iter()
            .all(|&v| near(v, 0.25 * FRAC_PI_4.cos() * 0.1 * 0.5, 1e-7))
    );
    // The master after the limiter.
    rig.send(wire::mix(wire::MASTER, 0.0, 0.0));
    let (l, _) = rig.take(Q);
    assert!(l.iter().all(|&v| v == 0.0));
}

#[test]
fn a_sound_made_at_another_rate_plays_at_its_own_pace_from_its_offset() {
    let mut rig = Rig::new();
    // A ramp made at 24 kHz plays at half a frame a frame here, from 100 frames in.
    let x: Vec<f32> = (0..1000).map(|i| i as f32 / 1000.0).collect();
    rig.upload_at(0, &[&x], 24000.0);
    rig.settle(1);
    rig.send(wire::play(0, 0, wire::EFFECTS, wire::DIRECT, false, 0, 100));
    let (l, _) = rig.take(2 * Q);
    for (i, v) in l.iter().enumerate() {
        assert!(
            near(*v, (100.0 + i as f32 * 0.5) / 1000.0, 1e-6),
            "{i}: {v}"
        );
    }
}

#[test]
fn the_world_gives_way_while_a_voice_speaks() {
    let mut rig = Rig::new();
    let one = vec![0.1f32; 2000];
    let clip = vec![0.0f32; 24000];
    rig.upload(0, &[&one, &one]);
    rig.upload(1, &[&clip]);
    rig.settle(2);
    rig.send(wire::play(0, 0, wire::WORLD, wire::PANNED, true, 0, 0));
    rig.run(4);
    assert_eq!(rig.e.stats()[S_DUCK], 1_000_000);
    rig.send(placed(1, 1, wire::VOICES, false, 0));
    // Down with a time constant of 80 / 3 ms: after it 63 % of the way to half.
    let tau = (0.08 / 3.0 * RATE) as usize;
    let (l, _) = rig.take(tau + Q);
    assert_eq!(rig.e.stats()[S_SPEAKING], 1);
    assert!(near(l[tau], 0.1 * (1.0 - 0.632 * 0.5), 0.002), "{}", l[tau]);
    // The clip ends after half a second; back up over 500 / 3 ms.
    rig.take((0.5 * RATE) as usize - tau - Q);
    rig.run(1);
    assert_eq!(rig.e.stats()[S_SPEAKING], 0);
    let tau = (0.5 / 3.0 * RATE) as usize;
    let (l, _) = rig.take(tau + Q);
    assert!(l[tau] > 0.1 * 0.78 && l[tau] < 0.1 * 0.9, "{}", l[tau]);
    let (l, _) = rig.take(RATE as usize);
    assert!(near(l[l.len() - 1], 0.1, 1e-4));
    assert!(rig.e.stats()[S_DUCK] > 999_000);
}

#[test]
fn the_limiter_holds_the_sum_near_its_threshold() {
    let mut rig = Rig::new();
    let n = 4800;
    let tone: Vec<f32> = (0..n)
        .map(|i| (i as f32 * std::f32::consts::TAU * 10.0 / n as f32).sin())
        .collect();
    rig.upload(0, &[&tone, &tone]);
    rig.settle(1);
    // Under the threshold only the make-up: +1.71 dB (Chrome's compressor's).
    let makeup_db = 20.0 * rig.e.makeup().log10();
    assert!(near(makeup_db, 1.71, 0.01), "{makeup_db}");
    rig.send(wire::play(0, 0, wire::EFFECTS, wire::DIRECT, true, 0, 0));
    rig.send(wire::set(0, wire::LEVEL, 0.5, 0.0));
    let (l, _) = rig.run(40);
    let peak = |c: &[f32]| c.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    assert!(near(peak(&l), 0.5 * rig.e.makeup(), 1e-5));
    assert_eq!(rig.e.stats()[S_LIMIT], 0);
    // Four times full scale (+12 dB): held to the threshold plus a twentieth of the rest, plus the make-up.
    rig.send(wire::set(0, wire::LEVEL, 4.0, 0.0));
    let (l, _) = rig.run(400);
    let got = 20.0 * peak(&l[l.len() - n..]).log10();
    let want = -3.0 + 15.0 / 20.0 + makeup_db;
    assert!((got - want).abs() < 0.5, "{got} dB vs {want}");
    assert!(rig.e.stats()[S_LIMIT] > 1000, "{}", rig.e.stats()[S_LIMIT]);
    // It lets go within a couple of seconds (a release of a quarter of one).
    rig.send(wire::set(0, wire::LEVEL, 0.1, 0.0));
    rig.run((RATE as usize * 2).div_ceil(Q));
    assert_eq!(rig.e.stats()[S_LIMIT], 0);
}

#[test]
fn freed_buffers_give_their_room_back() {
    let mut rig = Rig::new();
    let big = vec![0.5f32; ARENA / 2];
    rig.upload(0, &[&big]);
    rig.upload(1, &[&big]);
    // The arena is full: a third does not fit…
    rig.upload(2, &[&[0.0; 10]]);
    // (Counted done in its turn, so a producer freeing its stage by the count stays in step.)
    rig.settle(3);
    assert_eq!(rig.e.stats()[S_ERRORS], 1);
    rig.send(placed(0, 0, wire::WORLD, true, 0));
    rig.quantum();
    assert_eq!(rig.e.stats()[S_PLAYING], 1);
    // …until one is freed: its voice stops and its room is used again.
    rig.send(wire::free(0));
    let small = noise(300, 4);
    rig.upload(2, &[&small]);
    rig.settle(4);
    assert_eq!(rig.e.stats()[S_PLAYING], 0);
    assert_eq!(rig.e.stats()[S_ARENA_USED], (ARENA / 2 + 300) as i32);
    rig.send(wire::play(3, 2, wire::EFFECTS, wire::DIRECT, false, 0, 0));
    let (l, _) = rig.take(3 * Q);
    for i in 0..300 {
        assert!(near(l[i], small[i], 1e-6), "{i}");
    }
}

#[test]
fn bad_records_are_counted_not_obeyed() {
    let mut rig = Rig::new();
    rig.send([99, 0, 0, 0]);
    rig.send(placed(500, 0, wire::WORLD, false, 0));
    rig.send(wire::play(0, 0, 3, wire::PLACED, false, 0, 0));
    rig.send(wire::upload(2, 0, 10, 3, 0.0));
    rig.send(wire::set(0, 42, 1.0, 0.0));
    rig.send(wire::set(0, wire::GAIN, f32::NAN, 0.0));
    rig.send(wire::mix(9, 1.0, 0.0));
    rig.send(wire::room(wire::EFFECTS, 0, 0, 1.0));
    rig.quantum();
    assert_eq!(rig.e.stats()[S_ERRORS], 8);
    assert_eq!(rig.e.stats()[S_PLAYING], 0);
}

#[test]
fn eased_settings_follow_set_target_at_time() {
    let mut rig = Rig::new();
    let one = vec![1.0f32; 2000];
    rig.upload(0, &[&one, &one]);
    rig.send(wire::play(0, 0, wire::EFFECTS, wire::DIRECT, true, 0, 0));
    rig.send(wire::set(0, wire::LEVEL, 0.0, 0.0));
    rig.send(wire::set(0, wire::LEVEL, 0.5, 0.1));
    let (l, _) = rig.take(400 * Q);
    // From its start (the quantum after the upload's): after 0.1 s (one time constant) about 63 % of the way,
    // after 0.5 s nearly there; each setting its own time constant.
    let at = |s: f32| l[Q + (s * RATE) as usize];
    assert!(near(at(0.1), 0.5 * 0.632, 0.005), "{}", at(0.1));
    assert!(at(0.5) > 0.495);
    rig.send(wire::set(0, wire::LEVEL, 0.0, 0.25));
    let (l, _) = rig.take(200 * Q);
    let at = l[(0.25 * RATE) as usize];
    assert!(near(at, 0.5 * 0.368, 0.005), "{at}");
}

/// GATE-4's load natively on the whole graph: 64 voices (looped, filtered, panned, all three sends), 48 on the
/// world's bus and 16 on the voices', both spaces' three rooms at their real lengths, the distance's filter, the
/// duck and the limiter at work, at 48 kHz. `cargo test -p audio-engine --release -- --ignored --nocapture`.
#[test]
#[ignore]
fn gate_4_load_natively() {
    let mut rig = Rig::new();
    for (i, size) in ["small", "medium", "large"].iter().enumerate() {
        let ir = sound::rooms::response(size, RATE as f64).unwrap();
        rig.upload(100 + i as u16, &[&ir.left, &ir.right]);
        for bus in [wire::VOICES, wire::WORLD] {
            rig.send(wire::room(bus, i as u16, 100 + i as u16, 0.2));
        }
    }
    let x = noise(48000, 1);
    let (a, b) = (noise(48000, 2), noise(48000, 3));
    rig.upload(0, &[&x]);
    rig.upload(1, &[&a, &b]);
    rig.settle(5);
    rig.send(wire::mix(wire::DISTANCE_CUTOFF, 6000.0, 0.0));
    rig.send(wire::mix(wire::DISTANCE_GAIN, 0.7, 0.0));
    for v in 0..64u16 {
        let bus = if v < 48 { wire::WORLD } else { wire::VOICES };
        rig.send(placed(v, v % 2, bus, true, 0));
        rig.send(wire::set(v, wire::LEVEL, 0.2, 0.0));
        rig.send(wire::set(v, wire::CUTOFF, 1800.0 + v as f32 * 100.0, 0.0));
        rig.send(wire::set(v, wire::PAN, v as f32 / 32.0 - 1.0, 0.0));
        rig.send(wire::set(
            v,
            wire::RATE,
            if v % 3 == 0 { 1.0 } else { 0.97 },
            0.0,
        ));
        for r in 0..3 {
            rig.send(wire::set(v, wire::SEND + r, 0.5, 0.0));
        }
    }
    rig.run(200);
    let parts = rig.e.stats()[S_PARTS_READY];
    let t = std::time::Instant::now();
    let n = 3000;
    for q in 0..n {
        for v in 0..64u16 {
            let pan = ((q + v as usize) % 100) as f32 / 50.0 - 1.0;
            rig.send(wire::set(v, wire::PAN, pan, 0.1));
            rig.send(wire::set(v, wire::CUTOFF, 2000.0 + pan * 1000.0, 0.1));
            rig.send(wire::set(v, wire::GAIN, 0.8 + pan * 0.1, 0.1));
        }
        rig.send(wire::mix(
            wire::DISTANCE_CUTOFF,
            6000.0 + (q % 7) as f32 * 100.0,
            0.1,
        ));
        rig.quantum();
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
    let budget = Q as f64 / RATE as f64 * 1e6;
    let s = rig.e.stats();
    println!(
        "partitions {parts}; {us:.1} µs a quantum natively, {:.1} % of {budget:.0} µs; speaking {}, duck {}, limiter {} cB",
        us / budget * 100.0,
        s[S_SPEAKING],
        s[S_DUCK],
        s[S_LIMIT],
    );
}
