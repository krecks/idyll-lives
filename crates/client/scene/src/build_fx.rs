//! Build effects and the particle simulation: a port of web/src/render/shared/buildFx.ts (W0-069).
//!
//! `ParticleSim` is ported from Babylon.js 9.30's CPU particle system (`thinParticleSystem.ts`: its creation and update
//! queues, gradients and random draws). Changed for Idyll Lives: only what the game's sparkles and dust use, on the
//! game's own particle records.
//! Babylon.js: Copyright 2023 The Babylon.js team, under the Apache License 2.0; its licence and notice are in
//! crates/tools/texts/Babylon.js-LICENSE and Babylon.js-NOTICE, and in a build's THIRD-PARTY-LICENSES.txt.
//!
//! Buy-mode feedback in the world, engine-neutral: a ring that spreads over the footprint, sparkles for new and upgraded
//! furniture, dust for walls going up or coming down and a puff for things sold; and the "pop" that springs newly placed
//! furniture into place (its instance matrix is scaled for a moment). Everything is pooled and costs nothing when idle.
//!
//! - `BuildEffectsCore`: which effect plays what (`play`), the rings' pool and how they spread and fade, the pops'
//!   spring, and the bursts the particles start in (`Bursts`). An engine (a `BuildEffectsHost`) says how a ring is
//!   drawn, how particles are emitted and how a popped instance goes up.
//! - The particles: a CPU particle system set up as the game's sparkles and dust need (`SPARKLES`, `DUST`).
//!   `ParticleSim` is the ported simulation, step for step (the original's creation and update queues, in their order,
//!   drawing the same random numbers in the same order).

use std::collections::VecDeque;

use client_base::render_types::{BuildEffect, BuildEffectKind};

/// Seconds a ring takes to spread and fade.
pub const RING_TIME: f64 = 0.65;
/// Rings at most (the oldest is taken again).
pub const RING_POOL: usize = 8;
/// Seconds the pop takes to settle.
pub const POP_TIME: f64 = 0.6;
/// Rings lie this far (m) above the floor.
pub const RING_LIFT: f64 = 0.045;

/// A ring's colour per effect (sRGB, drawn as it is: unlit).
pub const RING_COLORS: [(BuildEffectKind, &str); 5] = [
    (BuildEffectKind::Place, "#FFC94D"),
    (BuildEffectKind::Upgrade, "#FFB020"),
    (BuildEffectKind::Sell, "#D9DEE8"),
    (BuildEffectKind::Build, "#F1E3C8"),
    (BuildEffectKind::Remove, "#E8D9D3"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParticleKind {
    Sparkle,
    Dust,
}

/// One ring of the pool: where it lies (world space), how big it spreads, and how far it is.
#[derive(Clone, Debug, PartialEq)]
pub struct RingState {
    pub kind: BuildEffectKind,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    /// The footprint's larger side (tiles).
    pub size: f64,
    pub age: f64,
    /// As drawn now: its width (m, a square), its alpha (the whole ring's opacity), and whether it's drawn.
    pub scale: f64,
    pub alpha: f64,
    pub on: bool,
}

/// What a pop needs of a placed object's instance: where its matrix lives (16 floats at `index * 16`).
pub trait PopInstance {
    fn matrices(&mut self) -> &mut [f32];
    fn index(&self) -> usize;
}

/// Particles still to emit inside a box (world space).
#[derive(Clone, Debug)]
struct Burst {
    x0: f64,
    y0: f64,
    z0: f64,
    x1: f64,
    y1: f64,
    z1: f64,
    left: i64,
}

/// The bursts queued on a particle system, in order: each new particle starts in the first one with particles left
/// (the original's `startPositionFunction`), three random numbers for x, y and z.
#[derive(Default)]
pub struct Bursts {
    queue: VecDeque<Burst>,
}

impl Bursts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Queues `count` particles inside the effect's footprint, between heights `y0` and `y1` above its floor.
    pub fn add(&mut self, fx: &BuildEffect, count: usize, y0: f64, y1: f64) {
        let base = fx.y.unwrap_or(0.0);
        self.queue.push_back(Burst {
            x0: fx.x,
            y0: base + y0,
            z0: fx.z,
            x1: fx.x + fx.w,
            y1: base + y1,
            z1: fx.z + fx.d,
            left: count as i64,
        });
    }

    /// Where the next particle starts (`out` x, y, z; far below the world if nothing is queued).
    pub fn start(&mut self, out: &mut [f64; 3], rng: &mut dyn FnMut() -> f64) {
        while self.queue.front().is_some_and(|b| b.left <= 0) {
            self.queue.pop_front();
        }
        let Some(b) = self.queue.front_mut() else {
            *out = [0.0, -50.0, 0.0];
            return;
        };
        b.left -= 1;
        out[0] = b.x0 + rng() * (b.x1 - b.x0);
        out[1] = b.y0 + rng() * (b.y1 - b.y0);
        out[2] = b.z0 + rng() * (b.z1 - b.z0);
    }
}

struct Pop<T: PopInstance> {
    target: T,
    base: Vec<f32>,
    age: f64,
}

/// How an engine draws the effects (the abstract methods of `BuildEffectsCore`). `T`: its placed objects' instances.
pub trait BuildEffectsHost<T: PopInstance> {
    /// A ring starts in slot `slot` (made the first time it's used, `rings[slot]` is new): its colour and place are set.
    fn place_ring(&mut self, slot: usize, ring: &mut RingState);
    /// A ring in slot `slot` spread on (`ring.scale`, `ring.alpha`), or is done (`ring.on` false).
    fn draw_ring(&mut self, slot: usize, ring: &mut RingState);
    /// `count` particles of `kind` inside the effect's footprint, between heights `y0` and `y1` above its floor.
    fn emit(&mut self, kind: ParticleKind, fx: &BuildEffect, count: usize, y0: f64, y1: f64);
    /// A pop wrote its instance's matrix: it goes up (with its moving parts).
    fn pop_written(&mut self, target: &mut T);
}

/// The effects' state and timing; an engine (`H`) draws it. `T`: its placed objects' instances (with their draws),
/// `play`ed and `pop`ped from the renderer's `buildEffect`, `update`d each game frame.
pub struct BuildEffectsCore<T: PopInstance, H: BuildEffectsHost<T>> {
    /// The rings' pool (`RING_POOL` at most), each drawn by the engine in its slot.
    pub rings: Vec<RingState>,
    pops: Vec<Pop<T>>,
    /// Reduce motion: rings fade where they are (no spreading), no sparkles or dust, no pop.
    pub reduced_motion: bool,
    pub host: H,
}

impl<T: PopInstance, H: BuildEffectsHost<T>> BuildEffectsCore<T, H> {
    pub fn new(host: H) -> Self {
        Self {
            rings: Vec::new(),
            pops: Vec::new(),
            reduced_motion: false,
            host,
        }
    }

    pub fn play(&mut self, fx: &BuildEffect) {
        let cx = fx.x + fx.w / 2.0;
        let cz = fx.z + fx.d / 2.0;
        let size = fx.w.max(fx.d);
        let y = fx.y.unwrap_or(0.0);
        if self.reduced_motion {
            if matches!(
                fx.kind,
                BuildEffectKind::Place | BuildEffectKind::Upgrade | BuildEffectKind::Sell
            ) {
                self.ring(fx.kind, cx, cz, size, y);
            }
            return;
        }
        match fx.kind {
            BuildEffectKind::Place | BuildEffectKind::Upgrade => {
                self.ring(fx.kind, cx, cz, size, y);
                let up = fx.kind == BuildEffectKind::Upgrade;
                self.host.emit(
                    ParticleKind::Sparkle,
                    fx,
                    if up { 56 } else { 40 },
                    0.15,
                    if up { 1.2 } else { 0.7 },
                );
            }
            BuildEffectKind::Sell => {
                self.ring(fx.kind, cx, cz, size, y);
                self.host.emit(ParticleKind::Dust, fx, 22, 0.05, 0.4);
                // A little glitter: the money comes back.
                self.host.emit(ParticleKind::Sparkle, fx, 12, 0.3, 0.8);
            }
            // Walls going up or coming down: dust all along their height.
            _ => self.host.emit(ParticleKind::Dust, fx, 7, 0.05, 2.2),
        }
    }

    /// Springs a just-placed object into place: it grows from nothing, overshoots and settles.
    pub fn pop(&mut self, mut target: T) {
        if self.reduced_motion {
            return;
        }
        let o = target.index() * 16;
        let m = target.matrices();
        if o + 16 > m.len() {
            return;
        }
        let base = m[o..o + 16].to_vec();
        self.pops.push(Pop {
            target,
            base,
            age: 0.0,
        });
        let last = self.pops.len() - 1;
        write_pop(&mut self.host, &mut self.pops[last], 0.0);
    }

    /// Forgets pops of a world that was rebuilt (its buffers are gone).
    pub fn clear_pops(&mut self) {
        self.pops.clear();
    }

    pub fn busy(&self) -> bool {
        if !self.pops.is_empty() {
            return true;
        }
        self.rings.iter().any(|r| r.age < RING_TIME)
    }

    pub fn update(&mut self, dt_ms: f64) {
        let dt = dt_ms.min(50.0) / 1000.0;
        for slot in 0..self.rings.len() {
            let r = &mut self.rings[slot];
            if r.age >= RING_TIME {
                continue;
            }
            r.age += dt;
            let t = (r.age / RING_TIME).min(1.0);
            let ease = if self.reduced_motion {
                1.0
            } else {
                1.0 - libm::pow(1.0 - t, 3.0)
            };
            r.scale = r.size * (0.55 + 0.95 * ease) + 0.4;
            r.alpha = libm::pow(1.0 - t, 1.6);
            if t >= 1.0 {
                r.on = false;
            }
            self.host.draw_ring(slot, r);
        }
        for i in (0..self.pops.len()).rev() {
            let p = &mut self.pops[i];
            p.age += dt;
            let done = p.age >= POP_TIME;
            let age = if done { POP_TIME } else { p.age };
            write_pop(&mut self.host, p, age);
            if done {
                self.pops.remove(i);
            }
        }
    }

    /// A ring from the pool (a free one, a new one, or the oldest), started over the footprint's middle.
    fn ring(&mut self, kind: BuildEffectKind, cx: f64, cz: f64, size: f64, y: f64) {
        let slot = match self.rings.iter().position(|r| r.age >= RING_TIME) {
            Some(slot) => slot,
            None if self.rings.len() >= RING_POOL => {
                let mut oldest = 0;
                for i in 1..self.rings.len() {
                    if !(self.rings[oldest].age > self.rings[i].age) {
                        oldest = i;
                    }
                }
                oldest
            }
            None => {
                self.rings.push(RingState {
                    kind,
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                    size: 1.0,
                    age: RING_TIME,
                    scale: 1.0,
                    alpha: 1.0,
                    on: false,
                });
                self.rings.len() - 1
            }
        };
        let ring = &mut self.rings[slot];
        ring.kind = kind;
        ring.x = cx;
        ring.y = y + RING_LIFT;
        ring.z = cz;
        ring.size = size;
        ring.age = 0.0;
        ring.on = true;
        self.host.place_ring(slot, ring);
    }
}

/// Damped spring from 0 to 1: grows in, overshoots by ~20% and settles. Squash and stretch on y. The scale goes before
/// the placement (`Scaling(xz, y, xz)` times `base`: its rows scaled, in single precision as the game's matrices are,
/// `shared/math.ts`).
fn write_pop<T: PopInstance, H: BuildEffectsHost<T>>(host: &mut H, p: &mut Pop<T>, age: f64) {
    let done = age >= POP_TIME;
    let xz = client_base::js::fround(if done {
        1.0
    } else {
        pop_spring(age).max(0.001)
    });
    let y = client_base::js::fround(if done {
        1.0
    } else {
        pop_spring(age - 0.035).max(0.001)
    });
    let o = p.target.index() * 16;
    let matrices = p.target.matrices();
    for k in 0..16 {
        let f = if k < 4 || (8..12).contains(&k) {
            xz
        } else if k < 8 {
            y
        } else {
            1.0
        };
        matrices[o + k] = (p.base[k] as f64 * f) as f32;
    }
    host.pop_written(&mut p.target);
}

/// The pop's spring at `s` seconds.
pub fn pop_spring(s: f64) -> f64 {
    if s <= 0.0 {
        0.0
    } else {
        1.0 - libm::exp(-7.0 * s) * libm::cos(13.0 * s)
    }
}

// --- the particles -------------------------------------------------------------------

type Rgba = [f64; 4];
type Xyz = [f64; 3];

/// How a particle system blends: `Add`: added, times its alpha; `Standard`: blended over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    Add,
    Standard,
}

/// A particle system as the game sets it up (the original `ParticleSystem`'s properties of the same names).
#[derive(Clone, Debug)]
pub struct ParticleSettings {
    pub name: &'static str,
    pub capacity: usize,
    pub blend: Blend,
    pub color1: Rgba,
    pub color2: Rgba,
    pub color_dead: Rgba,
    pub min_size: f64,
    pub max_size: f64,
    /// Size over the particle's life (`addSizeGradient`, in order): replaces min/max size.
    pub size_gradients: Option<&'static [[f64; 2]]>,
    pub min_life_time: f64,
    pub max_life_time: f64,
    pub direction1: Xyz,
    pub direction2: Xyz,
    pub min_emit_power: f64,
    pub max_emit_power: f64,
    pub gravity: Xyz,
    pub min_angular_speed: f64,
    pub max_angular_speed: f64,
    pub update_speed: f64,
}

/// Twinkles rising from what was placed, falling back as they fade.
pub const SPARKLES: ParticleSettings = ParticleSettings {
    name: "buildSparkles",
    capacity: 256,
    blend: Blend::Add,
    color1: [1.0, 0.88, 0.45, 1.0],
    color2: [1.0, 0.98, 0.85, 1.0],
    color_dead: [1.0, 1.0, 1.0, 0.0],
    min_size: 0.1,
    max_size: 0.28,
    size_gradients: None,
    min_life_time: 0.5,
    max_life_time: 1.05,
    direction1: [-0.6, 2.6, -0.6],
    direction2: [0.6, 4.2, 0.6],
    min_emit_power: 0.5,
    max_emit_power: 0.9,
    gravity: [0.0, -3.2, 0.0],
    min_angular_speed: -2.0,
    max_angular_speed: 2.0,
    update_speed: 1.0 / 60.0,
};

/// Puffs of dust drifting out and up, growing as they fade.
pub const DUST: ParticleSettings = ParticleSettings {
    name: "buildDust",
    capacity: 256,
    blend: Blend::Standard,
    color1: [0.88, 0.84, 0.76, 0.55],
    color2: [0.8, 0.8, 0.82, 0.45],
    color_dead: [0.85, 0.85, 0.85, 0.0],
    min_size: 0.25,
    max_size: 0.55,
    size_gradients: Some(&[[0.0, 0.5], [1.0, 1.6]]),
    min_life_time: 0.55,
    max_life_time: 1.0,
    direction1: [-1.0, 0.6, -1.0],
    direction2: [1.0, 1.4, 1.0],
    min_emit_power: 0.3,
    max_emit_power: 0.8,
    gravity: [0.0, 0.2, 0.0],
    min_angular_speed: -1.0,
    max_angular_speed: 1.0,
    update_speed: 1.0 / 60.0,
};

/// The animation ratio for a frame of `ms`: 1 for a frame at 60 fps (the original's `getAnimationRatio`).
pub fn animation_ratio(ms: f64) -> f64 {
    ms * (60.0 / 1000.0)
}

/// A random number in the range (the original's `RandomRange`): none drawn when the range is empty.
fn random_range(min: f64, max: f64, rng: &mut dyn FnMut() -> f64) -> f64 {
    if min == max {
        min
    } else {
        rng() * (max - min) + min
    }
}

/// Floats per particle in `ParticleSim.data`.
const P: usize = 20;
// Offsets: position, direction, colour, colour step, age, life, size, angle, angular speed.
const PX: usize = 0;
const DX: usize = 3;
const CR: usize = 6;
const SR: usize = 10;
const AGE: usize = 14;
const LIFE: usize = 15;
const SIZE: usize = 16;
const ANGLE: usize = 17;
const SPIN: usize = 18;

/// The CPU particle system for one `ParticleSettings` (a box emitter at the origin, world space, billboards, no sheet,
/// noise, drag or ramps), its particles in one array (`data`, `P` floats each, `count` alive, in the original's order:
/// one that dies takes the last one's place). Allocation-free once made.
pub struct ParticleSim {
    pub data: Vec<f32>,
    pub count: usize,
    /// Particles to make at the next step (the original's `manualEmitCount`).
    pending: usize,
    pub bursts: Bursts,
    start: [f64; 3],
    /// (The simulation keeps particles in doubles, as the original does; `data` takes them as drawn.)
    state: Vec<f64>,
    pub settings: ParticleSettings,
}

impl ParticleSim {
    pub fn new(settings: ParticleSettings) -> Self {
        Self {
            data: vec![0.0; settings.capacity * P],
            count: 0,
            pending: 0,
            bursts: Bursts::new(),
            start: [0.0; 3],
            state: vec![0.0; settings.capacity * P],
            settings,
        }
    }

    /// Queues `count` particles in the effect's footprint (`Bursts.add`), made at the next step.
    pub fn emit(&mut self, fx: &BuildEffect, count: usize, y0: f64, y1: f64) {
        self.bursts.add(fx, count, y0, y1);
        self.pending += count;
    }

    pub fn alive(&self) -> bool {
        self.count > 0 || self.pending > 0
    }

    /// One step (a frame): the living particles move on (those whose life is over go), then those queued are made.
    /// `data` then has them as drawn. `ratio`: the animation ratio, the frame's milliseconds times 60 / 1000
    /// (`animation_ratio`); the step is `update_speed` times it, worked out as the original does.
    pub fn step(&mut self, ratio: f64, rng: &mut dyn FnMut() -> f64) {
        let set = self.settings.clone();
        let seconds = set.update_speed * ratio;
        let [gx, gy, gz] = set.gravity;
        let grads = set.size_gradients;
        let mut i = 0;
        while i < self.count {
            let s = &mut self.state;
            let o = i * P;
            let mut speed = seconds;
            let before = s[o + AGE];
            s[o + AGE] += speed;
            // The step to its death is cut short there.
            if s[o + AGE] > s[o + LIFE] {
                let diff = s[o + AGE] - before;
                speed = ((s[o + LIFE] - before) * speed) / diff;
                s[o + AGE] = s[o + LIFE];
            }
            let ratio = s[o + AGE] / s[o + LIFE];
            // (The update queue, in the original's order: colour, angle, direction, position, gravity, then the size gradients.)
            for k in 0..4 {
                s[o + CR + k] += s[o + SR + k] * seconds;
            }
            if s[o + CR + 3] < 0.0 {
                s[o + CR + 3] = 0.0;
            }
            s[o + ANGLE] += s[o + SPIN] * seconds;
            for k in 0..3 {
                s[o + PX + k] += s[o + DX + k] * speed;
            }
            s[o + DX] += gx * speed;
            s[o + DX + 1] += gy * speed;
            s[o + DX + 2] += gz * speed;
            if let Some(grads) = grads {
                s[o + SIZE] = size_at(grads, ratio);
            }
            if s[o + AGE] >= s[o + LIFE] {
                // Gone: the last one takes its place (and moves on now, if it hasn't yet).
                let last = (self.count - 1) * P;
                if last != o {
                    s.copy_within(last..last + P, o);
                }
                self.count -= 1;
            } else {
                i += 1;
            }
        }
        while self.pending > 0 {
            if self.count == set.capacity {
                self.pending = 0;
                break;
            }
            self.create(self.count * P, rng);
            self.count += 1;
            self.pending -= 1;
        }
        for i in 0..self.count * P {
            self.data[i] = self.state[i] as f32;
        }
    }

    /// A new particle at `o`, the creation queue in the original's order: life and power, position, direction, size, angle, colour.
    fn create(&mut self, o: usize, rng: &mut dyn FnMut() -> f64) {
        let set = &self.settings;
        let s = &mut self.state;
        s[o + AGE] = 0.0;
        s[o + LIFE] = random_range(set.min_life_time, set.max_life_time, rng);
        let power = random_range(set.min_emit_power, set.max_emit_power, rng);
        self.bursts.start(&mut self.start, rng);
        s[o + PX] = self.start[0];
        s[o + PX + 1] = self.start[1];
        s[o + PX + 2] = self.start[2];
        let d1 = set.direction1;
        let d2 = set.direction2;
        let dx = random_range(d1[0], d2[0], rng);
        let dy = random_range(d1[1], d2[1], rng);
        let dz = random_range(d1[2], d2[2], rng);
        // (The original keeps the direction aside at an emit power of 0; the game's are never 0.)
        s[o + DX] = dx * power;
        s[o + DX + 1] = dy * power;
        s[o + DX + 2] = dz * power;
        // (Its scale is 1 by 1: no random numbers are drawn for it.)
        s[o + SIZE] = match set.size_gradients {
            Some(g) => g[0][1],
            None => random_range(set.min_size, set.max_size, rng),
        };
        s[o + SPIN] = random_range(set.min_angular_speed, set.max_angular_speed, rng);
        s[o + ANGLE] = 0.0;
        let t = random_range(0.0, 1.0, rng);
        let c1 = set.color1;
        let c2 = set.color2;
        let dead = set.color_dead;
        for k in 0..4 {
            // (The colour `t` of the way from `color1` to `color2`, then the step to the dead colour over its life.)
            let c = c1[k] + (c2[k] - c1[k]) * t;
            s[o + CR + k] = c;
            s[o + SR + k] = (dead[k] - c) * (1.0 / s[o + LIFE]);
        }
    }
}

/// A size gradient at `ratio` of the life (the original's `_GetCurrentGradientToRef`, then the lerp).
fn size_at(grads: &[[f64; 2]], ratio: f64) -> f64 {
    if grads[0][0] > ratio {
        return grads[0][1];
    }
    for i in 0..grads.len() - 1 {
        let [g0, f0] = grads[i];
        let [g1, f1] = grads[i + 1];
        if ratio >= g0 && ratio <= g1 {
            return f0 + (f1 - f0) * ((ratio - g0) / (g1 - g0));
        }
    }
    grads[grads.len() - 1][1]
}

/// Where a particle's values are in `ParticleSim.data` (an engine reads them to draw).
pub struct ParticleLayout {
    pub stride: usize,
    pub x: usize,
    pub color: usize,
    pub size: usize,
    pub angle: usize,
}

pub const PARTICLE: ParticleLayout = ParticleLayout {
    stride: P,
    x: PX,
    color: CR,
    size: SIZE,
    angle: ANGLE,
};

#[cfg(test)]
mod tests {
    use super::*;
    use client_base::js::{number_to_string, to_fixed};
    use serde_json::Value;

    const FIXTURE: &str = include_str!("../../../../web/tests/fixtures/babylon/buildFx.json");
    const SNAPSHOT: &str = include_str!("../../../../web/tests/__snapshots__/buildFx.test.ts.snap");

    /// A fixed sequence of numbers in 0..1 (the same every run): `tests/support/numbers.ts`.
    fn numbers(seed: u32) -> impl FnMut() -> f64 {
        let mut s = seed;
        move || {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            s as f64 / 4294967296.0
        }
    }

    fn base64(text: &str) -> Vec<u8> {
        let val = |c: u8| match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            _ => 63,
        } as u32;
        let mut out = Vec::new();
        let (mut acc, mut bits) = (0u32, 0);
        for c in text.bytes().filter(|&c| c != b'=') {
            acc = (acc << 6) | val(c);
            bits += 6;
            if bits >= 8 {
                bits -= 8;
                out.push((acc >> bits) as u8);
                acc &= (1 << bits) - 1;
            }
        }
        out
    }

    fn f32s(frame: &Value) -> Vec<f32> {
        base64(frame["f32"].as_str().unwrap())
            .chunks(4)
            .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            .collect()
    }

    /// The numbers of a JSON value in the order written (strings skipped).
    fn flat(v: &Value, out: &mut Vec<f64>) {
        match v {
            Value::Number(n) => out.push(n.as_f64().unwrap()),
            Value::Array(a) => a.iter().for_each(|x| flat(x, out)),
            Value::Object(o) => o.values().for_each(|x| flat(x, out)),
            _ => {}
        }
    }

    fn settings_numbers(s: &ParticleSettings) -> Vec<f64> {
        let mut v = vec![s.capacity as f64];
        v.extend(s.color1);
        v.extend(s.color2);
        v.extend(s.color_dead);
        v.extend([s.min_size, s.max_size]);
        if let Some(g) = s.size_gradients {
            v.extend(g.iter().flatten());
        }
        v.extend([s.min_life_time, s.max_life_time]);
        v.extend(s.direction1);
        v.extend(s.direction2);
        v.extend([s.min_emit_power, s.max_emit_power]);
        v.extend(s.gravity);
        v.extend([s.min_angular_speed, s.max_angular_speed, s.update_speed]);
        v
    }

    fn build_effect(v: &Value) -> BuildEffect {
        BuildEffect {
            kind: BuildEffectKind::Place,
            x: v["x"].as_f64().unwrap(),
            z: v["z"].as_f64().unwrap(),
            w: v["w"].as_f64().unwrap(),
            d: v["d"].as_f64().unwrap(),
            object_id: None,
            y: v["y"].as_f64(),
        }
    }

    fn sim_run(b: &Value, settings: &ParticleSettings) -> Vec<Vec<f32>> {
        let mut rng = numbers(b["seed"].as_u64().unwrap() as u32);
        let fx = build_effect(&b["fx"]);
        let mut sim = ParticleSim::new(settings.clone());
        let mut frames = Vec::new();
        for (f, ms) in b["frames"].as_array().unwrap().iter().enumerate() {
            for burst in b["bursts"].as_array().unwrap() {
                let burst = burst.as_array().unwrap();
                if burst[0].as_u64().unwrap() as usize == f {
                    sim.emit(
                        &fx,
                        burst[1].as_u64().unwrap() as usize,
                        burst[2].as_f64().unwrap(),
                        burst[3].as_f64().unwrap(),
                    );
                }
            }
            sim.step(animation_ratio(ms.as_f64().unwrap()), &mut rng);
            let d = &sim.data;
            let mut out = Vec::new();
            for i in 0..sim.count {
                let o = i * PARTICLE.stride;
                out.extend([
                    d[o + PARTICLE.x],
                    d[o + PARTICLE.x + 1],
                    d[o + PARTICLE.x + 2],
                ]);
                out.extend((0..4).map(|k| d[o + PARTICLE.color + k]));
                out.extend([d[o + PARTICLE.size], d[o + PARTICLE.angle]]);
            }
            frames.push(out);
        }
        frames
    }

    #[test]
    fn particles_match_babylon_frame_for_frame() {
        let b: Value = serde_json::from_str(FIXTURE).unwrap();
        for (k, settings) in [SPARKLES, DUST].iter().enumerate() {
            let run = &b["runs"][k];
            // (The game's settings are the ones recorded: after a change to them, record again.)
            assert_eq!(run["settings"]["name"].as_str().unwrap(), settings.name);
            assert_eq!(
                run["settings"]["blend"].as_str().unwrap(),
                if settings.blend == Blend::Add {
                    "add"
                } else {
                    "standard"
                }
            );
            let mut recorded = Vec::new();
            // (serde_json's map sorts its keys: read them in the order the settings are written.)
            for key in [
                "capacity",
                "color1",
                "color2",
                "colorDead",
                "minSize",
                "maxSize",
                "sizeGradients",
                "minLifeTime",
                "maxLifeTime",
                "direction1",
                "direction2",
                "minEmitPower",
                "maxEmitPower",
                "gravity",
                "minAngularSpeed",
                "maxAngularSpeed",
                "updateSpeed",
            ] {
                flat(&run["settings"][key], &mut recorded);
            }
            let known = 18 + usize::from(run["settings"].get("sizeGradients").is_some());
            assert_eq!(run["settings"].as_object().unwrap().len(), known);
            assert_eq!(recorded, settings_numbers(settings));
            let babylon: Vec<Vec<f32>> =
                run["frames"].as_array().unwrap().iter().map(f32s).collect();
            let sim = sim_run(&b, settings);
            assert_eq!(sim.len(), babylon.len());
            // (Something to compare: particles in the air, the capacity reached, all gone by the end.)
            assert_eq!(
                babylon.iter().map(|f| f.len() / 9).max().unwrap(),
                settings.capacity
            );
            assert_eq!(babylon.last().unwrap().len(), 0);
            for (f, frame) in babylon.iter().enumerate() {
                assert_eq!(sim[f].len(), frame.len(), "frame {f}");
                for (i, (a, e)) in sim[f].iter().zip(frame).enumerate() {
                    assert_eq!(
                        a.to_bits(),
                        e.to_bits(),
                        "{} frame {f} value {i}",
                        settings.name
                    );
                }
            }
        }
    }

    struct Inst {
        matrices: Vec<f32>,
        index: usize,
    }
    impl PopInstance for Inst {
        fn matrices(&mut self) -> &mut [f32] {
            &mut self.matrices
        }
        fn index(&self) -> usize {
            self.index
        }
    }

    #[derive(Default)]
    struct Recorder {
        drawn: Vec<String>,
        last: Vec<f32>,
    }
    impl BuildEffectsHost<Inst> for Recorder {
        fn place_ring(&mut self, slot: usize, r: &mut RingState) {
            let kind = format!("{:?}", r.kind).to_lowercase();
            self.drawn.push(format!(
                "place {slot} {kind} {} {} {}",
                number_to_string(r.x),
                number_to_string(r.y),
                number_to_string(r.z)
            ));
        }
        fn draw_ring(&mut self, slot: usize, r: &mut RingState) {
            self.drawn.push(format!(
                "ring {slot} {} {} {}",
                to_fixed(r.scale, 5),
                to_fixed(r.alpha, 5),
                r.on
            ));
        }
        fn emit(
            &mut self,
            kind: ParticleKind,
            _fx: &BuildEffect,
            count: usize,
            _y0: f64,
            _y1: f64,
        ) {
            let kind = if kind == ParticleKind::Sparkle {
                "sparkle"
            } else {
                "dust"
            };
            self.drawn.push(format!("emit {kind} {count}"));
        }
        fn pop_written(&mut self, t: &mut Inst) {
            self.last = t.matrices[16..32].to_vec();
            let v: Vec<String> = self.last.iter().map(|&v| to_fixed(v as f64, 5)).collect();
            self.drawn.push(format!("pop {}", v.join(" ")));
        }
    }

    #[test]
    fn rings_spread_and_fade_the_pop_springs() {
        let rest: [f32; 16] = [
            0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 4.5, 2.8, 6.0, 1.0,
        ];
        let mut fx = BuildEffectsCore::new(Recorder::default());
        let mut matrices = vec![0.0f32; 32];
        matrices[16..].copy_from_slice(&rest);
        let place = BuildEffect {
            kind: BuildEffectKind::Place,
            x: 3.0,
            z: 5.0,
            w: 2.0,
            d: 1.0,
            object_id: None,
            y: Some(2.8),
        };
        fx.play(&place);
        fx.play(&BuildEffect {
            kind: BuildEffectKind::Sell,
            x: 0.0,
            z: 0.0,
            w: 1.0,
            d: 1.0,
            object_id: None,
            y: None,
        });
        fx.pop(Inst { matrices, index: 1 });
        let mut t = 0.0;
        while fx.busy() {
            fx.update(16.7);
            t += 16.7;
        }
        assert!(t > RING_TIME.max(POP_TIME) * 1000.0);
        // At rest where it was placed.
        assert_eq!(fx.host.last, rest.to_vec());
        let expected: Vec<String> = SNAPSHOT
            .lines()
            .filter_map(|l| l.strip_prefix("  \"").and_then(|l| l.strip_suffix("\",")))
            .map(String::from)
            .collect();
        // (The snapshot's last line has no comma.)
        let mut expected = expected;
        if let Some(l) = SNAPSHOT
            .lines()
            .rev()
            .find(|l| l.starts_with("  \"") && !l.ends_with(','))
        {
            expected.push(
                l.strip_prefix("  \"")
                    .unwrap()
                    .strip_suffix('"')
                    .unwrap()
                    .to_string(),
            );
        }
        assert_eq!(fx.host.drawn, expected);
    }
}
