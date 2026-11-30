//! The producer's tests run against the real engine, as the worklet's processor drives it: the records the
//! directors write go through a ring into `audio_engine::Engine`, a quantum at a time.

use crate::commands::{Mixer, Port};
use crate::made::Inline;
use crate::wire::Record;
use audio_engine::{CMDS, Engine, Q, S_ERRORS};
use std::collections::VecDeque;

pub const RATE: f32 = 48000.0;
pub const RING: usize = 4096;

pub struct Native {
    pub e: Box<Engine>,
    stage: Vec<f32>,
    ring: VecDeque<Record>,
    pub latency: f64,
    /// Everything the directors wrote, in order.
    pub log: Vec<Record>,
}

impl Native {
    pub fn new() -> Native {
        Native {
            e: Engine::boxed(RATE),
            stage: vec![0.0; crate::commands::STAGE_FLOATS],
            ring: VecDeque::new(),
            latency: 0.0,
            log: Vec::new(),
        }
    }

    /// One quantum, as the processor makes it: the records in, a quantum out, the asked copy done.
    pub fn quantum(&mut self) -> (Vec<f32>, Vec<f32>) {
        let n = self.ring.len().min(CMDS);
        let records: Vec<Record> = self.ring.drain(..n).collect();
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

    pub fn errors(&self) -> i32 {
        self.e.stats()[S_ERRORS]
    }
}

impl Port for Native {
    fn push(&mut self, records: &[Record]) -> usize {
        let n = records.len().min(RING - self.ring.len());
        self.ring.extend(&records[..n]);
        self.log.extend_from_slice(&records[..n]);
        n
    }

    fn put(&mut self, at: usize, channels: &[&[f32]]) {
        let mut at = at;
        for c in channels {
            self.stage[at..at + c.len()].copy_from_slice(c);
            at += c.len();
        }
    }

    fn stats(&self) -> [i32; 64] {
        *self.e.stats()
    }

    fn rate(&self) -> f32 {
        RATE
    }

    fn latency(&self) -> f64 {
        self.latency
    }
}

pub type Rig = Mixer<Native, Inline>;

pub fn rig() -> Rig {
    Mixer::new(Native::new(), Inline::default())
}

/// `n` quanta, a tick (`pump`) before each, the two channels joined.
pub fn run(m: &mut Rig, quanta: usize) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (Vec::new(), Vec::new());
    for _ in 0..quanta {
        m.pump();
        let (a, b) = m.port.quantum();
        l.extend(a);
        r.extend(b);
    }
    (l, r)
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}
