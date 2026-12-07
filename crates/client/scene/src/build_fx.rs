//! Build effects and the particle simulation: a port of web/src/render/shared/buildFx.ts (W0-069).
//!
//! `ParticleSim`: the sparkles' and dust's CPU particle system (clean-room/spec/particles.md).
//!
//! Buy-mode feedback in the world, engine-neutral: a ring that spreads over the footprint, sparkles for new and upgraded
//! furniture, dust for walls going up or coming down and a puff for things sold; and the "pop" that springs newly placed
//! furniture into place (its instance matrix is scaled for a moment). Everything is pooled and costs nothing when idle.
//!
//! - `BuildEffectsCore`: which effect plays what (`play`), the rings' pool and how they spread and fade, the pops'
//!   spring, and the bursts the particles start in (`Bursts`). An engine (a `BuildEffectsHost`) says how a ring is
//!   drawn, how particles are emitted and how a popped instance goes up.
//! - The particles: a CPU particle system set up as the game's sparkles and dust need (`SPARKLES`, `DUST`).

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

/// The bursts queued on a particle system, in order: each new particle starts in the first one with particles left,
/// three random numbers for x, y and z.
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

/// A particle system as the game sets it up.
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

/// The animation ratio for a frame of `ms`: 1 for a frame at 60 fps.
pub fn animation_ratio(ms: f64) -> f64 {
    ms * 60.0 / 1000.0
}

/// Floats per particle in `ParticleSim.data` (the slots not drawn are the simulation's own).
const P: usize = 20;
// Offsets drawn: position, colour, size, angle.
const PX: usize = 0;
const CR: usize = 6;
const SIZE: usize = 16;
const ANGLE: usize = 17;
// The simulation's own: velocity, colour per second, life, spin, age.
const VX: usize = 3;
const CSTEP: usize = 10;
const LIFE: usize = 14;
const SPIN: usize = 18;
const AGE: usize = 19;

/// The CPU particle system for one `ParticleSettings`, its living particles packed in `data` (`PARTICLE.stride` floats
/// each, `count` alive). Allocation-free once made.
pub struct ParticleSim {
    pub data: Vec<f32>,
    pub count: usize,
    pub bursts: Bursts,
    pub settings: ParticleSettings,
    /// The particles in f64, laid out as `data`.
    state: Vec<f64>,
    queued: usize,
}

impl ParticleSim {
    pub fn new(settings: ParticleSettings) -> Self {
        Self {
            data: vec![0.0; settings.capacity * P],
            count: 0,
            bursts: Bursts::new(),
            state: vec![0.0; settings.capacity * P],
            queued: 0,
            settings,
        }
    }

    /// Queues `count` particles in the effect's footprint (`Bursts.add`), made at the next step.
    pub fn emit(&mut self, fx: &BuildEffect, count: usize, y0: f64, y1: f64) {
        self.bursts.add(fx, count, y0, y1);
        self.queued += count;
    }

    pub fn alive(&self) -> bool {
        self.count > 0 || self.queued > 0
    }

    /// One step (a frame): the living particles move on (those whose life is over go), then those queued are made.
    /// `data` then has them as drawn. `ratio`: the animation ratio (`animation_ratio`).
    pub fn step(&mut self, ratio: f64, rng: &mut dyn FnMut() -> f64) {
        let seconds = self.settings.update_speed * ratio;
        let mut i = 0;
        while i < self.count {
            if self.advance(i, seconds) {
                i += 1;
            } else {
                // Dead: the last one takes its slot (and is advanced there, as `i` stays).
                self.count -= 1;
                let (o, last) = (i * P, self.count * P);
                self.state.copy_within(last..last + P, o);
            }
        }
        while self.queued > 0 && self.count < self.settings.capacity {
            self.queued -= 1;
            self.create(self.count, rng);
            self.count += 1;
        }
        if self.queued > 0 {
            self.queued = 0;
            self.bursts = Bursts::new();
        }
        for (d, s) in self.data.iter_mut().zip(&self.state[..self.count * P]) {
            *d = *s as f32;
        }
    }

    /// Moves particle `i` on by `seconds`: false if its life ended in it.
    fn advance(&mut self, i: usize, seconds: f64) -> bool {
        let p = &mut self.state[i * P..(i + 1) * P];
        let (age, life) = (p[AGE], p[LIFE]);
        let dt = seconds.min(life - age);
        let g = self.settings.gravity;
        for k in 0..3 {
            p[PX + k] += p[VX + k] * dt;
            p[VX + k] += g[k] * dt;
        }
        for k in 0..4 {
            p[CR + k] += p[CSTEP + k] * seconds;
        }
        p[CR + 3] = p[CR + 3].max(0.0);
        p[ANGLE] += p[SPIN] * seconds;
        p[AGE] = age + seconds;
        if let Some(gradient) = self.settings.size_gradients {
            p[SIZE] = size_at(gradient, (p[AGE] / life).min(1.0));
        }
        p[AGE] < life
    }

    /// A new particle in slot `i`.
    fn create(&mut self, i: usize, rng: &mut dyn FnMut() -> f64) {
        let s = &self.settings;
        let mut range = |a: f64, b: f64| a + rng() * (b - a);
        let life = range(s.min_life_time, s.max_life_time);
        let power = range(s.min_emit_power, s.max_emit_power);
        let velocity: [f64; 3] =
            std::array::from_fn(|k| range(s.direction1[k], s.direction2[k]) * power);
        let size = match s.size_gradients {
            Some(gradient) => gradient[0][1],
            None => range(s.min_size, s.max_size),
        };
        let spin = range(s.min_angular_speed, s.max_angular_speed);
        let t = range(0.0, 1.0);
        let mut at = [0.0; 3];
        self.bursts.start(&mut at, rng);
        let p = &mut self.state[i * P..(i + 1) * P];
        p.fill(0.0);
        p[PX..PX + 3].copy_from_slice(&at);
        p[VX..VX + 3].copy_from_slice(&velocity);
        for k in 0..4 {
            let colour = s.color1[k] + (s.color2[k] - s.color1[k]) * t;
            p[CR + k] = colour;
            p[CSTEP + k] = (s.color_dead[k] - colour) / life;
        }
        p[SIZE] = size;
        p[LIFE] = life;
        p[SPIN] = spin;
    }
}

/// A size gradient (`[ratio, size]`, ascending) at `ratio` of the life: linear between its points, flat outside.
fn size_at(gradient: &[[f64; 2]], ratio: f64) -> f64 {
    let first = gradient[0];
    if ratio <= first[0] {
        return first[1];
    }
    for w in gradient.windows(2) {
        let ([r0, s0], [r1, s1]) = (w[0], w[1]);
        if ratio <= r1 {
            return s0 + (s1 - s0) * (ratio - r0) / (r1 - r0);
        }
    }
    gradient[gradient.len() - 1][1]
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

    const SNAPSHOT: &str = include_str!("../tests/golden/buildFx.snap");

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

    fn place() -> BuildEffect {
        BuildEffect {
            kind: BuildEffectKind::Place,
            x: 3.0,
            z: 5.0,
            w: 2.0,
            d: 1.0,
            object_id: None,
            y: Some(2.8),
        }
    }

    #[test]
    fn particles_rise_fade_and_die_as_set() {
        // (settings, rng, [(frame, count, particle 0's x y z r g b a size angle)])
        type Frames = &'static [(usize, usize, [f64; 9])];
        let cases: [(ParticleSettings, f64, Frames); 4] = [
            (
                SPARKLES,
                0.5,
                &[
                    (0, 2, [4.0, 3.225, 5.5, 1.0, 0.93, 0.65, 1.0, 0.19, 0.0]),
                    (
                        1,
                        2,
                        [
                            4.0, 3.264746, 5.5, 1.0, 0.931508, 0.657542, 0.978452, 0.19, 0.0,
                        ],
                    ),
                    (
                        3,
                        2,
                        [
                            4.0, 3.417256, 5.5, 1.0, 0.937533, 0.687665, 0.892387, 0.19, 0.0,
                        ],
                    ),
                    (
                        30,
                        2,
                        [
                            4.0, 4.056812, 5.5, 1.0, 0.978259, 0.891297, 0.310581, 0.19, 0.0,
                        ],
                    ),
                    (45, 0, [0.0; 9]),
                ],
            ),
            (
                SPARKLES,
                0.0,
                &[
                    (
                        10,
                        2,
                        [
                            2.93991, 3.154214, 4.93991, 1.0, 0.928072, 0.67033, 0.5994, 0.1,
                            -0.4006,
                        ],
                    ),
                    (30, 0, [0.0; 9]),
                ],
            ),
            (
                DUST,
                0.25,
                &[
                    (
                        1,
                        2,
                        [
                            3.496451, 3.093178, 5.246451, 0.859748, 0.830504, 0.776891, 0.511766,
                            0.527728, -0.00835,
                        ],
                    ),
                    (
                        30,
                        2,
                        [
                            3.386461, 3.296651, 5.136461, 0.851935, 0.84613, 0.835487, 0.101592,
                            1.38714, -0.26715,
                        ],
                    ),
                    (45, 0, [0.0; 9]),
                ],
            ),
            (
                DUST,
                0.0,
                &[(
                    30,
                    2,
                    [
                        2.83971, 3.073663, 4.83971, 0.850856, 0.849715, 0.847431, 0.0157, 1.5686,
                        -0.5343,
                    ],
                )],
            ),
        ];
        for (settings, r, frames) in cases {
            let name = settings.name;
            let mut sim = ParticleSim::new(settings);
            sim.emit(&place(), 2, 0.15, 0.7);
            let mut rng = || r;
            for f in 0..80 {
                sim.step(animation_ratio(if f == 3 { 50.0 } else { 16.7 }), &mut rng);
                if let Some((_, n, want)) = frames.iter().find(|w| w.0 == f) {
                    assert_eq!(sim.count, *n, "{name} rng {r} frame {f}");
                    if *n > 0 {
                        let d = &sim.data;
                        let got = [d[0], d[1], d[2], d[6], d[7], d[8], d[9], d[16], d[17]];
                        for k in 0..9 {
                            assert!(
                                (got[k] as f64 - want[k]).abs() < 1e-5,
                                "{} rng {r} frame {f}: {got:?} vs {want:?}",
                                name
                            );
                        }
                    }
                }
            }
            assert!(!sim.alive());
        }
    }

    #[test]
    fn particles_start_in_their_box_die_at_their_life_and_keep_to_the_capacity() {
        let mut sim = ParticleSim::new(SPARKLES);
        sim.emit(&place(), 300, 0.0, 1.0);
        sim.step(1.0, &mut || 0.5);
        assert_eq!(sim.count, 256);
        assert!(sim.alive());
        sim.step(1.0, &mut || 0.5);
        assert_eq!(sim.count, 256);

        let mut seed = 7u32;
        let mut rng = move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f64 / 4294967296.0
        };
        let mut sim = ParticleSim::new(DUST);
        sim.emit(&place(), 50, 0.15, 0.7);
        sim.step(1.0, &mut rng);
        for i in 0..sim.count {
            let p = &sim.data[i * P..];
            assert!(
                (3.0..=5.0).contains(&p[0])
                    && (2.95..=3.5).contains(&p[1])
                    && (5.0..=6.0).contains(&p[2])
            );
        }
        // Every particle goes in the step its age reaches its life, its alpha then the dead colour's.
        let mut steps = 0;
        while sim.alive() {
            let ages: Vec<(f64, f64)> = (0..sim.count)
                .map(|i| (sim.state[i * P + AGE], sim.state[i * P + LIFE]))
                .collect();
            sim.step(1.0, &mut rng);
            steps += 1;
            let ending = ages.iter().filter(|(a, l)| a + 1.0 / 60.0 >= *l).count();
            assert_eq!(sim.count, ages.len() - ending);
            for i in 0..sim.count {
                assert!(sim.state[i * P + AGE] < sim.state[i * P + LIFE]);
            }
        }
        assert!(steps <= 61);
        let mut one = ParticleSim::new(SPARKLES);
        one.emit(&place(), 1, 0.0, 1.0);
        one.step(1.0, &mut || 0.0);
        let life = one.state[LIFE];
        one.step(life * 60.0 * (1.0 - 1e-9), &mut || 0.0);
        assert!(
            one.state[CR + 3].abs() < 1e-6,
            "alpha {} at its life",
            one.state[CR + 3]
        );
    }
}
