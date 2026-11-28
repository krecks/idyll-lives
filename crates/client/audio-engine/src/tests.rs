//! The engine driven as the worklet's processor drives it: records in, a quantum out, the asked copy done.

use super::*;
use std::f32::consts::FRAC_PI_4;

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

    /// A sound into the stage and its upload queued (planar channels).
    fn upload(&mut self, buf: u16, channels: &[&[f32]]) {
        let at = self.stage.len() as u32;
        for c in channels {
            self.stage.extend_from_slice(c);
        }
        self.pending.push(wire::upload(
            buf,
            at,
            channels[0].len() as u32,
            channels.len() as u32,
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
        if len == 0 {
            let out = self.e.out();
            return (out[..Q].to_vec(), out[Q..].to_vec());
        }
        let off = dst.wrapping_sub(self.e.arena_base()) as usize;
        let (src, len) = (src as usize, len as usize);
        let from = self.stage[src..src + len].to_vec();
        self.e.arena()[off..off + len].copy_from_slice(&from);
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

#[test]
fn a_blip_starts_on_its_frame_panned_to_the_middle() {
    let mut rig = Rig::new();
    let blip = noise(1000, 7);
    rig.upload(3, &[&blip]);
    rig.send(wire::play(0, 3, false, 300, 1.0));
    let (l, r) = rig.run(12);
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
}

#[test]
fn a_stereo_loop_wraps_at_its_gain() {
    let mut rig = Rig::new();
    let (a, b) = (noise(200, 3), noise(200, 9));
    rig.upload(1, &[&a, &b]);
    rig.send(wire::play(5, 1, true, 0, 0.5));
    let (l, r) = rig.run(6);
    // The first quantum waits for the upload (copied after it), then the loop runs from its start.
    for i in Q..l.len() {
        let k = (i - Q) % 200;
        assert!(near(l[i], a[k] * 0.5, 1e-6), "left {i}");
        assert!(near(r[i], b[k] * 0.5, 1e-6), "right {i}");
    }
    assert_eq!(rig.e.stats()[S_PLAYING], 1);
}

#[test]
fn the_low_pass_is_the_browsers() {
    let mut rig = Rig::new();
    let x = noise(2000, 11);
    rig.upload(0, &[&x]);
    rig.send(wire::play(0, 0, false, 1, 1.0));
    rig.send(wire::set(0, wire::CUTOFF, 2000.0, false));
    let (l, _) = rig.run(18);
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
    let x = noise(3000, 5);
    rig.upload(7, &[&irl, &irr]);
    rig.send(wire::room(1, 7));
    rig.upload(8, &[&x]);
    let start = 5 * Q as u32;
    rig.send(wire::play(2, 8, false, start, 1.0));
    rig.send(wire::set(2, wire::SEND + 1, 0.5, false));
    let (l, r) = rig.run(40);
    let g = FRAC_PI_4.cos();
    let s = start as usize;
    for i in s..l.len() {
        let t = i - s;
        let dry = if t < x.len() { x[t] * g } else { 0.0 };
        let (mut wl, mut wr) = (0.0f64, 0.0f64);
        for k in 0..irl.len().min(t + 1) {
            if t - k < x.len() {
                wl += x[t - k] as f64 * 0.5 * irl[k] as f64;
                wr += x[t - k] as f64 * 0.5 * irr[k] as f64;
            }
        }
        assert!(
            near(l[i], dry + wl as f32, 2e-3),
            "left {i}: {} vs {}",
            l[i],
            dry + wl as f32
        );
        assert!(near(r[i], dry + wr as f32, 2e-3), "right {i}");
    }
    assert_eq!(rig.e.stats()[S_PARTS_READY], 8);
}

#[test]
fn bad_records_are_counted_not_obeyed() {
    let mut rig = Rig::new();
    rig.send([99, 0, 0, 0]);
    rig.send(wire::play(500, 0, false, 0, 1.0));
    rig.send(wire::upload(2, 0, 10, 3));
    rig.send(wire::set(0, 42, 1.0, false));
    rig.send(wire::room(3, 0));
    rig.quantum();
    assert_eq!(rig.e.stats()[S_ERRORS], 5);
    assert_eq!(rig.e.stats()[S_PLAYING], 0);
}

#[test]
fn eased_settings_follow_set_target_at_time() {
    let mut rig = Rig::new();
    let one = vec![1.0f32; 2000];
    rig.upload(0, &[&one, &one]);
    rig.send(wire::play(0, 0, true, 0, 0.0));
    rig.send(wire::set(0, wire::GAIN, 1.0, true));
    let (l, _) = rig.run(400);
    // From its start (the quantum after the upload's): after 0.1 s (one time constant) about 63 % of the way,
    // after 0.5 s nearly there.
    let at = |s: f32| l[Q + (s * RATE) as usize];
    assert!(near(at(0.1), 0.632, 0.01), "{}", at(0.1));
    assert!(at(0.5) > 0.99);
}

/// GATE-4's load natively: 64 voices (looped, filtered, panned, all three sends) and the three rooms at their real
/// lengths, at 48 kHz. `cargo test -p audio-engine --release -- --ignored --nocapture`.
#[test]
#[ignore]
fn gate_4_load_natively() {
    let mut rig = Rig::new();
    for (i, size) in ["small", "medium", "large"].iter().enumerate() {
        let ir = sound::rooms::response(size, RATE as f64).unwrap();
        rig.upload(100 + i as u16, &[&ir.left, &ir.right]);
        rig.send(wire::room(i as u16, 100 + i as u16));
    }
    let x = noise(48000, 1);
    let (a, b) = (noise(48000, 2), noise(48000, 3));
    rig.upload(0, &[&x]);
    rig.upload(1, &[&a, &b]);
    for v in 0..64u16 {
        rig.send(wire::play(v, v % 2, true, 0, 0.01));
        rig.send(wire::set(v, wire::CUTOFF, 1800.0 + v as f32 * 100.0, false));
        rig.send(wire::set(v, wire::PAN, v as f32 / 32.0 - 1.0, false));
        rig.send(wire::set(
            v,
            wire::RATE,
            if v % 3 == 0 { 1.0 } else { 0.97 },
            false,
        ));
        for r in 0..3 {
            rig.send(wire::set(v, wire::SEND + r, 0.2, false));
        }
    }
    rig.run(200);
    let parts = rig.e.stats()[S_PARTS_READY];
    let t = std::time::Instant::now();
    let n = 3000;
    for q in 0..n {
        for v in 0..64u16 {
            rig.send(wire::set(
                v,
                wire::PAN,
                ((q + v as usize) % 100) as f32 / 50.0 - 1.0,
                true,
            ));
        }
        rig.quantum();
    }
    let us = t.elapsed().as_secs_f64() * 1e6 / n as f64;
    let budget = Q as f64 / RATE as f64 * 1e6;
    println!(
        "partitions {parts}; {us:.1} µs a quantum natively, {:.1} % of {budget:.0} µs",
        us / budget * 100.0
    );
}
